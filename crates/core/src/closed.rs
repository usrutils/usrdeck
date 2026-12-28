// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What a deck shows while no program uses it.

use serde::{Deserialize, Serialize};

use crate::model::DeckInfo;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClosedShows {
    /// The one that the deck has itself.
    #[default]
    Logo,
    Black,
    /// `Closed::picture`. Without one it is the logo.
    Picture,
    /// What was there last. It does not move any more.
    Last,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Closed {
    pub shows: ClosedShows,
    /// The name of a picture in the store of usrdeck, such as `image:…`.
    pub picture: Option<String>,
    /// In percent, for `Picture` and `Last`. None: as bright as in normal use.
    pub brightness: Option<u8>,
}

/// A part of a `Front`, in its pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Where keys and strip are on a deck, so that one picture can go over all of it. What lies between
/// them is hidden, as behind the bars of a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Front {
    pub width: u32,
    pub height: u32,
    /// By number, with the touch keys at the end.
    pub keys: Vec<Place>,
    pub strip: Option<Place>,
}

impl Front {
    pub fn new(deck: &DeckInfo) -> Self {
        let (columns, rows) = (u32::from(deck.columns), u32::from(deck.rows));
        let size = deck.key_size;
        let strip = deck.strip.unwrap_or_default();
        // The first two have one screen below everything, and these are the places on it:
        // https://docs.elgato.com/streamdeck/hid/stream-deck-plus
        // https://docs.elgato.com/streamdeck/hid/stream-deck-plus-xl
        // Of the others only the pictures are known, so the gaps are a guess.
        let gap = size / 4;
        let (left, top, (across, by), down, (width, below), end) = match (columns, rows, strip) {
            (4, 2, (800, 100)) => (13, 12, (219, 1), 160, (800, 380), 480),
            (9, 4, (1200, 100)) => (11, 32, (287, 2), 143, (1280, 674), 800),
            _ => {
                let step = size + gap;
                let width = (columns * step).max(strip.0);
                let left = (width - columns * step + gap) / 2;
                let below = rows * step;
                (
                    left,
                    gap / 2,
                    (step, 1),
                    step,
                    (width, below),
                    below + strip.1,
                )
            }
        };
        let mut keys = Vec::new();
        for row in 0..rows {
            keys.extend((0..columns).map(|column| Place {
                x: left + column * across / by,
                y: top + row * down,
                width: size,
                height: size,
            }));
        }
        // They are on both sides of the strip, or of the middle.
        let touch_keys = u32::from(deck.touch_keys);
        let side = if strip.1 > 0 { strip.1 } else { size / 2 };
        let room = (width - strip.0) / touch_keys.max(1);
        let half = touch_keys.div_ceil(2);
        keys.extend((0..touch_keys).map(|key| Place {
            x: key * room + if key < half { 0 } else { strip.0 } + room.saturating_sub(side) / 2,
            y: below,
            width: side.min(room),
            height: side,
        }));
        Self {
            width,
            height: if touch_keys > 0 {
                end.max(below + side)
            } else {
                end
            },
            keys,
            strip: deck.strip.map(|(own, height)| Place {
                x: (width - own) / 2,
                y: below,
                width: own,
                height,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deck((columns, rows): (u8, u8), key_size: u32, strip: Option<(u32, u32)>) -> DeckInfo {
        DeckInfo {
            id: String::new(),
            name: String::new(),
            columns,
            rows,
            key_size,
            dials: 0,
            touch_keys: 0,
            strip,
            simulated: true,
        }
    }

    #[test]
    fn every_part_has_a_place_of_its_own() {
        let neo = DeckInfo {
            touch_keys: 2,
            ..deck((4, 2), 96, Some((248, 58)))
        };
        let decks = [
            deck((4, 2), 120, Some((800, 100))),
            deck((9, 4), 112, Some((1200, 100))),
            neo,
            deck((3, 2), 80, None),
            deck((8, 4), 96, None),
            deck((0, 0), 0, None),
        ];
        for deck in decks {
            let front = Front::new(&deck);
            assert_eq!(front.keys.len(), usize::from(deck.keys()));
            assert_eq!(front.strip.map(|it| (it.width, it.height)), deck.strip);
            let all: Vec<Place> = front.keys.iter().copied().chain(front.strip).collect();
            for (at, one) in all.iter().enumerate() {
                assert!(one.x + one.width <= front.width, "{deck:?}");
                assert!(one.y + one.height <= front.height, "{deck:?}");
                assert!(one.width > 0 && one.height > 0);
                for other in &all[at + 1..] {
                    let is_beside = one.x + one.width <= other.x || other.x + other.width <= one.x;
                    let is_above = one.y + one.height <= other.y || other.y + other.height <= one.y;
                    assert!(is_beside || is_above, "{one:?} {other:?}");
                }
            }
        }
    }

    #[test]
    fn the_strip_is_below_all_keys() {
        let front = Front::new(&deck((4, 2), 120, Some((800, 100))));
        assert_eq!((front.width, front.height), (800, 480));
        assert_eq!((front.keys[0].x, front.keys[3].x), (13, 670));
        assert_eq!(front.strip.unwrap().y, 380);
    }
}
