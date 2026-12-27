// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Runs the program of a plugin, and everything it starts, until it has to go.

use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use crate::limits::{MESSAGE, Pace};
use crate::log::Log;

/// How long a program may take to end by itself.
const GRACE: Duration = Duration::from_secs(1);
/// One of usrdeck may have something to finish, such as a sign-in.
const OWN_GRACE: Duration = Duration::from_millis(2500);
/// Waits until usrdeckd closes the pipe, which also happens when it crashes. Then it ends the
/// group of the plugin. PR_SET_PDEATHSIG alone does not reach what a plugin started. There is no
/// `--` before the number, because dash, the shell of Debian and Ubuntu, ends with an error there.
const GUARD: &str = r#"read -r _; kill -TERM "-$1"; sleep 1; kill -KILL "-$1""#;

/// What systemd and the tests tell usrdeckd is not for others.
const PRIVATE: &[&str] = &[
    "CREDENTIALS_DIRECTORY",
    "INVOCATION_ID",
    "JOURNAL_STREAM",
    "LISTEN_FDNAMES",
    "LISTEN_FDS",
    "LISTEN_PID",
    "MAINPID",
    "MANAGERPID",
    "MEMORY_PRESSURE_WATCH",
    "MEMORY_PRESSURE_WRITE",
    "NOTIFY_SOCKET",
    "SYSTEMD_EXEC_PID",
    "USRDECK_TRAY",
    "WATCHDOG_PID",
    "WATCHDOG_USEC",
];
/// All that a plugin of usrdeck gets, unless it starts programs of the user. The names that end
/// with _ stand for all that start like that.
const NEEDED: &[&str] = &[
    "ALL_PROXY",
    "DBUS_SESSION_BUS_ADDRESS",
    "HOME",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "LANG",
    "LANGUAGE",
    "LC_",
    "LD_LIBRARY_PATH",
    "NO_PROXY",
    "PATH",
    "PIPEWIRE_",
    "PULSE_",
    "RUST_BACKTRACE",
    "SSL_CERT_",
    "TEMP",
    "TMP",
    "TMPDIR",
    "TZ",
    "USER",
    "USRDECK_HOME",
    "XDG_",
];

/// Lines that wait for a program that does not read them.
const WAITING: usize = 2000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Launch {
    pub program: PathBuf,
    pub arguments: Vec<OsString>,
    pub folder: PathBuf,
    pub environment: Vec<(&'static str, String)>,
    /// Lines on the standard output are messages. Otherwise they go to the log.
    pub is_talking: bool,
    /// The first line on the standard input. Without it and `is_talking` there is no input.
    pub first_line: Option<String>,
    /// A part of usrdeck. It ends when its input does, together with what it started.
    pub is_own: bool,
    /// It gets only the variables that it needs.
    pub is_bare: bool,
}

pub enum Heard {
    Line(String),
    /// It sent something that is not allowed.
    Broken(String),
    /// It is gone, but was not collected yet.
    Ended,
}

pub struct Program {
    child: Child,
    guard: Option<Child>,
    input: Option<SyncSender<String>>,
    pub started: Instant,
    is_own: bool,
}

impl Program {
    /// `hear` is called on other threads.
    pub fn start(
        launch: &Launch,
        log: &Log,
        hear: impl Fn(Heard) + Clone + Send + 'static,
    ) -> io::Result<Self> {
        let has_input = launch.is_talking || launch.first_line.is_some();
        let mut command = Command::new(&launch.program);
        if launch.is_bare {
            command.env_clear().envs(needed());
        }
        for name in PRIVATE {
            command.env_remove(name);
        }
        command
            .args(&launch.arguments)
            .current_dir(&launch.folder)
            .envs(launch.environment.iter().map(|(key, value)| (key, value)))
            .stdin(if has_input {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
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
        let mut child = command.spawn()?;
        let guard = (!launch.is_own).then(|| guard(child.id()));
        if let Some(Err(error)) = &guard {
            log.add(&format!("usrdeck: nobody looks after the plugin: {error}"));
        }
        if let Some(errors) = child.stderr.take() {
            log.follow(errors);
        }
        if let Some(output) = child.stdout.take() {
            if launch.is_talking {
                read_lines(output, hear.clone());
            } else {
                log.follow(output);
            }
        }
        let input = child.stdin.take().map(|mut pipe| {
            let (input, lines) = sync_channel::<String>(WAITING);
            thread::spawn(move || {
                for line in lines {
                    if pipe.write_all(line.as_bytes()).is_err() || pipe.flush().is_err() {
                        break;
                    }
                }
            });
            input
        });
        let id = child.id();
        thread::spawn(move || {
            wait_without_collecting(id);
            hear(Heard::Ended);
        });
        let program = Self {
            child,
            guard: guard.and_then(Result::ok),
            input,
            started: Instant::now(),
            is_own: launch.is_own,
        };
        if let Some(line) = &launch.first_line {
            program.send(line.clone());
        }
        Ok(program)
    }

    /// False: the program does not read its messages.
    pub fn send(&self, mut line: String) -> bool {
        line.push('\n');
        match &self.input {
            Some(input) => input.try_send(line).is_ok(),
            None => true,
        }
    }

    /// Asks it and what it started to end, and ends it with everything it started if it does not.
    pub fn stop(mut self) -> Option<ExitStatus> {
        self.input = None;
        let grace = if self.is_own {
            // The signal could be faster than the last messages.
            OWN_GRACE
        } else {
            let group = -(self.child.id() as i32);
            // SAFETY: takes only numbers. The program is the first of its own group, and was not
            // collected yet, so the number belongs to it.
            unsafe { libc::kill(group, libc::SIGTERM) };
            GRACE
        };
        let until = Instant::now() + grace;
        while !is_over(self.child.id()) && Instant::now() < until {
            thread::sleep(Duration::from_millis(10));
        }
        self.collect()
    }

    /// Ends what is left of it at once.
    pub fn collect(&mut self) -> Option<ExitStatus> {
        // First, because the number of the group can belong to somebody else afterwards.
        if let Some(mut guard) = self.guard.take() {
            let _ = guard.kill();
            let _ = guard.wait();
        }
        // SAFETY: as above.
        unsafe { libc::kill(-(self.child.id() as i32), libc::SIGKILL) };
        self.child.wait().ok()
    }
}

fn needed() -> impl Iterator<Item = (OsString, OsString)> {
    std::env::vars_os().filter(|(name, _)| {
        let name = name.to_string_lossy().to_uppercase();
        NEEDED
            .iter()
            .any(|needed| name == *needed || needed.ends_with('_') && name.starts_with(needed))
    })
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

fn wait_without_collecting(id: u32) {
    while wait(id, 0).is_none() {
        if io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            break;
        }
    }
}

fn is_over(id: u32) -> bool {
    // SAFETY: waitid filled it, and leaves zeros when the program still runs.
    wait(id, libc::WNOHANG).is_none_or(|info| unsafe { info.si_pid() } != 0)
}

fn read_lines(output: impl Read + Send + 'static, hear: impl Fn(Heard) + Send + 'static) {
    thread::spawn(move || {
        let mut output = BufReader::new(output);
        let mut pace = Pace::new();
        loop {
            let mut line = Vec::new();
            let limit = MESSAGE as u64 + 1;
            match (&mut output).take(limit).read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            if line.len() > MESSAGE {
                let limit = MESSAGE / 1024 / 1024;
                hear(Heard::Broken(format!(
                    "It wrote a line of more than {limit} MiB"
                )));
                break;
            }
            pace.wait(line.len());
            match String::from_utf8(line) {
                Ok(line) if line.trim().is_empty() => {}
                Ok(line) => hear(Heard::Line(line)),
                Err(_) => hear(Heard::Broken("It wrote text that is not UTF-8".into())),
            }
        }
    });
}
