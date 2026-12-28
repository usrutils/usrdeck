// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! How actions and the daemon talk. Built-in actions, native plugins and Elgato plugins all use
//! these messages. Native plugins get them as JSON, one per line, on their standard input.

use std::sync::mpsc::Sender;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::action::{ActionInfo, Field, Found, Place};
use crate::api::Topic;
use crate::block::ConditionInfo;
use crate::draw::Drawing;
use crate::grant::Permission;
use crate::ipc::Outcome;
use crate::model::Look;
use crate::sky;
use crate::soundboard::Board;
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
    /// The second press of the key or the dial, or the second tap, came right after the first one.
    /// Neither of them comes on its own, and neither does a release. Only for actions with
    /// `ActionInfo::presses_twice`.
    PressedTwice {
        item: String,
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
    /// About the panel of the item, see `FromProvider::Panel`.
    Panel {
        item: String,
        #[serde(flatten)]
        event: PanelEvent,
    },
    /// Somebody touched the deck, or it was long enough. It is meant for all that calls for
    /// somebody, so a sound should end too. That touch goes to nobody. After
    /// `FromProvider::Flash` with `is_on: false` this does not come.
    FlashEnded {
        item: String,
    },
    /// Comes once after `Hide`, or later, when the item does not come back with its page.
    Away {
        item: String,
        /// It is in no profile any more. False: another profile is open on its deck.
        is_deleted: bool,
    },
    /// What is set in `FromProvider::Options`. Comes before the first `Show`, then without checks
    /// and also when it is empty, after `FromProvider::Options` and after a change.
    Options {
        values: Map<String, Value>,
    },
    /// Whether a deck is connected and not in standby. Only for plugins that come with usrdeck, so
    /// that they do nothing for a deck that nobody sees. Until it comes: no.
    Awake {
        is_on: bool,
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
    /// All plugins that offer a soundboard now, see `soundboard`. Only for the provider
    /// `soundboard`.
    Soundboards {
        boards: Vec<Board>,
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
    /// Say with `FromProvider::State` whether this is so, now and after each change, until
    /// `Unwatch`. Nobody waits for it on a page that is not open. For code, `Granted` comes
    /// before it, with the same id as `item`.
    Watch {
        /// Of the test in a profile. Several tests that are the same are watched once.
        id: String,
        /// `ConditionInfo::id`
        condition: String,
        settings: Value,
    },
    Unwatch {
        id: String,
    },
    /// Runs the script of a routine once and answers with `FromProvider::Ended`. `Granted` comes
    /// before it, with the same id as `item`. There is one run of each routine at a time.
    Run {
        /// `Routine::id`
        id: String,
        /// Another number for each run.
        run: u64,
        /// The same as `Does::settings`.
        settings: Value,
        /// Why it runs: `when` and `trigger`, both null by hand, `deck` and `data`.
        event: Value,
    },
    /// Ends the run. `Ended` comes for it as well.
    StopRun {
        id: String,
        run: u64,
    },
    /// Whether somebody has subscribed to what this plugin tells with `FromProvider::Emit`. It is
    /// off at the start. Only plugins that come with usrdeck get it.
    Listened {
        is_on: bool,
    },
    /// Somebody types into a `Choice` with `Search`. It answers with `FromProvider::Found`, in
    /// seconds at most. The item does not have to be on the deck.
    LookUp {
        id: u64,
        /// Of an action or a condition, or the id of the plugin for its own settings.
        action: String,
        /// Of the field.
        key: String,
        /// Empty: nobody has typed yet, so it can suggest something.
        text: String,
        /// Values that are in use. With an empty text, the answer has their names.
        #[serde(default)]
        known: Vec<Value>,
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
    /// What blocks can ask for. Replaces the list from before.
    Conditions {
        conditions: Vec<ConditionInfo>,
    },
    /// To `ToProvider::Watch`.
    State {
        id: String,
        /// None: it cannot be known now.
        value: Option<bool>,
        /// Why it cannot be known, or what more there is to say. For people.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    /// To `ToProvider::Run`, exactly once, also when the script crashed or was stopped.
    Ended {
        id: String,
        run: u64,
        /// Why it failed. For people.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// What the plugin itself has to set, not one of its items. Replaces the one from before.
    /// Only plugins that come with usrdeck can have it.
    Options(Options),
    /// What the Weather plugin knows for the snow and rain over the deck. Replaces the one from
    /// before. Only for plugins that come with usrdeck.
    Sky {
        /// Of the place that the user chose. Nothing more of it leaves the plugin.
        #[serde(default)]
        half: Option<sky::Half>,
        /// None: nothing falls, or the user does not want it on the deck.
        #[serde(default)]
        weather: Option<sky::Weather>,
    },
    /// It must go on running while nothing of it is shown, because its end would change something
    /// for the user. Only for plugins that come with usrdeck.
    Busy {
        is_on: bool,
    },
    /// The plugin host has news about this plugin for the list. No program can send it.
    #[serde(skip)]
    Listed,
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
    /// A large control over the whole touch strip, for as long as the item needs it. The item
    /// itself stays as it is.
    Panel {
        item: String,
        #[serde(flatten)]
        change: PanelChange,
    },
    /// The whole deck pulses in a color, also when the item is hidden, as long as it is in the
    /// open profile. A touch ends it, and it ends by itself after a minute. How fast it pulses is
    /// not for a provider to choose. A plugin needs `Permission::Deck`.
    Flash {
        item: String,
        is_on: bool,
        /// `#rrggbb`. None: red.
        #[serde(default)]
        color: Option<String>,
    },
    /// Ends the standby of the deck, and keeps it from starting for this time, for example while an
    /// alarm rings. 0: it may start again after its usual time. Only for items in the open
    /// profile. A plugin needs `Permission::Deck`.
    Wake {
        item: String,
        seconds: u32,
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
    /// To `ToProvider::LookUp`.
    Found {
        id: u64,
        #[serde(flatten)]
        found: Found,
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "kebab-case")]
pub enum PanelChange {
    /// Only in answer to a press or a tap of the item: while it is held and shortly after. The
    /// answer is `PanelEvent::Opened` or `PanelEvent::Refused`.
    Open,
    /// The same for a panel that only shows something. Dials and keys go on to their items. It
    /// stays until the item closes it or somebody touches the strip, and nobody gets that touch.
    View,
    /// The panel appears with the first one, and goes away when that takes too long.
    Draw {
        drawing: Drawing,
    },
    /// Borrows the keys: those in the list show their drawing, and all others are black. It
    /// replaces the list from before. None gives them back. Closing does that too.
    Keys {
        #[serde(default)]
        keys: Option<Vec<PanelKey>>,
    },
    Close,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PanelKey {
    /// From the top left, counted from 0.
    pub key: u8,
    pub drawing: Drawing,
}

/// While a panel is open, it gets all touches and all dials. Keys go to their items as always, unless it
/// borrows them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "kebab-case")]
pub enum PanelEvent {
    Opened {
        width: u32,
        height: u32,
        /// How many dials the deck has.
        dials: u8,
        /// For `PanelChange::Keys`.
        columns: u8,
        rows: u8,
        key_size: u32,
    },
    /// There is no touch strip, or nobody has pressed the item.
    Refused {
        /// For people.
        message: String,
    },
    Tap {
        x: u32,
        y: u32,
        long: bool,
    },
    /// Comes when the finger goes up. There is nothing before that.
    Swipe {
        from: (u32, u32),
        to: (u32, u32),
    },
    /// Clockwise is positive.
    Turn {
        dial: u8,
        steps: i32,
        pressed: bool,
    },
    Press {
        dial: u8,
    },
    /// Only for keys that are borrowed. It counts from 0.
    KeyDown {
        key: u8,
    },
    /// Does not come when the keys went back before.
    KeyUp {
        key: u8,
    },
    /// Once for each `Opened`, whoever closed it. After `ToProvider::Hide` it is closed too, and
    /// this does not come.
    Closed,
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
    /// Starts or ends the standby at once, also when the settings have it off.
    Standby {
        is_on: bool,
    },
    /// Runs this routine once, also when it is off.
    Routine {
        /// `Routine::id`
        id: String,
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn messages_about_panels_as_json() {
        let swipe = ToProvider::Panel {
            item: "a".into(),
            event: PanelEvent::Swipe {
                from: (1, 2),
                to: (3, 4),
            },
        };
        let text =
            json!({"type": "panel", "item": "a", "event": "swipe", "from": [1, 2], "to": [3, 4]});
        assert_eq!(serde_json::to_value(&swipe).unwrap(), text);
        assert_eq!(serde_json::from_value::<ToProvider>(text).unwrap(), swipe);

        let draw = json!({"type": "panel", "item": "a", "change": "draw",
            "drawing": {"background": "red", "shapes": []}});
        let FromProvider::Panel {
            change: PanelChange::Draw { drawing },
            ..
        } = serde_json::from_value(draw).unwrap()
        else {
            panic!("not a drawing");
        };
        assert_eq!(drawing.background.as_deref(), Some("red"));
        let open = json!({"type": "panel", "item": "a", "change": "open"});
        let open: FromProvider = serde_json::from_value(open).unwrap();
        assert!(matches!(
            open,
            FromProvider::Panel {
                change: PanelChange::Open,
                ..
            }
        ));
    }
}
