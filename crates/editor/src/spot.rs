// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Places on a page, and what can be done with the items there.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};

use serde::{Deserialize, Serialize};
use usrdeck_core::action::Place;
use usrdeck_core::model::{DeckInfo, Item, Page, Widget};
use usrdeck_core::span::Grid;

use crate::strip::{self, Strip};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Spot {
    Key(u8),
    Dial(u8),
    /// By the id of its item, since widgets move.
    Widget(String),
    /// A free part of the strip, somewhere around this place.
    Gap(u32),
    /// Behind the whole touch strip.
    Background,
}

impl Spot {
    pub fn place(&self) -> Place {
        match self {
            Self::Key(_) => Place::Key,
            Self::Dial(_) => Place::Dial,
            Self::Widget(_) | Self::Gap(_) | Self::Background => Place::Strip,
        }
    }
}

/// What the deck has, with a Stream Deck + when nobody knows of any.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub columns: u8,
    pub rows: u8,
    pub dials: u8,
    pub strip: Option<Strip>,
    pub strip_height: u32,
}

impl Default for Shape {
    fn default() -> Self {
        Self {
            columns: 4,
            rows: 2,
            dials: 4,
            strip: Some(Strip {
                width: 800,
                grid: 200,
                dials: 4,
            }),
            strip_height: 100,
        }
    }
}

impl Shape {
    pub fn of(deck: &DeckInfo) -> Self {
        Self {
            columns: deck.columns.max(1),
            rows: deck.rows,
            dials: deck.dials,
            strip: deck.strip.map(|(width, _)| Strip {
                width,
                grid: width / u32::from(deck.dials.max(1)),
                dials: deck.dials,
            }),
            strip_height: deck.strip.map_or(0, |(_, height)| height),
        }
    }

    pub fn keys(&self) -> u8 {
        self.columns.saturating_mul(self.rows)
    }

    pub fn grid(&self) -> Grid {
        Grid {
            columns: self.columns,
            rows: self.rows,
        }
    }

    /// The key that many columns and rows away.
    pub fn key_beside(&self, key: u8, columns: i32, rows: i32) -> Option<u8> {
        let column = i32::from(key % self.columns) + columns;
        let row = i32::from(key / self.columns) + rows;
        let inside = (0..i32::from(self.columns)).contains(&column)
            && (0..i32::from(self.rows)).contains(&row);
        inside.then(|| (row * i32::from(self.columns) + column) as u8)
    }

    pub fn distance(&self, from: u8, to: u8) -> (i32, i32) {
        let column = |key: u8| i32::from(key % self.columns);
        let row = |key: u8| i32::from(key / self.columns);
        (column(to) - column(from), row(to) - row(from))
    }
}

pub fn new_id() -> String {
    // Every `RandomState` has random keys, which is enough for names that must not repeat.
    let random = || RandomState::new().build_hasher().finish();
    format!("{:016x}", random() ^ random().rotate_left(17))
}

pub fn item<'a>(page: &'a Page, spot: &Spot) -> Option<&'a Item> {
    match spot {
        Spot::Key(key) => page.keys.get(key),
        Spot::Dial(dial) => page.dials.get(dial),
        Spot::Widget(id) => page
            .strip
            .iter()
            .map(|widget| &widget.item)
            .find(|item| item.id == *id),
        Spot::Background => page.strip_background.as_ref(),
        Spot::Gap(_) => None,
    }
}

pub fn item_mut<'a>(page: &'a mut Page, spot: &Spot) -> Option<&'a mut Item> {
    match spot {
        Spot::Key(key) => page.keys.get_mut(key),
        Spot::Dial(dial) => page.dials.get_mut(dial),
        Spot::Widget(id) => page
            .strip
            .iter_mut()
            .map(|widget| &mut widget.item)
            .find(|item| item.id == *id),
        Spot::Background => page.strip_background.as_mut(),
        Spot::Gap(_) => None,
    }
}

pub fn remove(page: &mut Page, spot: &Spot) -> Option<Item> {
    match spot {
        Spot::Key(key) => page.keys.remove(key),
        Spot::Dial(dial) => page.dials.remove(dial),
        Spot::Widget(id) => {
            let ix = page.strip.iter().position(|widget| widget.item.id == *id)?;
            Some(page.strip.remove(ix).item)
        }
        Spot::Background => page.strip_background.take(),
        Spot::Gap(_) => None,
    }
}

/// Puts an item somewhere and takes away what was there. On a free part of the strip `width`
/// is what it would like to have. None when there is no room.
pub fn put(
    page: &mut Page,
    strip: Option<Strip>,
    spot: &Spot,
    item: Item,
    width: u32,
) -> Option<Spot> {
    match spot {
        Spot::Key(key) => {
            page.keys.insert(*key, item);
        }
        Spot::Dial(dial) => {
            // The link would win, and the new item would do nothing.
            for widget in &mut page.strip {
                widget.dials.retain(|linked| linked != dial);
            }
            page.dials.insert(*dial, item);
        }
        Spot::Widget(id) => {
            let widget = page.strip.iter_mut().find(|widget| widget.item.id == *id)?;
            let new = Spot::Widget(item.id.clone());
            widget.item = item;
            return Some(new);
        }
        Spot::Gap(x) => {
            let left = i64::from(*x) - i64::from(width) / 2;
            let place = strip::fit(page, strip?, left, width, None, true)?;
            return Some(add_widget(page, strip?, item, place));
        }
        Spot::Background => page.strip_background = Some(item),
    }
    Some(spot.clone())
}

/// Links the dials below it that have nothing yet.
pub fn add_widget(page: &mut Page, strip: Strip, item: Item, (x, width): (u32, u32)) -> Spot {
    let mut dials = strip::dials_below(strip, x, width);
    dials.retain(|dial| page.dial(*dial).is_none() && page.block_on_dial(*dial).is_none());
    let spot = Spot::Widget(item.id.clone());
    page.strip.push(Widget {
        x,
        width,
        dials,
        item,
    });
    page.strip.sort_by_key(|widget| widget.x);
    spot
}

/// With new ids, also for its extras and the buttons of its menu.
pub fn copy_of(item: &Item) -> Item {
    let mut item = item.clone();
    item.id = new_id();
    for part in item.parts_mut() {
        part.id = new_id();
    }
    item
}

/// A copy on the same page. Two items cannot have the same dial or key.
pub fn copy_beside(item: &Item) -> Item {
    Item {
        links: Vec::new(),
        ..copy_of(item)
    }
}

/// Moves or copies one item. Two items change places when both fit there.
pub fn move_item(
    page: &mut Page,
    strip: Option<Strip>,
    from: &Spot,
    to: &Spot,
    copy: bool,
    width: u32,
    fits: impl Fn(&Item, Place) -> bool,
) -> Option<Spot> {
    if from == to {
        return None;
    }
    let mut moved = item(page, from)?.clone();
    let stays_in_kind = from.place() == to.place();
    if !stays_in_kind && !fits(&moved, to.place()) {
        return None;
    }
    if !stays_in_kind {
        // A key is linked to a dial, and a widget to a key.
        moved.links.clear();
    }
    if copy {
        return put(page, strip, to, copy_beside(&moved), width);
    }
    if let (Spot::Widget(one), Spot::Widget(other)) = (from, to) {
        strip::swap(page, strip?, one, other);
        return Some(from.clone());
    }
    let Some(mut other) = item(page, to).cloned() else {
        let mut after = page.clone();
        remove(&mut after, from);
        let spot = put(&mut after, strip, to, moved, width)?;
        *page = after;
        return Some(spot);
    };
    if !stays_in_kind && !fits(&other, from.place()) {
        return None;
    }
    if !stays_in_kind {
        other.links.clear();
    }
    // Afterwards the ids are at other places, so the one that is named by its id goes first.
    if matches!(from, Spot::Widget(_)) {
        put(page, strip, from, other, width)?;
        put(page, strip, to, moved, width)
    } else {
        let spot = put(page, strip, to, moved, width)?;
        put(page, strip, from, other, width)?;
        Some(spot)
    }
}

/// Moves or copies several keys at once. Keys in the way go to where the moved ones were.
pub fn move_keys(
    page: &mut Page,
    shape: Shape,
    keys: &[u8],
    (columns, rows): (i32, i32),
    copy: bool,
) -> Option<Vec<u8>> {
    let targets: Vec<u8> = keys
        .iter()
        .map(|key| shape.key_beside(*key, columns, rows))
        .collect::<Option<_>>()?;
    if keys.is_empty() || (columns, rows) == (0, 0) {
        return None;
    }
    if copy {
        let copies: Vec<_> = keys
            .iter()
            .map(|key| page.keys.get(key).map(copy_beside))
            .collect();
        for (target, item) in targets.iter().zip(copies) {
            if let Some(item) = item {
                page.keys.insert(*target, item);
            }
        }
        return Some(targets);
    }
    let moved: Vec<_> = keys.iter().map(|key| page.keys.remove(key)).collect();
    let mut freed: Vec<u8> = keys
        .iter()
        .copied()
        .filter(|key| !targets.contains(key))
        .collect();
    freed.sort_unstable();
    let mut freed = freed.into_iter();
    let mut in_the_way: Vec<u8> = targets
        .iter()
        .copied()
        .filter(|key| !keys.contains(key))
        .collect();
    in_the_way.sort_unstable();
    for key in in_the_way {
        let place = freed.next();
        if let (Some(item), Some(place)) = (page.keys.remove(&key), place) {
            page.keys.insert(place, item);
        }
    }
    for (target, item) in targets.iter().zip(moved) {
        if let Some(item) = item {
            page.keys.insert(*target, item);
        }
    }
    Some(targets)
}

/// What is on the clipboard, as JSON text.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Copied {
    pub usrdeck_items: Vec<CopiedItem>,
    /// What is in the folders among them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<Page>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct CopiedItem {
    pub place: Place,
    /// The key or dial, or the left edge on the strip.
    pub at: u32,
    pub width: u32,
    pub item: Item,
}

pub fn copy(page: &Page, spots: &[Spot]) -> Copied {
    let one = |spot: &Spot| {
        let (at, width) = match spot {
            Spot::Key(at) | Spot::Dial(at) => (u32::from(*at), 0),
            Spot::Widget(id) => {
                let widget = page.strip.iter().find(|widget| widget.item.id == *id)?;
                (widget.x, widget.width)
            }
            Spot::Gap(_) | Spot::Background => return None,
        };
        Some(CopiedItem {
            place: spot.place(),
            at,
            width,
            item: item(page, spot)?.clone(),
        })
    };
    let mut items: Vec<_> = spots.iter().filter_map(one).collect();
    items.sort_by_key(|item| (item.place as u8, item.at));
    Copied {
        folders: Vec::new(),
        usrdeck_items: items,
    }
}

/// Pastes at the cursor. Several keys keep their arrangement, and what leaves the deck is left out.
pub fn paste(
    page: &mut Page,
    shape: Shape,
    copied: &Copied,
    cursor: &Spot,
    width: impl Fn(&Item) -> u32,
    fits: impl Fn(&Item, Place) -> bool,
) -> Vec<Spot> {
    let items = &copied.usrdeck_items;
    if let [one] = items.as_slice()
        && (one.place == cursor.place() || fits(&one.item, cursor.place()))
    {
        let wanted = if one.width > 0 {
            one.width
        } else {
            width(&one.item)
        };
        // A widget goes beside the selected one, not over it.
        let spot = match cursor {
            Spot::Widget(id) => {
                let widget = page.strip.iter().find(|widget| widget.item.id == *id);
                Spot::Gap(widget.map_or(0, |widget| widget.x + widget.width + wanted / 2))
            }
            other => other.clone(),
        };
        let new = put(page, shape.strip, &spot, copy_beside(&one.item), wanted);
        return new.into_iter().collect();
    }
    let first_key = items
        .iter()
        .find(|item| item.place == Place::Key)
        .map_or(0, |item| item.at as u8);
    let start = match cursor {
        Spot::Key(key) => *key,
        _ => first_key,
    };
    let mut new = Vec::new();
    for copied in items {
        let spot = match copied.place {
            Place::Key => {
                let (columns, rows) = shape.distance(first_key, copied.at as u8);
                match shape.key_beside(start, columns, rows) {
                    Some(key) => Spot::Key(key),
                    None => continue,
                }
            }
            Place::Dial if copied.at < u32::from(shape.dials) => Spot::Dial(copied.at as u8),
            Place::Dial => continue,
            Place::Strip => Spot::Gap(copied.at + copied.width / 2),
        };
        let item = copy_beside(&copied.item);
        new.extend(put(page, shape.strip, &spot, item, copied.width));
    }
    new
}

/// Copies to the next free places.
pub fn duplicate(page: &mut Page, shape: Shape, spots: &[Spot]) -> Vec<Spot> {
    let mut new = Vec::new();
    for spot in spots {
        let Some(item) = item(page, spot).map(copy_beside) else {
            continue;
        };
        let free = |from: u8, count: u8, used: &dyn Fn(u8) -> bool| {
            (1..count)
                .map(|step| (from + step) % count)
                .find(|at| !used(*at))
        };
        let (target, width) = match spot {
            Spot::Key(key) => {
                let spread = page.spread(shape.grid());
                let is_used = |key| page.keys.contains_key(&key) || spread.is_covered(key);
                let place = free(*key, shape.keys(), &is_used);
                (place.map(Spot::Key), 0)
            }
            Spot::Dial(dial) => {
                let place = free(*dial, shape.dials, &|dial| page.dial(dial).is_some());
                (place.map(Spot::Dial), 0)
            }
            Spot::Widget(id) => {
                let widget = page.strip.iter().find(|widget| widget.item.id == *id);
                let Some(widget) = widget else { continue };
                let middle = widget.x + widget.width + widget.width / 2;
                (Some(Spot::Gap(middle)), widget.width)
            }
            Spot::Gap(_) | Spot::Background => continue,
        };
        if let Some(target) = target {
            new.extend(put(page, shape.strip, &target, item, width));
        }
    }
    new
}

#[cfg(test)]
pub mod tests {
    use serde_json::Value;
    use usrdeck_core::model::Look;

    use super::*;

    pub fn item(id: &str) -> Item {
        Item {
            id: id.into(),
            action: "builtin/clock".into(),
            settings: Value::Null,
            look: Look::default(),
            extras: Vec::new(),
            menu: None,
            links: Vec::new(),
            size: usrdeck_core::span::KeySize::default(),
        }
    }

    fn page(keys: &[u8]) -> Page {
        let keys = keys.iter().map(|key| (*key, item(&format!("k{key}"))));
        Page {
            keys: keys.collect(),
            ..Page::default()
        }
    }

    fn keys(page: &Page) -> Vec<(u8, &str)> {
        let keys = page.keys.iter();
        keys.map(|(key, item)| (*key, item.id.as_str())).collect()
    }

    fn step(page: &mut Page, from: Spot, to: Spot, copy: bool) -> Option<Spot> {
        let strip = Shape::default().strip;
        move_item(page, strip, &from, &to, copy, 200, |_, _| true)
    }

    #[test]
    fn keys_move_swap_and_copy() {
        let mut page = page(&[0, 1]);
        step(&mut page, Spot::Key(0), Spot::Key(1), false).unwrap();
        assert_eq!(keys(&page), [(0, "k1"), (1, "k0")]);
        step(&mut page, Spot::Key(0), Spot::Key(7), false).unwrap();
        assert_eq!(keys(&page), [(1, "k0"), (7, "k1")]);
        step(&mut page, Spot::Key(7), Spot::Key(2), true).unwrap();
        assert_eq!(page.keys.len(), 3);
        assert_ne!(page.keys[&2].id, page.keys[&7].id);
        assert_eq!(page.keys[&2].action, page.keys[&7].action);
    }

    #[test]
    fn items_move_between_kinds() {
        let mut page = page(&[0, 1]);
        let widget = step(&mut page, Spot::Key(0), Spot::Gap(300), false).unwrap();
        assert_eq!(widget, Spot::Widget("k0".into()));
        assert_eq!((page.strip[0].x, page.strip[0].width), (200, 200));
        assert_eq!(page.strip[0].dials, [1]);
        // The key takes the place of the widget, and the other way round.
        step(&mut page, widget, Spot::Key(1), false).unwrap();
        assert_eq!(keys(&page), [(1, "k0")]);
        assert_eq!(page.strip[0].item.id, "k1");
        // An own action on a dial ends its link.
        step(&mut page, Spot::Key(1), Spot::Dial(1), false).unwrap();
        assert!(page.strip[0].dials.is_empty());
        assert_eq!(page.dial(1).unwrap().id, "k0");
        // Nothing is lost when the action does not fit.
        let before = page.clone();
        let no = move_item(
            &mut page,
            Shape::default().strip,
            &Spot::Dial(1),
            &Spot::Key(0),
            false,
            200,
            |_, _| false,
        );
        assert_eq!((no, page), (None, before));
    }

    #[test]
    fn groups_keep_their_arrangement() {
        let shape = Shape::default();
        let mut page = page(&[0, 1, 2]);
        assert_eq!(
            move_keys(&mut page, shape, &[0, 1], (1, 0), false),
            Some(vec![1, 2])
        );
        assert_eq!(keys(&page), [(0, "k2"), (1, "k0"), (2, "k1")]);
        assert_eq!(move_keys(&mut page, shape, &[1, 2], (2, 0), false), None);
        move_keys(&mut page, shape, &[1, 2], (0, 1), true).unwrap();
        assert_eq!(page.keys.len(), 5);
    }

    #[test]
    fn pastes_and_duplicates() {
        let shape = Shape::default();
        let mut page = page(&[0, 5]);
        let copied = copy(&page, &[Spot::Key(5), Spot::Key(0)]);
        let text = serde_json::to_string(&copied).unwrap();
        let copied: Copied = serde_json::from_str(&text).unwrap();
        let paste = |page: &mut Page, copied: &Copied, at| {
            super::paste(page, shape, copied, &at, |_| 200, |_, _| true)
        };
        // One column right and one row down from there is still on the deck.
        let new = paste(&mut page, &copied, Spot::Key(2));
        assert_eq!(new, [Spot::Key(2), Spot::Key(7)]);
        assert_eq!(paste(&mut page, &copied, Spot::Key(3)), [Spot::Key(3)]);
        let one = copy(&page, &[Spot::Key(0)]);
        let new = paste(&mut page, &one, Spot::Gap(100));
        assert_eq!(page.strip.len(), 1);
        let beside = paste(&mut page, &one, new[0].clone());
        assert_eq!(page.strip[1].x, 200);
        assert_eq!(duplicate(&mut page, shape, &beside).len(), 1);
        assert_eq!(page.strip[2].x, 400);
        assert_eq!(duplicate(&mut page, shape, &[Spot::Key(0)]), [Spot::Key(1)]);
    }
}
