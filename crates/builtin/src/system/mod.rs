// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Small questions that each system answers in its own way.

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod answers;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod answers;

#[cfg(target_os = "windows")]
pub use answers::{Com, Signal, app, app_id, app_title, file_of, file_of_window};
pub use answers::{home, since_start, watch, zone_mark};
