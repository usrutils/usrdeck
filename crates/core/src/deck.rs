// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Several decks at once, and what is known about each of them.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::closed::Closed;
use crate::model::DeckInfo;
use crate::standby::Standby;

/// A deck in the list of `Call::Decks`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeckStatus {
    pub deck: DeckInfo,
    /// Why it cannot be used, such as another program that has it. It has no page then.
    #[serde(default)]
    pub problem: Option<String>,
    /// The calls and events of this connection are about this one.
    #[serde(default)]
    pub is_chosen: bool,
    #[serde(default)]
    pub profile: String,
    #[serde(default)]
    pub page: String,
}

/// Settings of one deck.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeckSettings {
    /// The family of the font. None: the one for all decks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    /// All of it takes the place of `Settings::standby`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub standby: Option<Standby>,
    /// All of it takes the place of `Settings::closed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closed: Option<Closed>,
}

/// Everything that usrdeck knows about a deck. The serial number and the paths are for the user
/// and must not go into crash reports.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeckDetails {
    pub deck: DeckInfo,
    #[serde(flatten)]
    pub facts: Facts,
    pub traffic: Traffic,
    /// The most pictures of a part in a second that the deck gets now.
    pub limit: u8,
    /// `limit` is low because the computer is busy.
    pub is_slowed: bool,
    /// How busy the processor is, in percent. Only while somebody wants fewer pictures then.
    pub processor: Option<u8>,
}

/// What does not change while the deck is connected.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Facts {
    pub firmware: Option<String>,
    /// None for a simulated deck.
    pub usb: Option<Usb>,
    pub key_format: Option<PictureFormat>,
    pub strip_format: Option<PictureFormat>,
    /// Seconds since 1970.
    pub connected: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Usb {
    pub vendor: u16,
    pub product: u16,
    /// As the deck calls itself.
    pub manufacturer: String,
    pub name: String,
    /// The version of the device in the USB descriptor, such as `2.00`.
    pub release: String,
    /// Where it is plugged in, such as `3-2.1`: bus 3, port 2 and port 1 of a hub.
    pub port: Option<String>,
    /// In Mbit/s.
    pub speed: Option<u32>,
    /// Such as `/dev/hidraw3`.
    pub device: String,
    pub interface: i32,
    pub usage_page: u16,
    pub usage: u16,
}

/// How a picture is sent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PictureFormat {
    /// `JPEG` or `BMP`.
    pub kind: String,
    /// As people see it, before turning.
    pub width: u32,
    pub height: u32,
    /// Clockwise in degrees.
    pub turned: u16,
    /// From left to right, after turning.
    pub mirrored: bool,
}

impl fmt::Display for PictureFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}, {} x {}", self.kind, self.width, self.height)?;
        if self.turned > 0 {
            write!(f, ", turned by {}°", self.turned)?;
        }
        if self.mirrored {
            write!(f, ", mirrored")?;
        }
        Ok(())
    }
}

/// What went to the deck since it was connected.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Traffic {
    /// Keys and parts of the strip.
    pub pictures: u64,
    /// Of the pictures in the format of the deck.
    pub bytes: u64,
    /// In the last second.
    pub pictures_per_second: u32,
    /// Making the format of the deck and sending it, for the last hundred pictures.
    pub average_ms: f32,
    pub longest_ms: f32,
    /// Replaced by a newer one before their turn.
    pub dropped: u64,
    pub last_error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_in_words() {
        let mut format = PictureFormat {
            kind: "JPEG".into(),
            width: 112,
            height: 112,
            turned: 270,
            mirrored: false,
        };
        assert_eq!(format.to_string(), "JPEG, 112 x 112, turned by 270°");
        (format.turned, format.mirrored) = (0, true);
        assert_eq!(format.to_string(), "JPEG, 112 x 112, mirrored");
    }

    #[test]
    fn details_survive_the_socket() {
        let details = DeckDetails {
            deck: DeckInfo {
                id: "A1".into(),
                name: "Deck".into(),
                columns: 4,
                rows: 2,
                key_size: 96,
                dials: 0,
                touch_keys: 2,
                strip: Some((248, 58)),
                simulated: false,
            },
            facts: Facts {
                usb: Some(Usb::default()),
                ..Facts::default()
            },
            traffic: Traffic::default(),
            limit: 30,
            is_slowed: false,
            processor: None,
        };
        let text = serde_json::to_string(&details).unwrap();
        assert_eq!(serde_json::from_str::<DeckDetails>(&text).unwrap(), details);
    }
}
