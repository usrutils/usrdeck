// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Statistics about the use of the deck. They stay on this computer, and only count: which key,
//! dial or part of the strip, and which action. Titles and settings are not in here.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::model::by_number;

/// The format of the files. Goes up when old files need a conversion.
pub const FORMAT: u32 = 1;

/// Taps are counted in this many columns of the same width over the whole strip.
pub const STRIP_COLUMNS: u8 = 32;

/// The answer to `Call::Statistics`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Statistics {
    /// Whether the daemon counts now.
    pub is_on: bool,
    /// All years with something in them, the oldest first.
    pub years: Vec<i16>,
    /// The year that was asked for. It is empty when there is nothing from that year.
    pub year: Year,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Year {
    pub format: u32,
    pub year: i16,
    /// The deck that was used last, for drawing a heatmap.
    pub deck: Option<Shape>,
    /// By date, such as `03-31`.
    pub days: BTreeMap<String, Day>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shape {
    pub name: String,
    pub columns: u8,
    pub rows: u8,
    pub dials: u8,
    pub has_strip: bool,
}

/// What happened on one day. Fields without anything are left out of the file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Day {
    /// Seconds that a deck was connected, without the time the computer slept.
    #[serde(skip_serializing_if = "is_zero")]
    pub on: u64,
    /// Presses of each key, counted from 0.
    #[serde(
        deserialize_with = "by_number",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub keys: BTreeMap<u8, u64>,
    #[serde(
        deserialize_with = "by_number",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub dials: BTreeMap<u8, Dial>,
    /// Taps in each of the `STRIP_COLUMNS`, short and long.
    #[serde(
        deserialize_with = "by_number",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub taps: BTreeMap<u8, u64>,
    #[serde(skip_serializing_if = "is_zero")]
    pub swipes: u64,
    /// How often each action was used, by `Item::action`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub actions: BTreeMap<String, u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dial {
    /// Turning without a break of a second counts as one.
    pub turns: u64,
    /// In both directions together.
    pub steps: u64,
    pub presses: u64,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(number: &u64) -> bool {
    *number == 0
}

impl Day {
    pub fn add(&mut self, other: &Self) {
        fn sum<K: Ord + Clone>(all: &mut BTreeMap<K, u64>, more: &BTreeMap<K, u64>) {
            for (key, count) in more {
                *all.entry(key.clone()).or_default() += count;
            }
        }
        self.on += other.on;
        self.swipes += other.swipes;
        sum(&mut self.keys, &other.keys);
        sum(&mut self.taps, &other.taps);
        sum(&mut self.actions, &other.actions);
        for (dial, more) in &other.dials {
            let all = self.dials.entry(*dial).or_default();
            all.turns += more.turns;
            all.steps += more.steps;
            all.presses += more.presses;
        }
    }

    /// Of all dials together.
    pub fn steps(&self) -> u64 {
        self.dials.values().map(|dial| dial.steps).sum()
    }

    pub fn key_presses(&self) -> u64 {
        self.keys.values().sum()
    }

    pub fn all_taps(&self) -> u64 {
        self.taps.values().sum()
    }
}

impl Year {
    /// All days together.
    pub fn total(&self) -> Day {
        let mut total = Day::default();
        for day in self.days.values() {
            total.add(day);
        }
        total
    }
}
