// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Volumes of the computer and its apps.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod system;

#[cfg(test)]
pub use system::full;
#[cfg(target_os = "windows")]
pub use system::toggle_microphone;
pub use system::{AWAY, Link, MOST, NONE, Part, connect};
#[cfg(target_os = "linux")]
pub use system::{LONGEST, VERSION, app_name, greet, property};

pub const AGAIN: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Output,
    Input,
    App,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Volumed {
    pub kind: Kind,
    /// Settings keep the one of an app, so it has to stay the same.
    pub name: String,
    /// What to show instead, if there is something better.
    pub title: Option<String>,
    /// An app may play several streams. They change together.
    pub parts: Vec<Part>,
    pub muted: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sound {
    /// The default devices.
    pub output: Option<Volumed>,
    pub input: Option<Volumed>,
    /// By name, those that play first.
    pub apps: Vec<Volumed>,
    pub outputs: Vec<Device>,
    /// Without the copies of outputs.
    pub inputs: Vec<Device>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    /// Stays the same after a restart.
    pub id: String,
    pub is_default: bool,
    pub what: Volumed,
}

impl Volumed {
    pub fn shown_name(&self) -> &str {
        self.title.as_deref().unwrap_or(&self.name)
    }

    /// Of the loudest channel, 1 is 100 %.
    pub fn volume(&self) -> f32 {
        system::loudest(&self.parts)
    }
}

pub fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}
