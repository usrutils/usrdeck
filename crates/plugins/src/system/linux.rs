// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};

use crate::log::Log;

/// Waits until usrdeckd closes the pipe, which also happens when it crashes. Then it ends the
/// group of the plugin. PR_SET_PDEATHSIG alone does not reach what a plugin started. There is no
/// `--` before the number, because dash, the shell of Debian and Ubuntu, ends with an error there.
/// The number comes from the program itself, before anything of the plugin runs.
const GUARD: &str =
    r#"read -r id && { read -r _; kill -TERM "-$id"; sleep 1; kill -KILL "-$id"; }"#;

/// A program and all that it starts: a process group with the number of the program.
pub struct Family {
    guard: Option<Child>,
}

impl Family {
    pub fn start(command: &mut Command, is_own: bool, log: &Log) -> io::Result<(Child, Self)> {
        command.process_group(0);
        let guard = (!is_own).then(guard);
        if let Some(Err(error)) = &guard {
            log.add(&format!("usrdeck: nobody looks after the plugin: {error}"));
        }
        let mut guard = guard.and_then(Result::ok);
        let pipe = guard.as_ref().and_then(|guard| guard.stdin.as_ref());
        let pipe = pipe.map(AsRawFd::as_raw_fd);
        // SAFETY: only calls prctl, getpid and write, and allocates nothing, which is fine between
        // fork and exec. The thread that starts a program lives as long as the program, so the
        // signal means that usrdeckd is gone. The guard keeps the pipe open until after the start.
        unsafe {
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0 {
                    return Err(io::Error::last_os_error());
                }
                if let Some(pipe) = pipe {
                    let mut line = [0; 12];
                    let mut rest = &mut line[..];
                    writeln!(rest, "{}", libc::getpid())?;
                    let left = rest.len();
                    let count = line.len() - left;
                    if libc::write(pipe, line.as_ptr().cast(), count) != count as isize {
                        return Err(io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
        match command.spawn() {
            Ok(child) => Ok((child, Self { guard })),
            Err(error) => {
                if let Some(guard) = &mut guard {
                    let _ = guard.kill();
                    let _ = guard.wait();
                }
                Err(error)
            }
        }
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

fn guard() -> io::Result<Child> {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", GUARD]);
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

pub const NO_PROGRAM: &str = "is missing or not executable";

pub fn is_program(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|info| info.is_file() && info.permissions().mode() & 0o111 != 0)
}

pub fn mode(file: &File) -> Option<u32> {
    file.metadata().ok().map(|info| info.permissions().mode())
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
