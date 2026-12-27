// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Starts the editor. If it is open already, it brings its window to the front and ends.

use std::ffi::OsString;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::thread;

const EDITOR: &str = "usrdeck";

pub fn editor(token: Option<String>) {
    let mut command = Command::new(program());
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .process_group(0);
    if let Some(token) = token {
        command.env("XDG_ACTIVATION_TOKEN", token);
    }
    match command.spawn() {
        // Somebody has to wait for it, or it stays in the process list when it ends.
        Ok(mut child) => drop(thread::spawn(move || child.wait())),
        Err(error) => eprintln!("usrdeckd: cannot start {EDITOR}: {error}"),
    }
}

/// The one that came with this daemon, or else the one in PATH.
fn program() -> OsString {
    let beside = std::env::current_exe().map(|own| own.with_file_name(EDITOR));
    match beside {
        Ok(path) if path.is_file() => path.into(),
        _ => EDITOR.into(),
    }
}
