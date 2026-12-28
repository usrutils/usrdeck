// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The icon in the tray of the desktop.

pub mod icon;
#[cfg(target_os = "linux")]
mod linux;
pub mod menu;
#[cfg(windows)]
mod windows;

use std::sync::mpsc::SyncSender;

use usrdeck_core::ipc::{Call, Request, Status};

use crate::daemon::Event;

#[cfg(target_os = "linux")]
pub use linux::Tray;
#[cfg(windows)]
pub use windows::Tray;

/// No connection of the socket has this number, so the replies go nowhere.
const NOBODY: u64 = u64::MAX;

/// What the icon and its menu show.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub status: Status,
    /// Id and name of each profile.
    pub profiles: Vec<(String, String)>,
    /// Id and name of each page of the open profile.
    pub pages: Vec<(String, String)>,
}

/// One line about the deck.
pub fn tip(view: &View) -> String {
    let status = &view.status;
    let deck = match (&status.problem, &status.deck) {
        (Some(problem), _) => return problem.clone(),
        (None, None) => return "No deck is connected".into(),
        (None, Some(deck)) => &deck.name,
    };
    let name = |all: &[(String, String)], id: &str| {
        let entry = all.iter().find(|(other, _)| other == id);
        entry.map(|(_, name)| name.clone()).unwrap_or_default()
    };
    let profile = name(&view.profiles, &status.profile);
    let page = name(&view.pages, &status.page);
    format!("{deck}: {profile}, {page}")
}

/// A daemon that is too busy for a click loses it, instead of holding up the tray.
fn request(events: &SyncSender<Event>, call: Call) {
    let request = Request { id: 0, call };
    let _ = events.try_send(Event::Request(NOBODY, request));
}
