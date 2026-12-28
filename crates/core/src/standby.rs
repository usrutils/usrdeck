// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What a deck does while nobody uses it.

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::model::{DeckInfo, FORMAT, Item, Look, Page, Profile, Widget};

/// What to offer for `Standby::minutes`. Every number up to `LONGEST` works.
pub const MINUTES: [u16; 7] = [1, 2, 5, 10, 15, 30, 60];
/// For `Standby::minutes`: it does not start by itself, only when somebody wants it.
pub const NEVER: u16 = 0;
/// A day.
pub const LONGEST: u16 = 24 * 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StandbyShows {
    /// The time, large and dim.
    #[default]
    Clock,
    Black,
    /// `Standby::profile`. Without one it is the clock.
    Profile,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Standby {
    pub on: bool,
    /// Without use, from 1 to `LONGEST`, or `NEVER`.
    pub minutes: u16,
    pub shows: StandbyShows,
    /// The id of a profile.
    pub profile: Option<String>,
    /// In percent. A deck that is darker stays as it is.
    pub brightness: u8,
    /// Items of `profile` can be used, and only a touch on an empty place wakes the deck.
    pub items_work: bool,
}

impl Default for Standby {
    fn default() -> Self {
        Self {
            on: false,
            minutes: 10,
            shows: StandbyShows::default(),
            profile: None,
            brightness: 15,
            items_work: false,
        }
    }
}

/// A profile for standby that somebody can start with: one clock.
pub fn clock_profile(id: String, item: String, page: String, deck: &DeckInfo) -> Profile {
    let clock = Item {
        id: item,
        action: "builtin/clock".into(),
        settings: json!({"color": "#9a9a9a"}),
        look: Look::default(),
        extras: Vec::new(),
        menu: None,
        links: Vec::new(),
        size: crate::span::KeySize::default(),
    };
    let mut page = Page {
        id: page,
        name: "Clock".into(),
        ..Page::default()
    };
    if let Some((width, _)) = deck.strip {
        page.strip.push(Widget {
            x: 0,
            width,
            dials: Vec::new(),
            item: clock,
        });
    } else {
        page.keys.insert(middle(deck), clock);
    }
    Profile {
        format: FORMAT,
        id,
        name: "Standby".into(),
        pages: vec![page],
        pinned: Page::default(),
        soundboards: Vec::new(),
    }
}

/// The key in the middle, without the touch keys.
fn middle(deck: &DeckInfo) -> u8 {
    let row = deck.rows.saturating_sub(1) / 2;
    row * deck.columns + deck.columns.saturating_sub(1) / 2
}
