// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What ends the daemon from outside, beside `usrdeckctl quit`: a signal on Linux, and on Windows
//! Ctrl+C, the end of the session or an installer that needs the files.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::{watch, watch_plugin};
#[cfg(windows)]
pub use windows::{watch, watch_plugin};
