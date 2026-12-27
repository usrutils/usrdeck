// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Stream controllers: real ones over USB, and one in memory for tests and for `--simulate`.
//!
//! `Screen` is what programs use. It finds a deck, waits for one to be plugged in, and sends the
//! pictures that changed.

mod holder;
mod hotplug;
mod screen;
mod simulated;
mod usb;

use std::sync::Arc;

use image::RgbaImage;
use usrdeck_core::ipc::Input;
use usrdeck_core::model::DeckInfo;

pub use screen::{Event, Screen};
pub use simulated::{Sent, Simulated};
pub use usb::Usb;

/// A deck that is open. The size of a picture is the size of the key or a part of the strip.
pub trait Deck: Send {
    fn info(&self) -> &DeckInfo;
    fn set_key(&mut self, key: u8, picture: &RgbaImage) -> Result<(), String>;
    /// Puts a picture as high as the strip at `x`. The rest stays as it is.
    fn set_strip(&mut self, x: u32, picture: &RgbaImage) -> Result<(), String>;
    fn set_brightness(&mut self, percent: u8) -> Result<(), String>;
    /// Back to what the deck shows without a program.
    fn reset(&mut self) -> Result<(), String>;
}

/// What an open deck reports, from a thread of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    Input(Input),
    /// It was unplugged, or reading from it failed.
    Lost,
}

pub type Listener = Arc<dyn Fn(Signal) + Send + Sync>;

/// Where decks come from.
pub trait Source: Send {
    /// Opens the first deck. None: there is no deck. An error: there is one, but it cannot be used,
    /// and the text says why.
    fn open(&mut self, listener: Listener) -> Result<Option<Box<dyn Deck>>, String>;

    /// Calls back when a deck may have been plugged in.
    fn watch(&mut self, changed: Box<dyn Fn() + Send>);
}
