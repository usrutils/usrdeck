// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A place, as it is in the settings: `52.52 13.41 Berlin, Germany`.

use usrdeck_core::action::Choice;
use usrdeck_core::sky::Half;

/// In hundredths of a degree, which is about a kilometer.
#[derive(Clone, PartialEq, Eq)]
pub struct Place {
    latitude: i32,
    longitude: i32,
    /// Empty when only the coordinates are known.
    name: String,
}

fn hundredths(degrees: f64, most: f64) -> Option<i32> {
    (degrees.abs() <= most).then(|| (degrees * 100.0).round() as i32)
}

fn degrees(hundredths: i32) -> String {
    format!("{:.2}", f64::from(hundredths) / 100.0)
}

/// On one line and not endless.
pub fn line(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ").chars().take(80).collect()
}

impl Place {
    pub fn new(latitude: f64, longitude: f64, name: &str) -> Option<Self> {
        Some(Self {
            latitude: hundredths(latitude, 90.0)?,
            longitude: hundredths(longitude, 180.0)?,
            name: line(name),
        })
    }

    pub fn read(setting: &str) -> Option<Self> {
        let mut parts = setting.trim().splitn(3, ' ');
        let mut number = || parts.next()?.parse().ok();
        let (latitude, longitude) = (number()?, number()?);
        Self::new(latitude, longitude, parts.next().unwrap_or_default())
    }

    /// What somebody typed: `52.52, 13.41`, `52.52 13.41` or `52,52 13,41`.
    pub fn typed(text: &str) -> Option<Self> {
        let parts: Vec<&str> = text.split_whitespace().collect();
        let (latitude, longitude) = match parts[..] {
            [one] => one.split_once(',')?,
            [one, two] => (one.trim_end_matches([',', ';']), two),
            _ => return None,
        };
        let number = |text: &str| text.replace(',', ".").parse().ok();
        Self::new(number(latitude)?, number(longitude)?, "")
    }

    /// What needs no search: coordinates, also with a name behind them as in the settings.
    pub fn entered(text: &str) -> Option<Self> {
        Self::typed(text).or_else(|| Self::read(text))
    }

    pub fn half(&self) -> Half {
        Half::of_latitude(f64::from(self.latitude) / 100.0)
    }

    /// For the list of answers.
    pub fn key(&self) -> String {
        format!("{} {}", degrees(self.latitude), degrees(self.longitude))
    }

    /// For the server.
    pub fn query(&self) -> String {
        format!(
            "latitude={}&longitude={}",
            degrees(self.latitude),
            degrees(self.longitude)
        )
    }

    pub fn setting(&self) -> String {
        format!("{} {}", self.key(), self.name).trim_end().into()
    }

    /// For people.
    pub fn name(&self) -> String {
        if self.name.is_empty() {
            return format!("{}, {}", degrees(self.latitude), degrees(self.longitude));
        }
        self.name.clone()
    }

    /// Without the country, for the deck.
    pub fn short(&self) -> String {
        let short = self.name.split(", ").next().unwrap_or_default();
        if short.is_empty() {
            self.name()
        } else {
            short.into()
        }
    }

    pub fn choice(&self) -> Choice {
        let rest = self.name.split_once(", ").map(|(_, rest)| rest.to_string());
        Choice {
            value: self.setting().into(),
            label: self.short(),
            note: rest.unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_rounded_and_come_back() {
        let place = Place::new(52.523_71, -13.408_88, "Berlin\n Mitte").unwrap();
        assert_eq!(place.setting(), "52.52 -13.41 Berlin Mitte");
        assert_eq!(place.query(), "latitude=52.52&longitude=-13.41");
        assert!(Place::read(&place.setting()) == Some(place));
        let nameless = Place::read("0 -0.001").unwrap();
        assert_eq!(nameless.key(), "0.00 0.00");
        assert_eq!(nameless.name(), "0.00, 0.00");
        assert_eq!(nameless.choice().label, "0.00, 0.00");
        let whole = Place::read("52.52 13.41 Berlin, Germany").unwrap();
        assert_eq!(whole.short(), "Berlin");
        assert_eq!(whole.choice().full_name(), "Berlin, Germany");
        for wrong in ["", "Berlin", "91 0", "0 181", "NaN 1", "1", "inf 2"] {
            assert!(Place::read(wrong).is_none(), "{wrong}");
        }
    }

    #[test]
    fn typed_coordinates() {
        for text in [
            "52.52,13.41",
            " 52.52, 13.41 ",
            "52,52 13,41",
            "52.5200 13.4100",
        ] {
            let place = Place::typed(text).map(|place| place.key());
            assert_eq!(place.as_deref(), Some("52.52 13.41"), "{text}");
        }
        for text in ["Paris, France", "New York", "12", "1 2 3", "99, 1"] {
            assert!(Place::typed(text).is_none(), "{text}");
        }
    }
}
