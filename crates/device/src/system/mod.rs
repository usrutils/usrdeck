// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What each system knows about its HID devices.
//!
//! - `devices()`: the names of all of them, so that a change is seen without opening anything
//! - `port(path)`: where one is plugged in, and how fast that is in Mbit/s
//! - `locked(path, name)`: what the user can do when usrdeck has no rights for it
//! - `Holder`: the program that already uses a deck
//! - `watch(changed)`: calls back when one appears

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::*;
#[cfg(windows)]
pub use windows::*;
