// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::io;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

pub fn start(mut command: Command) -> io::Result<Child> {
    command.process_group(0).spawn()
}

pub fn open(target: &str) -> io::Result<()> {
    let mut command = Command::new("xdg-open");
    command
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    super::start_detached(command)
}

pub fn rename(name: &str) {
    // It works without.
    let _ = std::fs::write("/proc/self/comm", name);
}

/// Of the process that reads it, so only for one that this program starts.
pub fn this_program() -> PathBuf {
    "/proc/self/exe".into()
}
