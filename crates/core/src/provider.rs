// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! How actions and the daemon talk. Built-in actions, native plugins and Elgato plugins all use
//! these messages. Native plugins get them as JSON, one per line, on their standard input.

use std::sync::mpsc::Sender;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::action::{ActionInfo, Place};
use crate::draw::Drawing;
use crate::model::Look;
use crate::units::Units;

/// To a provider. `item` is `Item::id`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum ToProvider {
    /// The item is on the deck now. Draw it. Comes again when the item moves.
    Show {
        item: String,
        action: String,
        settings: Value,
        place: Place,
        /// The key or dial, counted from 0. For a widget it is the first dial below.
        #[serde(default)]
        position: u8,
        width: u32,
        height: u32,
        /// What the user chose. The daemon puts the title and the icon into the drawing, unless it
        /// says `Drawing::has_look`. `Show` comes again when one of the two changes.
        #[serde(default, skip_serializing_if = "Look::is_empty")]
        look: Look,
    },
    /// It is not on the deck any more. Do not draw it.
    Hide {
        item: String,
    },
    Settings {
        item: String,
        settings: Value,
    },
    KeyDown {
        item: String,
    },
    KeyUp {
        item: String,
    },
    /// Clockwise is positive.
    DialTurn {
        item: String,
        dial: u8,
        steps: i32,
        pressed: bool,
    },
    DialDown {
        item: String,
        dial: u8,
    },
    DialUp {
        item: String,
        dial: u8,
    },
    /// The place is inside the widget.
    Tap {
        item: String,
        x: u32,
        y: u32,
        long: bool,
    },
    Swipe {
        item: String,
        from: (u32, u32),
        to: (u32, u32),
    },
    /// From an HTML settings page.
    Page {
        item: String,
        message: Value,
    },
    /// Which units to use, never `system`. Comes before the first `Show` and after a change.
    Units(Units),
}

/// From a provider.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum FromProvider {
    /// Replaces the list from before.
    Actions {
        actions: Vec<ActionInfo>,
    },
    Draw {
        item: String,
        drawing: Drawing,
    },
    /// The action changed its own settings. They are saved.
    Settings {
        item: String,
        settings: Value,
    },
    /// Shows for a moment that it did or did not work.
    Done {
        item: String,
    },
    Failed {
        item: String,
        message: String,
    },
    /// To an HTML settings page.
    Page {
        item: String,
        message: Value,
    },
    /// Something only the daemon can do.
    Command {
        command: Command,
    },
    Log {
        message: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "name", rename_all = "kebab-case")]
pub enum Command {
    Profile {
        id: String,
    },
    Page {
        id: String,
    },
    /// Inside of a folder, only between the pages there.
    NextPage,
    PreviousPage,
    /// Out of a folder.
    ParentPage,
    /// In percent.
    Brightness {
        value: u8,
    },
    ChangeBrightness {
        by: i8,
    },
    /// The slideshow with this id on the open page. None: all of them.
    NextSlide {
        #[serde(default)]
        show: Option<String>,
    },
    PreviousSlide {
        #[serde(default)]
        show: Option<String>,
    },
    /// Counted from 0.
    Slide {
        #[serde(default)]
        show: Option<String>,
        index: u32,
    },
}

/// The provider sends its messages with its name, so the daemon knows where they come from.
pub type Outbox = Sender<(String, FromProvider)>;

/// `handle` must return at once. Slow work belongs on a thread of the provider.
pub trait Provider: Send {
    /// The part before the slash in `ActionInfo::id`.
    fn name(&self) -> &str;
    fn handle(&mut self, message: ToProvider);
    /// Stops threads and programs.
    fn stop(&mut self) {}
}
