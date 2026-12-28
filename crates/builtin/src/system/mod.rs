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
pub use answers::{Com, Signal, app_id, app_title};
pub use answers::{home, since_start, watch, zone_mark};
