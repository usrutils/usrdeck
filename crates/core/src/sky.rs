// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Snow and rain that fall over the pictures of a deck, and when it is winter.

use serde::{Deserialize, Serialize};

mod zones;

/// Closer to the equator than this, in degrees, there is no winter. The same as in
/// tools/make-zones.py.
const NEAR: f64 = 15.;

/// `Settings::snow`
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Snow {
    pub when: SnowWhen,
    pub amount: Amount,
    pub half: ChosenHalf,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SnowWhen {
    #[default]
    Off,
    InWinter,
    Always,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Amount {
    Little,
    #[default]
    Medium,
    Much,
}

/// Which half of the earth the user lives in, for the winter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChosenHalf {
    /// By the place in the Weather plugin, or else by the time zone of the system.
    #[default]
    Auto,
    North,
    South,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Half {
    North,
    South,
    /// Too near to the equator for a winter.
    Equator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Rain,
    Snow,
}

/// What falls at the place of the user, by the Weather plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Weather {
    pub kind: Kind,
    pub amount: Amount,
    /// Nobody knows it for longer than this. In seconds since 1970.
    pub until: i64,
}

/// To `Call::Winter`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Winter {
    /// None: the time zone says nothing about a place, such as UTC. There is no winter then.
    pub half: Option<Half>,
    pub from: HalfFrom,
    /// It is winter there now.
    pub is_winter: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HalfFrom {
    /// The user chose it.
    Chosen,
    /// The place in the Weather plugin.
    Weather,
    /// The time zone of the system.
    Zone,
}

impl Half {
    /// In degrees, below zero in the south.
    pub fn of_latitude(degrees: f64) -> Self {
        if degrees.abs() < NEAR {
            Self::Equator
        } else if degrees < 0. {
            Self::South
        } else {
            Self::North
        }
    }

    /// Of a name such as `Europe/Berlin`. None: it does not say where that is.
    pub fn of_zone(name: &str) -> Option<Self> {
        let is_in = |names: &[&str]| names.binary_search(&name).is_ok();
        if name.is_empty() || is_in(zones::NOWHERE) {
            None
        } else if is_in(zones::SOUTH) {
            Some(Self::South)
        } else if is_in(zones::EQUATOR) {
            Some(Self::Equator)
        } else {
            Some(Self::North)
        }
    }

    /// `month` counts from 1.
    pub fn is_winter(self, month: i8) -> bool {
        match self {
            Self::North => matches!(month, 12 | 1 | 2),
            Self::South => matches!(month, 6..=8),
            Self::Equator => false,
        }
    }
}

impl Winter {
    /// `weather` is from the place in the Weather plugin, and `zone` the name of the time zone.
    pub fn new(chosen: ChosenHalf, weather: Option<Half>, zone: Option<&str>, month: i8) -> Self {
        let (half, from) = match (chosen, weather) {
            (ChosenHalf::North, _) => (Some(Half::North), HalfFrom::Chosen),
            (ChosenHalf::South, _) => (Some(Half::South), HalfFrom::Chosen),
            (ChosenHalf::Auto, Some(half)) => (Some(half), HalfFrom::Weather),
            (ChosenHalf::Auto, None) => (zone.and_then(Half::of_zone), HalfFrom::Zone),
        };
        Self {
            half,
            from,
            is_winter: half.is_some_and(|half| half.is_winter(month)),
        }
    }
}

impl Snow {
    pub fn falls(&self, winter: &Winter) -> bool {
        match self.when {
            SnowWhen::Off => false,
            SnowWhen::InWinter => winter.is_winter,
            SnowWhen::Always => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn months(half: Half) -> Vec<i8> {
        (1..=12).filter(|month| half.is_winter(*month)).collect()
    }

    #[test]
    fn winter_is_at_the_turn_of_the_year_only_in_the_north() {
        assert_eq!(months(Half::North), [1, 2, 12]);
        assert_eq!(months(Half::South), [6, 7, 8]);
        assert!(months(Half::Equator).is_empty());
    }

    #[test]
    fn zones_say_which_half_it_is() {
        for names in [zones::SOUTH, zones::EQUATOR, zones::NOWHERE] {
            assert!(names.is_sorted() && !names.is_empty());
        }
        let half = Half::of_zone;
        assert_eq!(half("Europe/Berlin"), Some(Half::North));
        assert_eq!(half("America/New_York"), Some(Half::North));
        assert_eq!(half("Australia/Sydney"), Some(Half::South));
        // An old name of another one.
        assert_eq!(half("Australia/ACT"), Some(Half::South));
        assert_eq!(half("Pacific/Auckland"), Some(Half::South));
        assert_eq!(half("Asia/Singapore"), Some(Half::Equator));
        assert_eq!(half("Africa/Nairobi"), Some(Half::Equator));
        assert_eq!(
            (half("UTC"), half("Etc/GMT-10"), half("")),
            (None, None, None)
        );
    }

    #[test]
    fn the_choice_goes_before_the_place_and_that_before_the_zone() {
        let berlin = Some("Europe/Berlin");
        let winter = |chosen, weather, month| Winter::new(chosen, weather, berlin, month);
        let auto = winter(ChosenHalf::Auto, None, 1);
        assert_eq!((auto.half, auto.from), (Some(Half::North), HalfFrom::Zone));
        assert!(auto.is_winter);
        let there = winter(ChosenHalf::Auto, Some(Half::South), 1);
        assert_eq!((there.from, there.is_winter), (HalfFrom::Weather, false));
        assert!(winter(ChosenHalf::South, Some(Half::North), 7).is_winter);
        let equator = winter(ChosenHalf::Auto, Some(Half::Equator), 1);
        assert!(!equator.is_winter);
        assert_eq!(Winter::new(ChosenHalf::Auto, None, None, 1).half, None);
        let snow = |when| Snow {
            when,
            ..Snow::default()
        };
        assert!(!snow(SnowWhen::Off).falls(&auto));
        assert!(snow(SnowWhen::InWinter).falls(&auto));
        assert!(!snow(SnowWhen::InWinter).falls(&equator));
        assert!(snow(SnowWhen::Always).falls(&equator));
    }

    #[test]
    fn latitudes() {
        let half = Half::of_latitude;
        assert_eq!((half(52.5), half(-33.9)), (Half::North, Half::South));
        assert_eq!((half(1.3), half(-14.9)), (Half::Equator, Half::Equator));
    }
}
