// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The shell and the usual apps of Linux.

use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitStatus};

use usrdeck_core::action::Field;

use super::{Way, home, is_address, is_command, run, start};
use crate::worker::Out;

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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;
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
