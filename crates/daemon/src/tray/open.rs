// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Starts the editor.

use std::ffi::OsString;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;

const EDITOR: &str = "usrdeck";

pub fn editor(token: Option<String>) {
    if is_open() {
        return;
    }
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

/// Looks for a running editor of this user.
fn is_open() -> bool {
    let user = rustix::process::geteuid().as_raw();
    let is_editor = |folder: &Path| {
        let program = folder.join("exe").read_link();
        folder.metadata().is_ok_and(|data| data.uid() == user)
            && program.is_ok_and(|path| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                // After an update, the program of the old version has no file any more.
                name.strip_suffix(" (deleted)").unwrap_or(&name) == EDITOR
            })
    };
    let Ok(processes) = std::fs::read_dir("/proc") else {
        return false;
    };
    processes.flatten().any(|entry| is_editor(&entry.path()))
}
