// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Soundboards of plugins. A plugin that has one offers the functions in `APIS`, and tells with
//! the events in `EVENTS` what happens.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::api::Api;
use crate::model::{Page, Profile};

/// The provider with the actions for soundboards.
pub const PROVIDER: &str = "soundboard";

/// Names and notes.
pub const APIS: [(&str, &str); 6] = [
    ("sounds", "All sounds of the soundboard"),
    ("play_sound", "Plays the sound with this id"),
    ("release_sound", "The key of this sound was let go"),
    ("stop_sound", "Stops the sound with this id"),
    ("stop_sounds", "Stops all sounds"),
    (
        "sound_volume",
        "The volume of the soundboard, or changes it",
    ),
];

/// There are other sounds, or one has another name.
pub const CHANGED: &str = "sounds_changed";
/// A sound started, goes on or ended. With a `SoundState`.
pub const STATE: &str = "sound_state";

/// A plugin that offers a soundboard.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Board {
    /// Of the plugin.
    pub id: String,
    pub name: String,
}

/// The answer to `sounds` is a list of these.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SoundInfo {
    /// Stays the same after a restart.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub group: String,
    /// `pack:name`, a path or a `data:` address.
    #[serde(default)]
    pub picture: Option<String>,
    #[serde(default)]
    pub seconds: Option<f64>,
    /// It can be played now.
    #[serde(default = "yes")]
    pub is_ready: bool,
    #[serde(default)]
    pub is_playing: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SoundState {
    pub id: String,
    pub is_playing: bool,
    /// How much of it is over, from 0 to 1.
    #[serde(default)]
    pub part: Option<f32>,
}

fn yes() -> bool {
    true
}

/// Whether a plugin with these functions has a soundboard.
pub fn is_offered(apis: &[Api]) -> bool {
    let has = |name: &str| apis.iter().any(|api| api.name == name);
    APIS.iter().all(|(name, _)| has(name))
}

/// A soundboard that somebody made with files or with the sounds of a plugin. The profile
/// remembers it, so its look and its pages can be changed together later.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Made {
    pub id: String,
    pub name: String,
    pub options: Options,
    /// The ids of its pages, in their order. Empty: it has only keys on a page of somebody else.
    pub pages: Vec<MadePage>,
    pub sounds: Vec<Placed>,
    pub controls: Vec<Control>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MadePage {
    pub id: String,
    /// See `Options::pages_by_group`.
    pub group: String,
}

/// A sound and the item that plays it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Placed {
    pub item: String,
    #[serde(flatten)]
    pub sound: Sound,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sound {
    /// The plugin with the sound. Empty: a file.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub board: String,
    /// A path, or the id that the plugin has given it.
    pub source: String,
    /// For people. It can be changed before the soundboard is made.
    pub name: String,
    /// The title that the file itself has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// The folder inside of the one that was added, or the group in the plugin.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub group: String,
    /// A cover, as for `Look::icon`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// When the file was changed, in seconds since 1970.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    /// How much louder it has to be to sound like the others, in dB.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boost: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub order: Order,
    /// Each folder starts a page of its own.
    pub pages_by_group: bool,
    /// The keys for sounds, in the order in which they are filled. Empty: all of the deck.
    pub keys: Vec<u8>,
    pub names: Names,
    /// Behind the icon and the name.
    pub colors: Colors,
    /// Of all sounds without a cover.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub covers: bool,
    pub hide_title: bool,
    /// All get about the same loudness, see `Sound::boost`.
    pub evens_out: bool,
    /// For `soundboard/play`, such as `press` and `volume`.
    pub settings: serde_json::Map<String, serde_json::Value>,
    /// None: the pages have only sounds.
    pub paging: Option<Paging>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            order: Order::Name,
            pages_by_group: false,
            keys: Vec::new(),
            names: Names::File,
            colors: Colors::None,
            icon: None,
            covers: true,
            hide_title: false,
            evens_out: false,
            settings: serde_json::Map::new(),
            paging: Some(Paging::default()),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Order {
    /// As they were added.
    Added,
    #[default]
    Name,
    Folder,
    /// The newest first.
    Date,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Names {
    #[default]
    File,
    /// The title in the file, if it has one.
    Tags,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Colors {
    #[default]
    None,
    /// `#rrggbb`
    One(String),
    ByGroup,
}

/// Where the controls are on every page. A control without a place is left out.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Paging {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<u8>,
    /// A key that only shows which page this is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<u8>,
    /// Leaves the folder. Only for a soundboard in one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub back: Option<u8>,
    /// Stops all sounds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop: Option<u8>,
    /// A dial that turns the pages. Over it, the strip shows which one this is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dial: Option<u8>,
    /// The first page comes after the last one.
    pub wraps: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    #[default]
    Previous,
    Next,
    Number,
    Back,
    Stop,
    Dial,
    /// The key that opens the folder with the soundboard.
    Open,
}

/// A key or a widget that the soundboard has besides its sounds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Control {
    pub page: String,
    pub role: Role,
    pub item: String,
}

impl Profile {
    /// For `follow_ids`: the ids of the pages and of the items on them, in a fixed order.
    pub fn ids(&self) -> Vec<String> {
        let pages = self.pages.iter().map(|page| &page.id);
        let items = self.all_pages().flat_map(Page::items).map(|item| &item.id);
        pages.chain(items).cloned().collect()
    }

    /// Pages or items have got new ids, as in a copy of the profile. The soundboards need to know
    /// them.
    pub fn follow_ids(&mut self, before: &[String]) {
        if self.soundboards.is_empty() {
            return;
        }
        let new: HashMap<&String, String> = before.iter().zip(self.ids()).collect();
        for made in &mut self.soundboards {
            let pages = made.pages.iter_mut().map(|page| &mut page.id);
            let sounds = made.sounds.iter_mut().map(|sound| &mut sound.item);
            let controls = made.controls.iter_mut();
            let controls = controls.flat_map(|it| [&mut it.page, &mut it.item]);
            for id in pages.chain(sounds).chain(controls) {
                if let Some(new) = new.get(id) {
                    id.clone_from(new);
                }
            }
        }
    }
}
