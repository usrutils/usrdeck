// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Starts the editor. If it is open already, it brings its window to the front and ends.

use std::process::{Command, Stdio};

use usrdeck_core::process::{own_program, start_detached};

const EDITOR: &str = "usrdeck";

pub fn editor(token: Option<String>) {
    let mut command = Command::new(own_program(EDITOR));
    command.stdin(Stdio::null()).stdout(Stdio::null());
    if let Some(token) = token {
        command.env("XDG_ACTIVATION_TOKEN", token);
    }
    if let Err(error) = start_detached(command) {
        eprintln!("usrdeckd: cannot start {EDITOR}: {error}");
    }
}
