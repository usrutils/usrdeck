// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Stream controllers: real ones over USB, and some in memory for tests and for `--simulate`.
//!
//! `Decks` is what programs use. It finds decks, waits for more to be plugged in, and gives a
//! `Screen` for each of them, which sends the pictures that changed.

mod decks;
mod models;
pub mod reports;
mod screen;
mod simulated;
mod system;
mod traffic;
mod usb;

use std::sync::Arc;

use image::RgbaImage;
use usrdeck_core::deck::Facts;
use usrdeck_core::ipc::Input;
use usrdeck_core::model::DeckInfo;

pub use decks::{Decks, Event};
pub use screen::{End, Screen};
pub use simulated::{Sent, Simulated};
pub use usb::Usb;

/// A deck that is open. The size of a picture is the size of the key or a part of the strip.
/// Sending returns how many bytes the picture had.
pub trait Deck: Send {
    fn info(&self) -> &DeckInfo;
    fn facts(&self) -> Facts;
    /// A touch key gets the color of the picture.
    fn set_key(&mut self, key: u8, picture: &RgbaImage) -> Result<usize, String>;
    /// Puts a picture as high as the strip at `x`. The rest stays as it is.
    fn set_strip(&mut self, x: u32, picture: &RgbaImage) -> Result<usize, String>;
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

/// A deck that is plugged in, but cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blocked {
    /// None when even looking for decks failed.
    pub deck: Option<DeckInfo>,
    /// Why, for the user.
    pub problem: String,
}

#[derive(Default)]
pub struct Found {
    pub decks: Vec<Box<dyn Deck>>,
    pub blocked: Vec<Blocked>,
}

/// Where decks come from.
pub trait Source: Send {
    /// Opens all decks but those in `open`, by `DeckInfo::id`. `listener` makes the listener for a
    /// deck.
    fn open(&mut self, open: &[String], listener: &dyn Fn(&str) -> Listener) -> Found;

    /// Calls back when a deck may have been plugged in.
    fn watch(&mut self, changed: Box<dyn Fn() + Send>);
}
