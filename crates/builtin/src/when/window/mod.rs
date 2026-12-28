// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Which program the window in front belongs to. Titles are never asked for or looked at, and
//! nothing of this is written down anywhere.

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod system;

pub use system::{Eye, NOTE, clean};

/// The names of the program, or none without a window in front. Err: why nobody knows.
pub type Front = Result<Vec<String>, String>;
