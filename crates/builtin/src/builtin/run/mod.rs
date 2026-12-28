// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Runs commands and opens files and addresses.

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod system;

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

use serde_json::Value;
use usrdeck_core::action::ActionInfo;

use super::{Action, Context, Now};
use crate::fields;
use crate::pen::{Pen, TEXT};
use crate::worker::{Out, spawn, switch, text};

pub fn run_info() -> ActionInfo {
    let mut settings = vec![
        fields::program("command", "Command", "firefox --private-window", false),
        fields::folder("folder", "Folder"),
        fields::text("name", "Name", ""),
        fields::note(
            fields::switch("report", "Show the result", false),
            "Shows whether the command worked when it ends",
        ),
    ];
    settings.extend(system::shell_field());
    fields::action(
        "builtin/run",
        "Run a command",
        "System",
        "terminal-window",
        fields::ALL,
        "Starts a program or a line for the shell",
        settings,
    )
}

pub fn open_info() -> ActionInfo {
    fields::action(
        "builtin/open",
        "Open",
        "System",
        "arrow-square-out",
        fields::ALL,
        "Opens a program, or a file, a folder or an address with its usual app",
        vec![
            fields::program(
                "target",
                "Program, file or address",
                "https://usrutils.org",
                true,
            ),
            fields::text("name", "Name", ""),
        ],
    )
}

#[derive(Default)]
pub struct Run {
    command: String,
    shell: String,
    folder: String,
    name: String,
    report: bool,
}

impl Action for Run {
    fn settings(&mut self, settings: &Value) {
        self.command = text(settings, "command", "").trim().into();
        self.shell = text(settings, "shell", "").into();
        self.folder = text(settings, "folder", "").into();
        self.name = text(settings, "name", "").into();
        self.report = switch(settings, "report", false);
    }

    fn press(&mut self, cx: &Context) {
        let way = Way {
            shell: &self.shell,
            folder: &self.folder,
            report: self.report,
        };
        run(&self.command, &way, cx.item, cx.out);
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

/// How to run a command.
#[derive(Default)]
pub struct Way<'a> {
    /// One of several, where the system has them.
    pub shell: &'a str,
    pub folder: &'a str,
    /// Tell when it has ended.
    pub report: bool,
}

/// Runs a line of the shell. It goes on when usrdeck ends.
pub fn run(line: &str, way: &Way, item: &str, out: &Out) {
    if line.is_empty() {
        out.failed(item, "No command is set");
        return;
    }
    let mut command = system::shell(way.shell, line);
    if !way.folder.is_empty() {
        command.current_dir(home(way.folder));
    }
    start(command, line, way.report, item, out);
}

pub fn open(target: &str, item: &str, out: &Out) {
    if target.is_empty() {
        out.failed(item, "No program, file or address is set");
        return;
    }
    if !is_address(target) && !is_command(target) {
        let path = home(target);
        if !path.exists() {
            out.failed(item, format!("{} does not exist", path.display()));
            return;
        }
    }
    system::open(target, item, out);
}

pub use system::open_app;

/// The first word of a line and the rest. A name with spaces is in quotes.
fn split(target: &str) -> (&str, &str) {
    let quoted = target
        .strip_prefix('"')
        .and_then(|rest| rest.split_once('"'));
    quoted.unwrap_or_else(|| {
        let line = target.trim_start();
        line.split_once(char::is_whitespace).unwrap_or((line, ""))
    })
}

/// A program, maybe with more behind it. What exists as a file is opened and not started.
fn is_command(target: &str) -> bool {
    !is_address(target) && !home(target).exists() && system::program(split(target).0).is_some()
}

/// Such as `https://usrutils.org`, `mailto:me` and `spotify:`.
fn is_address(target: &str) -> bool {
    target.split_once(':').is_some_and(|(scheme, _)| {
        // Windows has drives with one letter.
        scheme.len() > 1
            && scheme.starts_with(|first: char| first.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|letter| letter.is_ascii_alphanumeric() || "+-.".contains(letter))
            && !home(target).exists()
    })
}

/// `~/Music` and `Music` are in the home folder.
pub fn home(path: &str) -> PathBuf {
    let folder = crate::system::home().unwrap_or_default();
    match path.strip_prefix('~') {
        Some(rest) => folder.join(rest.trim_start_matches(std::path::is_separator)),
        None => folder.join(path),
    }
}

fn start(command: Command, line: &str, report: bool, item: &str, out: &Out) {
    let mut command = command;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    system::detach(&mut command);
    let child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            out.failed(item, format!("The command did not start: {error}"));
            return;
        }
    };
    watch(child, line, report, item, out);
}

/// Somebody has to wait for it, or it stays in the process list after its end.
fn watch(mut child: Child, line: &str, report: bool, item: &str, out: &Out) {
    let (item, line, out) = (item.to_string(), line.to_string(), out.clone());
    spawn("command", move || {
        let end = child.wait();
        match end {
            Ok(end) if end.success() && report => out.done(&item),
            // This is always worth a word.
            Ok(end) if system::is_missing(end, &line) => {
                out.failed(&item, "The program was not found")
            }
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
    use usrdeck_core::provider::FromProvider;

    #[test]
    fn addresses_are_told_from_files() {
        assert!(is_address("https://usrutils.org") && is_address("spotify:"));
        assert!(!is_address("notes.txt") && !is_address("a b: c"));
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
