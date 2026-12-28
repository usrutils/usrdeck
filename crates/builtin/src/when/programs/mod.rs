// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Which programs run, from the names of all processes. Nothing of it is kept or passed on
//! except whether a program that somebody asked for is among them.

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod system;

#[cfg(target_os = "linux")]
pub use system::base;
pub use system::{Programs, Wanted};
#[cfg(target_os = "windows")]
pub use system::{name_of, names_of};
