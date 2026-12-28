// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! When the deck announces the time, as TV stations do before the hour.

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

/// How many seconds before a mark and after it the time can show.
pub const SECONDS: RangeInclusive<u8> = 1..=60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TimeSignal {
    #[default]
    Off,
    Hour,
    HalfHour,
    Quarter,
}

impl TimeSignal {
    /// From one mark to the next. None: off.
    pub fn minutes(self) -> Option<u8> {
        match self {
            Self::Off => None,
            Self::Hour => Some(60),
            Self::HalfHour => Some(30),
            Self::Quarter => Some(15),
        }
    }
}

/// How a digit becomes the next one. The clock has the same.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DigitAnimation {
    None,
    #[default]
    Flip,
    RollUp,
    RollDown,
    Fade,
}
