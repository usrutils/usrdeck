// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Use, memory and temperature of the graphics card.

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod system;

pub use system::Gpu;

/// What the card does not tell is missing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    /// From 0 to 1.
    pub load: Option<f32>,
    /// Used and all memory in bytes.
    pub memory: Option<(f32, f32)>,
    /// In degrees Celsius.
    pub heat: Option<f32>,
}
