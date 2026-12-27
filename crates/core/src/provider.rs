// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! How actions and the daemon talk. Built-in actions, native plugins and Elgato plugins all use
//! these messages. Native plugins get them as JSON, one per line, on their standard input.

use std::sync::mpsc::Sender;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::action::{ActionInfo, Field, Place};
use crate::api::Topic;
use crate::draw::Drawing;
use crate::grant::Permission;
use crate::ipc::Outcome;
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
    /// What is set in `FromProvider::Options`. Comes before the first `Show`, then without checks
    /// and also when it is empty, after `FromProvider::Options` and after a change.
    Options {
        values: Map<String, Value>,
    },
    /// The user pressed this button of `FromProvider::Options`.
    Button {
        id: String,
    },
    /// From an HTML settings page.
    Page {
        item: String,
        message: Value,
    },
    /// Which units to use, never `system`. Comes before the first `Show` and after a change.
    Units(Units),
    /// What the user allowed for the code with this hash. Comes before each `Show` of an item with
    /// code, and for a plugin (no item) that wants something. With another hash than before, the
    /// page has to be loaded anew.
    Granted {
        item: Option<String>,
        hash: String,
        permissions: Vec<Permission>,
    },
    /// To `FromProvider::Call`.
    Reply {
        id: u64,
        item: Option<String>,
        result: Outcome,
    },
    /// Something that a page or the plugin has subscribed to.
    Event {
        item: Option<String>,
        topic: Topic,
        event: Value,
    },
    /// Somebody uses what this plugin offers. It answers with `FromProvider::Answer`.
    Ask {
        id: u64,
        /// The id of the item or plugin that asks. The daemon fills it in.
        from: String,
        /// For people.
        from_name: String,
        name: String,
        #[serde(default)]
        with: Value,
    },
    /// Whether somebody has subscribed to what this plugin tells with `FromProvider::Emit`. It is
    /// off at the start. Only plugins that come with usrdeck get it.
    Listened {
        is_on: bool,
    },
}

/// From a provider.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum FromProvider {
    /// Replaces the list from before.
    Actions {
        actions: Vec<ActionInfo>,
    },
    /// What the plugin itself has to set, not one of its items. Replaces the one from before.
    /// Only plugins that come with usrdeck can have it.
    Options(Options),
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
    /// An `api::Call`, answered by `ToProvider::Reply` with the same id and item. The ids of one
    /// item, or of the plugin itself, must be different while they wait.
    Call {
        id: u64,
        /// The item whose page asks. None: the plugin itself.
        #[serde(default)]
        item: Option<String>,
        call: Value,
    },
    /// To `ToProvider::Ask`.
    Answer {
        id: u64,
        result: Outcome,
    },
    /// For those who subscribed to this plugin.
    Emit {
        name: String,
        #[serde(default)]
        with: Value,
    },
    /// What a page wrote to its console, for people who write one.
    Console(Line),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub item: String,
    pub level: Level,
    pub text: String,
    /// Where in the code, counted from 1.
    #[serde(default)]
    pub line: Option<u32>,
    #[serde(default)]
    pub column: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Level {
    Log,
    Warning,
    Error,
}

/// Settings and buttons of a plugin itself, such as signing in.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// For people, such as "Connected".
    pub status: String,
    pub fields: Vec<Field>,
    pub buttons: Vec<Button>,
    /// By the keys of the fields. The daemon keeps them and fills them in. They are not secret:
    /// every program on the socket can read them.
    pub values: Map<String, Value>,
    /// What the user has to know before removing the plugin. Empty: nothing special.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub warning: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Button {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub note: String,
    /// It can be pressed now.
    #[serde(default = "yes")]
    pub is_on: bool,
}

fn yes() -> bool {
    true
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
