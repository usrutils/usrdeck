// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::io;
use std::os::windows::io::{AsHandle, AsRawHandle};
use std::path::{Component, Path, PathBuf, Prefix};
use std::process::{Child, Command, ExitStatus};
use std::ptr::null_mut;

use usrdeck_core::process::windows::Job;
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
};
use windows_sys::Win32::System::Threading::{INFINITE, WaitForSingleObject};

use crate::log::Log;

/// A program and all that it starts. They also end when usrdeckd crashes.
pub struct Family(Job);

impl Family {
    pub fn start(command: &mut Command, _is_own: bool, _log: &Log) -> io::Result<(Child, Self)> {
        let job = Job::new()?;
        let child = job.spawn(command)?;
        Ok((child, Self(job)))
    }

    /// There is no signal for this. A program sees that its input or its connection has ended.
    pub fn ask(&self, _child: &Child) {}

    pub fn kill(&mut self, _child: &Child) {
        self.0.kill();
    }
}

/// Why it ended, for people.
pub fn reason(status: Option<ExitStatus>) -> String {
    match status.and_then(|status| status.code()) {
        // Crashes have large numbers, which people know in this form, such as 0xc0000005.
        Some(code) if code < 0 => format!("The program crashed with code {code:#x}"),
        Some(code) => format!("The program ended with code {code}"),
        None => "The program ended".into(),
    }
}

/// Waits for the end on another thread, and leaves the program to its owner.
pub fn end_of(child: &Child) -> io::Result<impl FnOnce() + Send + use<>> {
    let handle = child.as_handle().try_clone_to_owned()?;
    // SAFETY: the handle is open as long as the closure lives.
    Ok(move || unsafe {
        WaitForSingleObject(handle.as_raw_handle(), INFINITE);
    })
}

pub fn is_over(child: &mut Child) -> bool {
    !matches!(child.try_wait(), Ok(None))
}

pub fn fill_random(bytes: &mut [u8]) -> io::Result<()> {
    // SAFETY: the length is the one of the slice.
    let status = unsafe {
        BCryptGenRandom(
            null_mut(),
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::other("Windows has no random numbers"))
    }
}

/// How paths look for people and other programs. `canonicalize` puts `\\\\?\\` in front, which many
/// programs do not understand.
pub fn plain(path: PathBuf) -> PathBuf {
    let mut parts = path.components();
    let Some(Component::Prefix(first)) = parts.next() else {
        return path;
    };
    match first.kind() {
        Prefix::VerbatimDisk(disk) => {
            let mut plain = PathBuf::from(format!("{}:\\", char::from(disk)));
            plain.extend(parts.filter(|part| *part != Component::RootDir));
            plain
        }
        _ => path,
    }
}

/// The files that a name in a manifest can stand for, best first. Python is `python3` on Linux.
/// Its installer puts `py` into the PATH on Windows, and nothing else unless somebody asks for it.
pub fn program_names(name: &str) -> Vec<String> {
    let lower = name.to_ascii_lowercase();
    if lower == "python3" || lower == "python" {
        return ["py.exe", "python3.exe", "python.exe"]
            .map(Into::into)
            .into();
    }
    if lower.ends_with(".exe") {
        return vec![name.into()];
    }
    vec![format!("{name}.exe"), name.into()]
}

/// Scripts of a shell do not start here.
pub fn is_program(path: &Path) -> bool {
    let ending = path.extension().unwrap_or_default();
    ending.eq_ignore_ascii_case("exe") && path.is_file()
}

/// The ending says what is a program.
pub fn keep_executable(_: &Path, _: Option<u32>) -> io::Result<()> {
    Ok(())
}

/// The helper for a window with a page. `USRDECK_WEB` names another one.
pub fn page_helper() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("USRDECK_WEB").filter(|path| !path.is_empty()) {
        return Ok(path.into());
    }
    let beside = std::env::current_exe()
        .ok()
        .map(|own| own.with_file_name("usrdeck-web.exe"));
    beside
        .filter(|path| is_program(path))
        .ok_or_else(|| "usrdeck-web is missing. Settings pages need it".into())
}

/// For pages without a window. WebView2 draws nothing then.
pub fn web_helper() -> Result<PathBuf, String> {
    Err("HTML pages do not work on Windows yet".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_the_usual_ones() {
        let plain = |path: &str| plain(path.into()).to_string_lossy().into_owned();
        assert_eq!(plain(r"\\?\C:\a\b.exe"), r"C:\a\b.exe");
        assert_eq!(plain(r"C:\a"), r"C:\a");
        assert_eq!(plain(r"\\?\UNC\server\share"), r"\\?\UNC\server\share");
    }
}
