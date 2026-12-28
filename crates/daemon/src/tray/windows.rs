// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What the hidden window shows for us, see `shell`.

use std::process::{Command, Stdio};
use std::sync::mpsc::SyncSender;

use usrdeck_core::process::{own_program, start_detached};

use super::{View, request};
use crate::daemon::Event;
use crate::shell::{self, Order};

const EDITOR: &str = "usrdeck";

pub struct Tray;

impl Tray {
    /// Nothing is in the tray before the first `show`.
    pub fn start(events: SyncSender<Event>) -> Self {
        shell::send(Order::Clicks(Box::new(move |call| match call {
            Some(call) => request(&events, call),
            None => open_editor(),
        })));
        Self
    }

    /// None takes the icon away. It is fine to call this when nothing changed.
    pub fn show(&self, view: Option<View>) {
        shell::send(Order::Show(view.map(Box::new), None));
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        shell::remove_icon();
    }
}

fn open_editor() {
    let mut command = Command::new(own_program(EDITOR));
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Err(error) = start_detached(command) {
        eprintln!("usrdeckd: cannot start {EDITOR}: {error}");
    }
}
