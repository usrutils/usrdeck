// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The socket of the daemon: JSON, one message per line. The editor and `usrdeckctl` use it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::action::ActionInfo;
use crate::api::Api;
use crate::block::{BlockState, ConditionInfo};
use crate::catalog::{Browser, InstallFrom, Progress};
use crate::closed::Closed;
use crate::deck::{DeckSettings, DeckStatus};
use crate::effect::Effect;
use crate::grant::{CodeState, Permission, SubjectKind};
use crate::model::{DeckInfo, Profile};
use crate::notice::Notices;
use crate::provider::{Command, Line, Options};
use crate::routine::{Routine, RoutineState};
use crate::signal::{DigitAnimation, TimeSignal};
use crate::sky::{self, Snow};
use crate::standby::Standby;
use crate::units::Units;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    /// Comes back in the reply.
    pub id: u64,
    #[serde(flatten)]
    pub call: Call,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)] // Only a few exist at a time.
#[serde(tag = "call", content = "with", rename_all = "kebab-case")]
pub enum Call {
    Status,
    /// All decks that are plugged in, the first one first.
    Decks,
    /// From now on, all calls and events of this connection are about this deck. None: about the
    /// first one, as in the beginning. A connection that has subscribed gets its `Status` and
    /// pictures after the reply. While the deck is unplugged, the first one takes its place.
    UseDeck {
        #[serde(default)]
        deck: Option<String>,
    },
    /// Everything about the deck, for people who want to know.
    DeckDetails,
    /// The families of the fonts that are installed, sorted by name.
    Fonts,
    /// Reads the icon packs again after a change in their folder, and draws everything again.
    ReloadIcons,
    Profiles,
    Actions,
    /// What blocks can ask for, `Vec<ConditionInfo>`.
    Conditions,
    /// The blocks of the open page, `Vec<BlockState>`.
    Blocks,
    /// Shows this branch of a block on the open page, counted from 0, whatever its conditions
    /// say. One more than the last one is no branch. None: it follows its conditions again, as it
    /// does after the end of this connection.
    HoldBranch {
        block: String,
        #[serde(default)]
        branch: Option<u32>,
    },
    Plugins,
    /// Saves it, and draws again if it is open.
    SaveProfile(Profile),
    DeleteProfile {
        id: String,
    },
    Command(Command),
    /// Acts like a press on the deck. `usrdeckctl` and the simulated deck use it.
    Input(Input),
    /// Sends events on this connection from now on, first one `Picture` for each part.
    Subscribe,
    /// Opens the HTML settings page of an item.
    OpenSettingsPage {
        item: String,
    },
    ReloadPlugins,
    /// `Vec<Routine>`
    Routines,
    /// `Vec<RoutineState>`
    RoutineStates,
    /// What routines can listen to, `Vec<TopicInfo>`.
    Topics,
    /// Adds it, or replaces the one with this id. When both have a script, the code and what it
    /// wants stay as they are, because only `SaveCode` changes them. What the user allowed for the
    /// same code stays allowed.
    SaveRoutine(Routine),
    DeleteRoutine {
        id: String,
    },
    /// Runs it once, also when it is off. The reply comes at once, see `Event::Routine` for the
    /// end.
    RunRoutine {
        /// Its id or its name.
        routine: String,
    },
    StopRoutine {
        id: String,
    },
    /// All items with code of their own and all plugins that want something, `Vec<CodeState>`.
    Code,
    /// The user allowed this. Replaces what was allowed before. Fails when the code is not the one
    /// with this hash any more.
    Grant {
        kind: SubjectKind,
        subject: String,
        hash: String,
        /// Only what the code wants. It may be less, or nothing.
        permissions: Vec<Permission>,
    },
    Revoke {
        kind: SubjectKind,
        subject: String,
    },
    /// Changes the settings of an item with code, or the script of a routine, because the user typed
    /// it. `item` is the id of the one or the other. What the user allowed stays allowed, as far as
    /// the new code still wants it. New wishes wait for `Grant`. `data` stays as it is when it is
    /// not in the settings. The reply is the new `CodeState`.
    SaveCode {
        item: String,
        settings: Value,
    },
    /// Takes away a plugin that comes with usrdeck and its folder, until `AddPlugin`, or one in the
    /// format of Elgato for good. Items keep what they are, and show a placeholder.
    RemovePlugin {
        id: String,
    },
    /// Writes the folder again. One that somebody changed is kept with the ending `.old`.
    AddPlugin {
        id: String,
    },
    /// Whether the plugin browser is on, and its source. The reply is a `catalog::Browser`.
    Browser,
    SetBrowser {
        enabled: bool,
    },
    /// Another list of plugins, or None for the usual one. Only usrdeckctl offers this: the window
    /// has no field for it.
    SetPluginSource {
        #[serde(default)]
        address: Option<String>,
    },
    /// The list, a `catalog::Catalog`. This and the next four fail with `catalog::IS_OFF` while the
    /// browser is off. Only they make requests, and none of them happens without a user who wants
    /// it. A list that was loaded a short time ago is used again.
    PluginCatalog {
        #[serde(default)]
        refresh: bool,
    },
    /// The picture of an entry, as PNG in Base64.
    PluginPreview {
        id: String,
    },
    /// What was installed from a list, and whether there is something new, `Vec<catalog::Update>`.
    PluginUpdates {
        #[serde(default)]
        refresh: bool,
    },
    /// The first step of an installation: loads and checks everything, and installs nothing. The
    /// reply is a `catalog::Question` for the user. A file needs no browser. Meanwhile there are
    /// `Event::Installing`, also without `Subscribe`.
    PrepareInstall {
        from: InstallFrom,
    },
    /// The user said yes to this question. The reply is a `catalog::Installed`. The ticket works
    /// once, for the files of the question only, and on the same connection only.
    ConfirmInstall {
        ticket: String,
        /// The user has also confirmed what `Question::needs_trust` is about.
        #[serde(default)]
        trust: bool,
    },
    /// The user said no. None: ends what this connection prepares now.
    CancelInstall {
        #[serde(default)]
        ticket: Option<String>,
    },
    /// The user looks at the settings of these plugins or of their items, so they run and say how they are. It
    /// replaces the list from before, and the end of the connection empties it.
    LookAtPlugins {
        ids: Vec<String>,
    },
    /// Changes these settings of a plugin itself, see `PluginInfo::options`.
    SetPluginOptions {
        id: String,
        values: Map<String, Value>,
    },
    /// Presses one of the buttons in `PluginInfo::options`.
    PressPluginButton {
        id: String,
        button: String,
    },
    /// Plays the sound that the settings of an item name with `sound`, `sound_file` and
    /// `sound_volume`, for a few seconds at most. The reply comes when it is over, or says why it
    /// cannot be played. There is one at a time: the next call ends it, also one without a sound,
    /// and so does the end of the connection.
    TrySound {
        #[serde(default)]
        settings: Value,
    },
    /// Searches for the options of a `Choice` with `Search`. The reply is a `Found` and comes when
    /// the provider has an answer. It changes nothing.
    LookUp {
        /// Of an action or a condition, or the id of a plugin for its own settings.
        action: String,
        /// Of the field.
        key: String,
        /// Empty: what the provider suggests, and the names of the values in `known`.
        #[serde(default)]
        text: String,
        #[serde(default)]
        known: Vec<Value>,
    },
    /// All sounds of a plugin that offers a soundboard, as `soundboard::SoundInfo`. The reply comes
    /// when the plugin has answered.
    Sounds {
        /// The id of the plugin.
        board: String,
    },
    /// Announces the time now on all decks, to try it out, see `Settings::time_signal`. After a few
    /// seconds it changes to the next mark, or to the next hour when that is off.
    ShowTime,
    /// Shows for a few seconds what the deck shows while usrdeck is closed. A press, turn or touch
    /// ends it earlier.
    ShowClosed {
        /// None: as the settings say for this deck.
        #[serde(default)]
        closed: Option<Closed>,
    },
    /// Shows a notification on the decks to see how that looks, also when `Settings::notices` is
    /// off.
    ShowNotice,
    /// The names of the apps that sent a notification since the start, `Vec<String>`, and nothing
    /// else about them.
    NoticeApps,
    /// Lets this fall over all decks for a few seconds, to try it out, as much as in
    /// `Settings::snow`.
    ShowFall {
        kind: sky::Kind,
    },
    /// Which half of the earth `Settings::snow` goes by, and whether it is winter there. The reply
    /// is a `sky::Winter`.
    Winter,
    /// The settings of the daemon.
    Settings,
    /// Saves them and uses them at once.
    SaveSettings(Settings),
    /// Of one year. None: this year.
    Statistics {
        #[serde(default)]
        year: Option<i16>,
    },
    /// Deletes the statistics of all years.
    DeleteStatistics,
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "input", rename_all = "kebab-case")]
pub enum Input {
    KeyDown { key: u8 },
    KeyUp { key: u8 },
    DialTurn { dial: u8, steps: i32 },
    DialDown { dial: u8 },
    DialUp { dial: u8 },
    Tap { x: u32, y: u32, long: bool },
    Swipe { from: (u32, u32), to: (u32, u32) },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)] // Only a few exist at a time.
#[serde(untagged)]
pub enum Message {
    Reply { id: u64, result: Outcome },
    Event(Event),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    /// `Status`, `Vec<DeckStatus>`, `DeckDetails` or null when there is no deck, `Vec<String>`,
    /// `Vec<Profile>`, `Vec<ActionInfo>`, `Vec<PluginInfo>`, `Settings`, `Statistics` or null.
    Ok(Value),
    Error(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub version: String,
    /// None when no deck is connected.
    pub deck: Option<DeckInfo>,
    /// What pages are laid out for, also without a deck, see `layout`. None in older versions.
    #[serde(default)]
    pub layout: Option<DeckInfo>,
    /// Why a connected deck cannot be used, such as another program that has it.
    pub problem: Option<String>,
    pub profile: String,
    pub page: String,
    /// Also in standby the one for normal use.
    pub brightness: u8,
    /// Nobody has used the deck for a while, see `Settings::standby`. The profile and the page
    /// here are the ones that come back.
    #[serde(default)]
    pub standby: bool,
}

impl Status {
    /// The deck, or without one that can be used the one that is blocked or was used last. The id
    /// says nothing about whether it is there.
    pub fn layout(&self) -> Option<&DeckInfo> {
        self.deck.as_ref().or(self.layout.as_ref())
    }
}

/// What the daemon does for all profiles.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// An icon in the system tray.
    pub tray: bool,
    /// Counts how the deck is used. Turning it off keeps what was counted.
    pub statistics: bool,
    /// `#rrggbb`, for items without a `Look::accent`. None: the green of `core::draw`.
    pub accent: Option<String>,
    pub units: Units,
    /// The family of the font. None: the one that comes with usrdeck.
    pub font: Option<String>,
    /// The most pictures of a key or the strip in a second, one of `RATES`.
    pub pictures_per_second: u8,
    /// Only `slow_rate` pictures while the processor is busier than `busy_limit`.
    pub slow_when_busy: bool,
    /// In percent, from 20 to 100.
    pub busy_limit: u8,
    /// Like `pictures_per_second`, one of `SLOW_RATES`. More than there changes nothing.
    pub slow_rate: u8,
    /// Shows the time from shortly before each of these marks until shortly after it.
    pub time_signal: TimeSignal,
    pub time_signal_animation: DigitAnimation,
    /// Seconds from the start of the announcement to the mark, in `signal::SECONDS`.
    pub time_signal_before: u8,
    /// And from the mark until it leaves.
    pub time_signal_after: u8,
    /// What a pressed key shows, if its item has no `Look::effect`.
    pub key_effect: Effect,
    /// The same for dials, on the strip above them, and for a finger on the strip.
    pub dial_effect: Effect,
    /// `#rrggbb`. None: the accent color of the item.
    pub effect_color: Option<String>,
    /// Snow that falls over the pictures.
    pub snow: Snow,
    pub standby: Standby,
    /// What decks show while no program uses them.
    pub closed: Closed,
    /// Notifications of the computer.
    pub notices: Notices,
    /// By serial number, only of decks that have settings of their own.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub decks: BTreeMap<String, DeckSettings>,
}

/// What to offer for `Settings::pictures_per_second`.
pub const RATES: [u8; 5] = [10, 15, 20, 30, 60];
/// What to offer for `Settings::slow_rate`.
pub const SLOW_RATES: [u8; 5] = [2, 5, 10, 15, 20];

impl Default for Settings {
    fn default() -> Self {
        Self {
            tray: true,
            statistics: false,
            accent: None,
            units: Units::default(),
            font: None,
            pictures_per_second: 30,
            slow_when_busy: false,
            busy_limit: 80,
            slow_rate: 5,
            time_signal: TimeSignal::default(),
            time_signal_animation: DigitAnimation::default(),
            time_signal_before: 7,
            time_signal_after: 2,
            key_effect: Effect::default(),
            dial_effect: Effect::default(),
            effect_color: None,
            snow: Snow::default(),
            standby: Standby::default(),
            closed: Closed::default(),
            notices: Notices::default(),
            decks: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub kind: PluginKind,
    pub running: bool,
    pub problem: Option<String>,
    /// Only for `PluginKind::BuiltIn`: the user took it away.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removed: bool,
    /// Only for `PluginKind::BuiltIn`: somebody changed the files in its folder, so it is off.
    /// `AddPlugin` puts them back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub changed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Options>,
    /// What it asks for in its manifest. For a native plugin this is only a statement: it is a
    /// program of the user and can do everything without asking.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wants: Vec<Permission>,
    /// None: nobody allowed it yet, or its files changed since. The daemon fills it in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub granted: Option<Vec<Permission>>,
    /// Of all its files, see `grant::hash_files`. Empty: they could not be read.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hash: String,
    /// What it offers to others.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub apis: Vec<Api>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PluginKind {
    /// Comes with usrdeck, which knows it by the files in its folder and not by its name.
    BuiltIn,
    Native,
    Elgato,
    /// HTML, CSS and JavaScript.
    Web,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Part {
    Key(u8),
    Strip,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)] // Only a few exist at a time.
#[serde(tag = "event", content = "with", rename_all = "kebab-case")]
pub enum Event {
    Status(Status),
    /// A deck was plugged in or unplugged, or shows another page. Also comes after `Subscribe`.
    Decks(Vec<DeckStatus>),
    /// A profile was saved, also by an action or another program.
    Profile(Profile),
    ProfileDeleted {
        id: String,
    },
    Actions(Vec<ActionInfo>),
    Conditions(Vec<ConditionInfo>),
    /// A block of the open page shows another branch, or a test changed. Also comes for each of
    /// them after `Subscribe` and `UseDeck`.
    Block(BlockState),
    /// The code of an item or what is allowed changed. The same list as `Call::Code` gives.
    Code(Vec<CodeState>),
    Console(Line),
    /// Somebody changed the routines. Always all of them.
    Routines(Vec<Routine>),
    /// A routine began or ended, or something about it changed.
    Routine(RoutineState),
    /// A plugin came or went, or its options changed.
    Plugins(Vec<PluginInfo>),
    /// Somebody turned the plugin browser on or off, or chose another list.
    Browser(Browser),
    /// See `Call::PrepareInstall`.
    Installing(Progress),
    /// What the deck shows, as PNG in Base64.
    Picture {
        part: Part,
        png: String,
    },
    Input(Input),
    /// Somebody changed the settings of the daemon.
    Settings(Settings),
    /// A slideshow of the open page changed. Also comes for each of them after `Subscribe`.
    Slide {
        show: String,
        /// Counted from 0.
        index: u32,
    },
    /// The item whose panel covers the touch strip, see `FromProvider::Panel`. None: there is
    /// none any more. Also comes after `Subscribe` and `UseDeck`.
    Panel {
        item: Option<String>,
    },
    Failed {
        item: String,
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_settings_get_the_new_defaults() {
        let settings: Settings = serde_json::from_str(r#"{"tray":false}"#).unwrap();
        let expected = Settings {
            tray: false,
            ..Settings::default()
        };
        assert_eq!(settings, expected);
        assert!(RATES.contains(&settings.pictures_per_second));
    }

    #[test]
    fn requests_are_easy_to_write_by_hand() {
        let text = r#"{"id":1,"call":"command","with":{"name":"next-page"}}"#;
        let request: Request = serde_json::from_str(text).unwrap();
        assert_eq!(request.call, Call::Command(Command::NextPage));
        let text = r#"{"id":2,"call":"status"}"#;
        let request: Request = serde_json::from_str(text).unwrap();
        assert_eq!(request.call, Call::Status);
    }

    #[test]
    fn profiles_with_keys_get_through() {
        let text = r#"{"format":1,"id":"a","name":"A","pages":[{"id":"p","name":"P",
            "keys":{"7":{"id":"k","action":"builtin/clock"}},
            "dials":{"2":{"id":"d","action":"builtin/clock"}}}]}"#;
        let profile: Profile = serde_json::from_str(text).unwrap();
        assert!(profile.pages[0].keys.contains_key(&7));
        let request = Request {
            id: 1,
            call: Call::SaveProfile(profile.clone()),
        };
        let text = serde_json::to_string(&request).unwrap();
        assert_eq!(serde_json::from_str::<Request>(&text).unwrap(), request);
        let message = Message::Event(Event::Profile(profile));
        let text = serde_json::to_string(&message).unwrap();
        assert_eq!(serde_json::from_str::<Message>(&text).unwrap(), message);
    }

    #[test]
    fn replies_and_events_are_told_apart() {
        let messages = [
            Message::Reply {
                id: 3,
                result: Outcome::Ok(Value::Null),
            },
            Message::Reply {
                id: 4,
                result: Outcome::Error("no such page".into()),
            },
            Message::Event(Event::Picture {
                part: Part::Key(2),
                png: "AA==".into(),
            }),
            Message::Event(Event::Input(Input::DialTurn { dial: 1, steps: -2 })),
        ];
        for message in messages {
            let text = serde_json::to_string(&message).unwrap();
            assert_eq!(
                serde_json::from_str::<Message>(&text).unwrap(),
                message,
                "{text}"
            );
        }
    }
}
