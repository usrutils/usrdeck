// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Which items of a page are on the deck, and where.

use usrdeck_core::action::Place;
use usrdeck_core::ipc::Part;
use usrdeck_core::model::{DeckInfo, Gesture, Item, Link, Menu, Page};
use usrdeck_core::span::Spread;

use crate::slides::Area;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Key(u8),
    /// Without a picture.
    Dial(u8),
    /// From this column on.
    Strip(u32),
    /// Behind the whole strip.
    Behind,
    /// An extra of an item or a button of its menu, without a picture. The dial is the one of the item.
    Extra(u8),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub spot: Spot,
    pub width: u32,
    pub height: u32,
    pub item: Item,
    /// Where its keys are in its picture, when it covers more than one.
    pub area: Option<Area>,
}

impl Slot {
    pub fn place(&self) -> Place {
        match self.spot {
            Spot::Key(_) => Place::Key,
            Spot::Dial(_) | Spot::Extra(_) => Place::Dial,
            Spot::Strip(_) | Spot::Behind => Place::Strip,
        }
    }

    /// The key or dial. For a widget it is the first dial below.
    pub fn position(&self, deck: &DeckInfo) -> u8 {
        match self.spot {
            Spot::Key(number) | Spot::Dial(number) | Spot::Extra(number) => number,
            Spot::Strip(x) => {
                let width = deck.strip.map_or(1, |(width, _)| width.max(1));
                (x * u32::from(deck.dials) / width) as u8
            }
            Spot::Behind => 0,
        }
    }

    /// None: it has no picture.
    pub fn part(&self) -> Option<Part> {
        match self.spot {
            Spot::Key(key) => Some(Part::Key(key)),
            Spot::Dial(_) | Spot::Extra(_) => None,
            Spot::Strip(_) | Spot::Behind => Some(Part::Strip),
        }
    }

    /// The keys that show it.
    pub fn keys(&self) -> Vec<u8> {
        match (self.spot, &self.area) {
            (_, Some(area)) => {
                let keys = area.pieces.iter().filter_map(|piece| match piece.part {
                    Part::Key(key) => Some(key),
                    Part::Strip => None,
                });
                keys.collect()
            }
            (Spot::Key(key), None) => vec![key],
            _ => Vec::new(),
        }
    }

    /// Whether the action can go on as it is when the item is changed to the other.
    pub fn is_like(&self, other: &Self) -> bool {
        self.item.action == other.item.action
            && self.place() == other.place()
            && (self.width, self.height) == (other.width, other.height)
    }
}

/// `page` is without slideshows, see `Page::with_slides`. It can be made for a larger deck. What has
/// no place on this one is left out. `spread` tells which items cover more than their key.
pub fn of(page: &Page, spread: &Spread, deck: &DeckInfo) -> Vec<Slot> {
    let mut slots = Vec::new();
    for (key, item) in page.keys.range(..deck.keys()) {
        let size = spread.size(*key);
        let keys = deck.grid().keys(*key, size);
        let area = Area::new(&keys, None, deck).filter(|_| !size.is_one());
        let one = (deck.key_size, deck.key_size);
        let (width, height) = area.as_ref().map_or(one, |area| (area.width, area.height));
        slots.push(Slot {
            spot: Spot::Key(*key),
            width,
            height,
            item: item.clone(),
            area,
        });
    }
    for dial in 0..deck.dials {
        // A widget that has the dial gets its turns, so this item could do nothing.
        let own = page.dials.get(&dial);
        if let Some(item) = own.filter(|own| page.dial(dial).is_some_and(|item| item.id == own.id))
        {
            slots.push(Slot {
                spot: Spot::Dial(dial),
                width: 0,
                height: 0,
                item: item.clone(),
                area: None,
            });
        }
    }
    let (strip, height) = deck.strip.unwrap_or_default();
    for widget in page.strip.iter().filter(|widget| widget.x < strip) {
        slots.push(Slot {
            spot: Spot::Strip(widget.x),
            width: widget.width.clamp(1, strip),
            height,
            item: widget.item.clone(),
            area: None,
        });
    }
    let extras = slots.iter().filter(|slot| slot.place() != Place::Key);
    let extras = extras.flat_map(|slot| {
        let dial = slot.position(deck);
        // Only a widget can show a menu.
        let menu = slot.item.menu.iter();
        let menu = menu.filter(|_| slot.place() == Place::Strip);
        let extras = slot.item.extras.iter().map(|extra| &extra.item);
        extras
            .chain(menu.flat_map(Menu::items))
            .map(move |item| Slot {
                spot: Spot::Extra(dial),
                width: 0,
                height: 0,
                item: item.clone(),
                area: None,
            })
    });
    let mut extras: Vec<_> = extras.collect();
    let keys = page.keys.range(..deck.keys());
    let twice = keys.flat_map(|(_, item)| item.extras_for(Gesture::PressTwice));
    extras.extend(twice.map(|item| Slot {
        spot: Spot::Extra(0),
        width: 0,
        height: 0,
        item: item.clone(),
        area: None,
    }));
    // An item on a key has them only for a dial that it is linked to.
    for dial in (0..deck.dials).filter(|dial| page.dial(*dial).is_none()) {
        let mut linked = page.linked(Link::Dial(dial));
        let on_keys = |item: &&Item| {
            let mut keys = page.keys.range(..deck.keys());
            keys.any(|(_, own)| own.id == item.id)
        };
        let Some(item) = linked.find(on_keys) else {
            continue;
        };
        let of_dial = [Gesture::Press, Gesture::Turn, Gesture::TurnPressed];
        let own = of_dial.into_iter().flat_map(|when| item.extras_for(when));
        extras.extend(own.map(|item| Slot {
            spot: Spot::Extra(dial),
            width: 0,
            height: 0,
            item: item.clone(),
            area: None,
        }));
    }
    slots.extend(extras);
    if let Some(item) = page.strip_background.as_ref().filter(|_| strip > 0) {
        slots.push(Slot {
            spot: Spot::Behind,
            width: strip,
            height,
            item: item.clone(),
            area: None,
        });
    }
    slots
}

#[cfg(test)]
mod tests {
    use serde_json::Value;
    use usrdeck_core::model::{Look, Widget};
    use usrdeck_device::Simulated;

    use super::*;

    #[test]
    fn leaves_out_what_has_no_place() {
        let item = |id: &str| Item {
            id: id.into(),
            action: "test/a".into(),
            settings: Value::Null,
            look: Look::default(),
            extras: Vec::new(),
            menu: None,
            links: Vec::new(),
            size: usrdeck_core::span::KeySize::default(),
        };
        let widget = |id: &str, x, dials| Widget {
            x,
            width: 200,
            dials,
            item: item(id),
        };
        let page = Page {
            keys: [(7, item("key")), (8, item("no-such-key"))].into(),
            dials: [(0, item("hidden")), (1, item("dial"))].into(),
            strip: vec![widget("wide", 0, vec![0]), widget("outside", 800, vec![])],
            strip_background: Some(item("behind")),
            ..Page::default()
        };
        let ids = |deck: &DeckInfo| -> Vec<String> {
            let slots = of(&page, &Spread::default(), deck);
            slots.into_iter().map(|slot| slot.item.id).collect()
        };
        let mut deck = Simulated::info();
        assert_eq!(ids(&deck), ["key", "dial", "wide", "behind"]);
        (deck.strip, deck.dials) = (None, 0);
        assert_eq!(ids(&deck), ["key"]);
    }
}
