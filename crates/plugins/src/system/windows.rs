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
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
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

pub const NO_PROGRAM: &str = "is missing or not a program for Windows";

/// Scripts of a shell do not start here.
pub fn is_program(path: &Path) -> bool {
    let ending = path.extension().unwrap_or_default();
    ending.eq_ignore_ascii_case("exe") && path.is_file()
}

pub fn mode(_: &std::fs::File) -> Option<u32> {
    None
}

/// The ending says what is a program.
pub fn keep_executable(_: &Path, _: Option<u32>) -> io::Result<()> {
    Ok(())
}

/// The helper for a window with a page. It says itself when WebView2 is missing. `USRDECK_WEB`
/// names another one.
pub fn page_helper() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("USRDECK_WEB").filter(|path| !path.is_empty()) {
        return Ok(path.into());
    }
    let beside = std::env::current_exe()
        .ok()
        .map(|own| own.with_file_name("usrdeck-web.exe"));
    beside
        .filter(|path| is_program(path))
        .ok_or_else(|| "usrdeck-web is missing. HTML pages need it".into())
}

/// For pages without a window.
pub fn web_helper() -> Result<PathBuf, String> {
    let helper = page_helper()?;
    if !has_webview() {
        return Err(
            "This needs the WebView2 Runtime from Microsoft, which is missing on this computer: \
             https://developer.microsoft.com/microsoft-edge/webview2/"
                .into(),
        );
    }
    Ok(helper)
}

/// Microsoft documents these places: one for all users, and one for this user.
fn has_webview() -> bool {
    const NAME: &str = r"Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    [
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node"),
        (HKEY_LOCAL_MACHINE, "SOFTWARE"),
        (HKEY_CURRENT_USER, "Software"),
    ]
    .into_iter()
    .filter_map(|(root, start)| registry_text(root, &format!(r"{start}\{NAME}"), "pv"))
    // It stays there without a number after somebody removed WebView2.
    .any(|version| !version.is_empty() && version != "0.0.0.0")
}

fn registry_text(root: HKEY, key: &str, name: &str) -> Option<String> {
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let mut text = [0_u16; 128];
    let mut size = size_of_val(&text) as u32;
    // SAFETY: the names end with 0, and the size is the one of the buffer in bytes.
    let result = unsafe {
        RegGetValueW(
            root,
            wide(key).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            text.as_mut_ptr().cast(),
            &mut size,
        )
    };
    let end = text.iter().position(|letter| *letter == 0)?;
    (result == 0).then(|| String::from_utf16_lossy(&text[..end]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_registry_has_texts() {
        let key = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        let read = |name| registry_text(HKEY_LOCAL_MACHINE, key, name);
        assert!(read("CurrentVersion").is_some_and(|text| text.contains('.')));
        assert_eq!(read("not there"), None);
        has_webview();
    }

    #[test]
    fn paths_are_the_usual_ones() {
        let plain = |path: &str| plain(path.into()).to_string_lossy().into_owned();
        assert_eq!(plain(r"\\?\C:\a\b.exe"), r"C:\a\b.exe");
        assert_eq!(plain(r"C:\a"), r"C:\a");
        assert_eq!(plain(r"\\?\UNC\server\share"), r"\\?\UNC\server\share");
    }
}
