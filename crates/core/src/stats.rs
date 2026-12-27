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

/// Clicks of a dial of the Stream Deck + in one turn. Elgato does not publish it. Users counted 30:
/// <https://community.flexradio.com/discussion/comment/20601604>
pub const STEPS_PER_TURN: u32 = 30;

/// Width of such a dial in millimeters. This is a guess: Elgato does not publish it either, and
/// replacements of 20.43 mm are called a bit larger than the original:
/// <https://www.printables.com/model/887939-stream-deck-plus-knob-2043mm>
pub const DIAL_MM: f64 = 19.;

const MILE: f64 = 1609.344;

/// How far the edge of a dial moved, in meters. An estimate, see the constants.
pub fn meters(steps: u64) -> f64 {
    steps as f64 / f64::from(STEPS_PER_TURN) * DIAL_MM * std::f64::consts::PI / 1000.
}

pub fn miles(meters: f64) -> f64 {
    meters / MILE
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_is_about_six_centimeters() {
        assert!((meters(30) - 0.0597).abs() < 0.0001);
        assert!((miles(1609.344) - 1.).abs() < 1e-9);
    }

    #[test]
    fn days_add_up() {
        let day = Day {
            keys: [(0, 2), (7, 1)].into(),
            dials: [(
                1,
                Dial {
                    turns: 1,
                    steps: 30,
                    presses: 2,
                },
            )]
            .into(),
            taps: [(31, 4)].into(),
            ..Day::default()
        };
        let year = Year {
            days: [("01-01".into(), day.clone()), ("12-31".into(), day)].into(),
            ..Year::default()
        };
        let text = serde_json::to_string(&year).unwrap();
        assert!(!text.contains("swipes"), "{text}");
        let year: Year = serde_json::from_str(&text).unwrap();
        let total = year.total();
        assert_eq!((total.key_presses(), total.steps()), (6, 60));
        assert_eq!((total.all_taps(), total.keys[&0]), (8, 4));
    }
}
