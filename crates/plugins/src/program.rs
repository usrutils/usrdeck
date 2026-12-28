// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Runs the program of a plugin, and everything it starts, until it has to go.

use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use crate::limits::{MESSAGE, Pace};
use crate::log::Log;
pub use crate::system::reason;
use crate::system::{self, Family};

/// How long a program may take to end by itself.
const GRACE: Duration = Duration::from_secs(1);
/// One of usrdeck may have something to finish, such as a sign-in.
const OWN_GRACE: Duration = Duration::from_millis(2500);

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
    #[cfg(windows)]
    "APPDATA",
    #[cfg(windows)]
    "LOCALAPPDATA",
    #[cfg(windows)]
    "PROGRAMDATA",
    #[cfg(windows)]
    "SYSTEMDRIVE",
    #[cfg(windows)]
    "SYSTEMROOT",
    #[cfg(windows)]
    "USERNAME",
    #[cfg(windows)]
    "USERPROFILE",
    #[cfg(windows)]
    "WINDIR",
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
    family: Family,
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
            .stderr(Stdio::piped());
        let (mut child, family) = Family::start(&mut command, launch.is_own, log)?;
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
        let wait_for_end = system::end_of(&child)?;
        thread::spawn(move || {
            wait_for_end();
            hear(Heard::Ended);
        });
        let program = Self {
            child,
            family,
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
            self.family.ask(&self.child);
            GRACE
        };
        let until = Instant::now() + grace;
        while !system::is_over(&mut self.child) && Instant::now() < until {
            thread::sleep(Duration::from_millis(10));
        }
        self.collect()
    }

    /// Ends what is left of it at once.
    pub fn collect(&mut self) -> Option<ExitStatus> {
        self.family.kill(&self.child);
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
