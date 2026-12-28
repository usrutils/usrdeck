// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::fs::{self, File};
use std::io::{self, Read};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};

use crate::log::Log;

/// Waits until usrdeckd closes the pipe, which also happens when it crashes. Then it ends the
/// group of the plugin. PR_SET_PDEATHSIG alone does not reach what a plugin started. There is no
/// `--` before the number, because dash, the shell of Debian and Ubuntu, ends with an error there.
const GUARD: &str = r#"read -r _; kill -TERM "-$1"; sleep 1; kill -KILL "-$1""#;

/// A program and all that it starts: a process group with the number of the program.
pub struct Family {
    guard: Option<Child>,
}

impl Family {
    pub fn start(command: &mut Command, is_own: bool, log: &Log) -> io::Result<(Child, Self)> {
        command.process_group(0);
        // SAFETY: only calls prctl, which is fine between fork and exec. The thread that starts a
        // program lives as long as the program, so the signal means that usrdeckd is gone.
        unsafe {
            command.pre_exec(|| {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) == 0 {
                    Ok(())
                } else {
                    Err(io::Error::last_os_error())
                }
            });
        }
        let child = command.spawn()?;
        let guard = (!is_own).then(|| guard(child.id()));
        if let Some(Err(error)) = &guard {
            log.add(&format!("usrdeck: nobody looks after the plugin: {error}"));
        }
        let guard = guard.and_then(Result::ok);
        Ok((child, Self { guard }))
    }

    /// Asks all of them to end.
    pub fn ask(&self, child: &Child) {
        let group = -(child.id() as i32);
        // SAFETY: takes only numbers. The program is the first of its own group, and was not
        // collected yet, so the number belongs to it.
        unsafe { libc::kill(group, libc::SIGTERM) };
    }

    pub fn kill(&mut self, child: &Child) {
        // First, because the number of the group can belong to somebody else afterwards.
        if let Some(mut guard) = self.guard.take() {
            let _ = guard.kill();
            let _ = guard.wait();
        }
        // SAFETY: as above.
        unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
    }
}

fn guard(group: u32) -> io::Result<Child> {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", GUARD, "sh", &group.to_string()]);
    // The other end of the pipe closes with this process. Other programs do not get it.
    command.stdin(Stdio::piped()).stdout(Stdio::null());
    command.stderr(Stdio::null()).process_group(0).spawn()
}

/// Why it ended, for people.
pub fn reason(status: Option<ExitStatus>) -> String {
    match status.map(|status| (status.code(), status.signal())) {
        Some((Some(code), _)) => format!("The program ended with code {code}"),
        Some((_, Some(signal))) => format!("The program was ended by signal {signal}"),
        _ => "The program ended".into(),
    }
}

fn wait(id: u32, options: i32) -> Option<libc::siginfo_t> {
    // SAFETY: `info` is plain data that waitid fills. WNOWAIT leaves the program to its owner.
    unsafe {
        let mut info: libc::siginfo_t = std::mem::zeroed();
        let options = libc::WEXITED | libc::WNOWAIT | options;
        (libc::waitid(libc::P_PID, id, &mut info, options) == 0).then_some(info)
    }
}

/// Waits for the end on another thread, and leaves the program to its owner.
pub fn end_of(child: &Child) -> io::Result<impl FnOnce() + Send + use<>> {
    let id = child.id();
    Ok(move || {
        while wait(id, 0).is_none() {
            if io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                break;
            }
        }
    })
}

pub fn is_over(child: &mut Child) -> bool {
    // SAFETY: waitid filled it, and leaves zeros when the program still runs.
    wait(child.id(), libc::WNOHANG).is_none_or(|info| unsafe { info.si_pid() } != 0)
}

pub fn fill_random(bytes: &mut [u8]) -> io::Result<()> {
    File::open("/dev/urandom")?.read_exact(bytes)
}

/// How paths look for people and other programs.
pub fn plain(path: PathBuf) -> PathBuf {
    path
}

/// The files that a name in a manifest can stand for, best first.
pub fn program_names(name: &str) -> Vec<String> {
    vec![name.into()]
}

pub fn is_program(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|info| info.is_file() && info.permissions().mode() & 0o111 != 0)
}

/// Many files were packed on Windows and do not say what is a program.
pub fn keep_executable(path: &Path, mode: Option<u32>) -> io::Result<()> {
    let mut start = [0; 4];
    let count = File::open(path)?.read(&mut start)?;
    let is_program = start[..count].starts_with(b"\x7fELF") || start[..count].starts_with(b"#!");
    if is_program || mode.is_some_and(|mode| mode & 0o111 != 0) {
        let mode = fs::metadata(path)?.permissions().mode();
        fs::set_permissions(path, fs::Permissions::from_mode(mode | 0o111))?;
    }
    Ok(())
}

/// The helper for a window with a page.
pub fn page_helper() -> Result<PathBuf, String> {
    web_helper()
}

/// The helper with the browser engine. `USRDECK_WEB` names another one.
pub fn web_helper() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("USRDECK_WEB").filter(|path| !path.is_empty()) {
        return Ok(path.into());
    }
    let beside = std::env::current_exe()
        .ok()
        .map(|own| own.with_file_name("usrdeck-web"));
    beside
        .filter(|path| is_program(path))
        .or_else(|| crate::plugin::installed("usrdeck-web"))
        .ok_or_else(|| "usrdeck-web is not installed. HTML pages need it".into())
}
