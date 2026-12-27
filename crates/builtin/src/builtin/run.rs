// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Runs commands and opens files and addresses.

use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde_json::Value;
use usrdeck_core::action::ActionInfo;

use super::{Action, Context, Now};
use crate::fields;
use crate::pen::{Pen, TEXT};
use crate::worker::{Out, spawn, switch, text};

pub fn run_info() -> ActionInfo {
    fields::action(
        "builtin/run",
        "Run a command",
        "System",
        "terminal-window",
        fields::ALL,
        "Starts a program or a line for the shell",
        vec![
            fields::text("command", "Command", "firefox --private-window"),
            fields::folder("folder", "Folder"),
            fields::text("name", "Name", ""),
            fields::note(
                fields::switch("report", "Show the result", false),
                "Shows whether the command worked when it ends",
            ),
        ],
    )
}

pub fn open_info() -> ActionInfo {
    fields::action(
        "builtin/open",
        "Open",
        "System",
        "arrow-square-out",
        fields::ALL,
        "Opens a file, a folder or an address with its usual app",
        vec![
            fields::text("target", "File or address", "https://usrutils.org"),
            fields::text("name", "Name", ""),
        ],
    )
}

#[derive(Default)]
pub struct Run {
    command: String,
    folder: String,
    name: String,
    report: bool,
}

impl Action for Run {
    fn settings(&mut self, settings: &Value) {
        self.command = text(settings, "command", "").trim().into();
        self.folder = text(settings, "folder", "").into();
        self.name = text(settings, "name", "").into();
        self.report = switch(settings, "report", false);
    }

    fn press(&mut self, cx: &Context) {
        run(&self.command, &self.folder, self.report, cx.item, cx.out);
    }

    fn draw(&mut self, pen: &mut Pen, _now: Now) {
        pen.button("terminal-window", TEXT, &self.name);
    }
}

#[derive(Default)]
pub struct Open {
    target: String,
    name: String,
}

impl Action for Open {
    fn settings(&mut self, settings: &Value) {
        self.target = text(settings, "target", "").trim().into();
        self.name = text(settings, "name", "").into();
    }

    fn press(&mut self, cx: &Context) {
        open(&self.target, cx.item, cx.out);
    }

    fn draw(&mut self, pen: &mut Pen, _now: Now) {
        pen.button("arrow-square-out", TEXT, &self.name);
    }
}

/// Runs a line of the shell. It goes on when usrdeck ends.
pub fn run(line: &str, folder: &str, report: bool, item: &str, out: &Out) {
    if line.is_empty() {
        out.failed(item, "No command is set");
        return;
    }
    let mut command = Command::new("sh");
    command.arg("-c").arg(line);
    if !folder.is_empty() {
        command.current_dir(home(folder));
    }
    start(command, report, item, out);
}

pub fn open(target: &str, item: &str, out: &Out) {
    if target.is_empty() {
        out.failed(item, "No file or address is set");
        return;
    }
    let mut command = Command::new("xdg-open");
    if is_address(target) {
        command.arg(target);
    } else {
        let path = home(target);
        if !path.exists() {
            out.failed(item, format!("{} does not exist", path.display()));
            return;
        }
        command.arg(path);
    }
    start(command, false, item, out);
}

/// Such as `https://usrutils.org`, `mailto:me` and `spotify:`.
fn is_address(target: &str) -> bool {
    target.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|first: char| first.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|letter| letter.is_ascii_alphanumeric() || "+-.".contains(letter))
            && !home(target).exists()
    })
}

/// `~/Music` and `Music` are in the home folder.
fn home(path: &str) -> PathBuf {
    let folder = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    match path.strip_prefix('~') {
        Some(rest) => folder.join(rest.trim_start_matches('/')),
        None => folder.join(path),
    }
}

fn start(mut command: Command, report: bool, item: &str, out: &Out) {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            out.failed(item, format!("The command did not start: {error}"));
            return;
        }
    };
    // Somebody has to wait for it, or it stays in the process list after its end.
    let (item, out) = (item.to_string(), out.clone());
    spawn("command", move || {
        let end = child.wait();
        // The shell says 127 when it does not find the program, and that is always worth a word.
        match end {
            Ok(end) if end.success() && report => out.done(&item),
            Ok(end) if end.code() == Some(127) => out.failed(&item, "The program was not found"),
            Ok(end) if !end.success() && report => {
                out.failed(&item, format!("The command failed: {end}"));
            }
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;
    use usrdeck_core::provider::FromProvider;

    fn result(line: &str) -> FromProvider {
        let (outbox, inbox) = channel();
        run(line, "", true, "a", &Out::new("test", outbox));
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
    fn addresses_are_told_from_files() {
        assert!(is_address("https://usrutils.org") && is_address("spotify:"));
        assert!(!is_address("/tmp/a:b") && !is_address("notes.txt") && !is_address("a b: c"));
    }

    #[test]
    fn missing_files_are_not_opened() {
        let (outbox, inbox) = channel();
        open("/no/such/file", "a", &Out::new("test", outbox));
        assert!(matches!(
            inbox.try_recv().unwrap().1,
            FromProvider::Failed { .. }
        ));
    }
}
