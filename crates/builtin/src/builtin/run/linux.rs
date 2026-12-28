// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The shell and the usual apps of Linux.

use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use usrdeck_core::action::Field;

use super::{Way, home, is_address, is_command, run, start};
use crate::worker::{Out, spawn};

/// There is one that everybody means.
pub fn shell_field() -> Option<Field> {
    None
}

pub fn shell(_name: &str, line: &str) -> Command {
    let mut command = Command::new("sh");
    command.arg("-c").arg(line);
    command
}

pub fn detach(command: &mut Command) {
    command.process_group(0);
}

/// The shell says 127 when it does not find the program.
pub fn is_missing(end: ExitStatus, _line: &str) -> bool {
    end.code() == Some(127)
}

pub fn program(name: &str) -> Option<PathBuf> {
    let is_program = |path: &PathBuf| {
        let info = path.metadata();
        info.is_ok_and(|info| info.is_file() && info.permissions().mode() & 0o111 != 0)
    };
    if name.contains('/') {
        return Some(home(name)).filter(is_program);
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut all = std::env::split_paths(&path).map(|folder| folder.join(name));
    all.find(is_program)
}

pub fn open(target: &str, item: &str, out: &Out) {
    if is_command(target) {
        run(target, &Way::default(), item, out);
        return;
    }
    let mut command = Command::new("xdg-open");
    if is_address(target) {
        command.arg(target);
    } else {
        command.arg(home(target));
    }
    start(command, target, false, item, out);
}

/// Only an early end counts. Some ways to open an app last as long as the app runs.
const EARLY: Duration = Duration::from_secs(10);

/// Opens the app for an address that only this app knows, and tells when there is none.
pub fn open_app(address: &str, name: &'static str, item: &str, out: &Out) {
    let mut command = Command::new("xdg-open");
    command.arg(address);
    start_app(command, name, item, out);
}

fn start_app(mut command: Command, name: &'static str, item: &str, out: &Out) {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    detach(&mut command);
    let (item, out) = (item.to_owned(), out.clone());
    spawn("app", move || {
        let start = Instant::now();
        let is_open = match command.status() {
            Ok(end) => end.success() || start.elapsed() > EARLY,
            Err(_) => false,
        };
        if !is_open {
            out.failed(&item, format!("No app for {name} was found"));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use usrdeck_core::provider::FromProvider;

    fn result(line: &str) -> FromProvider {
        let (outbox, inbox) = channel();
        let way = Way {
            report: true,
            ..Way::default()
        };
        run(line, &way, "a", &Out::new("test", outbox));
        inbox.recv_timeout(Duration::from_secs(5)).unwrap().1
    }

    #[test]
    fn a_missing_app_is_reported() {
        let (outbox, inbox) = channel();
        let out = Out::new("test", outbox);
        for command in ["false", "/no/such/program"] {
            start_app(Command::new(command), "Tidal", "a", &out);
            let told = inbox.recv_timeout(Duration::from_secs(5)).unwrap().1;
            let FromProvider::Failed { message, .. } = told else {
                panic!("it was found");
            };
            assert_eq!(message, "No app for Tidal was found");
        }
    }

    #[test]
    fn commands_report_their_end() {
        assert!(matches!(result("true"), FromProvider::Done { .. }));
        assert!(matches!(result("exit 3"), FromProvider::Failed { .. }));
        let FromProvider::Failed { message, .. } = result("no-such-program-here") else {
            panic!("it was found");
        };
        assert_eq!(message, "The program was not found");
        assert!(matches!(result(""), FromProvider::Failed { .. }));
    }

    #[test]
    fn programs_are_told_from_files() {
        for command in [
            "true",
            "env A=b:c true",
            "/bin/sh -c true",
            "\"/bin/sh\" -c true",
        ] {
            assert!(is_command(command), "{command}");
        }
        for other in [
            "/bin/sh",
            "/tmp",
            "/no/such/file",
            "no-such-program-here --now",
            "https://usrutils.org",
            "mailto:me",
        ] {
            assert!(!is_command(other), "{other}");
        }
    }
}
