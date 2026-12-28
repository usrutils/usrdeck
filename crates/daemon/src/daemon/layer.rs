// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What scripts of routines changed on the deck. It lies over the open page until another one
//! opens, and nothing of it is saved unless a script asks for that.

use serde_json::{Map, json};
use usrdeck_core::action::Place;
use usrdeck_core::api;
use usrdeck_core::grant::is_code;
use usrdeck_core::model::{Item, Widget};
use usrdeck_core::routine::{NewItem, ShownItem, Spot as At};

use super::*;

/// Different places on one deck.
const MOST: usize = 128;
/// The fields of `Look`.
const FIELDS: [&str; 9] = [
    "title",
    "icon",
    "color",
    "icon_color",
    "background",
    "accent",
    "font",
    "effect",
    "hide_title",
];

#[derive(Default)]
pub(super) struct Layer {
    /// The profile and the page that it lies over.
    page: (String, String),
    changes: Vec<Change>,
    /// The brightness before the first change, and after the last one.
    brightness: Option<(u8, u8)>,
}

#[derive(Clone)]
struct Change {
    spot: At,
    /// None: whatever the page has there.
    place: Option<Put>,
    look: Map<String, Value>,
}

#[derive(Clone)]
enum Put {
    Nothing,
    Item(Box<Item>),
}

fn range(spot: &At) -> Option<std::ops::Range<u32>> {
    match spot {
        At::Strip { x, width, .. } => Some(*x..x.saturating_add(*width)),
        _ => None,
    }
}

fn overlaps(widget: &Widget, range: &std::ops::Range<u32>) -> bool {
    widget.x < range.end && range.start < widget.x.saturating_add(widget.width)
}

fn is_same_place(one: &At, other: &At) -> bool {
    match (one, other) {
        (
            At::Strip { x, width, .. },
            At::Strip {
                x: x2, width: w2, ..
            },
        ) => (x, width) == (x2, w2),
        _ => one == other,
    }
}

fn with_changes(look: &Look, changes: &Map<String, Value>) -> Result<Look, String> {
    let mut all = json!(look);
    if let Some(all) = all.as_object_mut() {
        for (name, value) in changes {
            if !FIELDS.contains(&name.as_str()) {
                return Err(format!("a look has no {name}"));
            }
            if value.is_null() {
                all.remove(name);
            } else {
                all.insert(name.clone(), value.clone());
            }
        }
    }
    serde_json::from_value(all).map_err(|error| format!("this is no look: {error}"))
}

/// The item at a place, without those below others.
fn item_at<'a>(page: &'a mut Page, spot: &At) -> Option<&'a mut Item> {
    match spot {
        At::Key { key } => page.keys.get_mut(key),
        At::Dial { dial } => page.dials.get_mut(dial),
        At::Strip { x, .. } => {
            let mut widgets = page.strip.iter_mut();
            let found = widgets.find(|own| overlaps(own, &(*x..x.saturating_add(1))));
            found.map(|widget| &mut widget.item)
        }
        At::Behind { .. } => page.strip_background.as_mut(),
    }
}

fn put(page: &mut Page, spot: &At, item: Option<Item>) {
    match spot {
        At::Key { key } => {
            page.keys.remove(key);
            page.keys.extend(item.map(|item| (*key, item)));
        }
        At::Dial { dial } => {
            page.dials.remove(dial);
            page.dials.extend(item.map(|item| (*dial, item)));
        }
        At::Strip { x, width, dials } => {
            let own = *x..x.saturating_add(*width);
            page.strip.retain(|widget| !overlaps(widget, &own));
            if let Some(item) = item {
                for widget in &mut page.strip {
                    widget.dials.retain(|dial| !dials.contains(dial));
                }
                page.strip.push(Widget {
                    x: *x,
                    width: *width,
                    dials: dials.clone(),
                    item,
                });
            }
        }
        At::Behind { .. } => page.strip_background = item,
    }
}

impl Layer {
    pub(super) fn is_empty(&self) -> bool {
        self.changes.is_empty() && self.brightness.is_none()
    }

    /// `page` is without slideshows.
    pub(super) fn lie_over(&self, page: &mut Page) {
        for change in &self.changes {
            match &change.place {
                Some(Put::Nothing) => put(page, &change.spot, None),
                Some(Put::Item(item)) => put(page, &change.spot, Some(Item::clone(item))),
                None => {}
            }
            if let Some(item) = item_at(page, &change.spot)
                && let Ok(look) = with_changes(&item.look, &change.look)
            {
                item.look = look;
            }
        }
    }

    fn covered(&self) -> impl Iterator<Item = &At> {
        let placed = self.changes.iter().filter(|change| change.place.is_some());
        placed.map(|change| &change.spot)
    }

    /// Slideshows of the page get no presses there.
    pub(super) fn covers_key(&self, key: u8) -> bool {
        self.covered().any(|spot| *spot == At::Key { key })
    }

    pub(super) fn covers_strip(&self, x: u32) -> bool {
        self.covered()
            .any(|spot| range(spot).is_some_and(|range| range.contains(&x)))
    }

    pub(super) fn covers_dial(&self, dial: u8, deck: &DeckInfo) -> bool {
        let is_own = |spot: &At| match spot {
            At::Dial { dial: own } => *own == dial,
            At::Strip { dials, .. } => dials.contains(&dial),
            _ => false,
        };
        let (width, _) = deck.strip.unwrap_or_default();
        let middle = width * (2 * u32::from(dial) + 1) / (2 * u32::from(deck.dials)).max(1);
        self.covered().any(is_own) || (width > 0 && self.covers_strip(middle))
    }

    fn item_mut(&mut self, id: &str) -> Option<&mut Item> {
        let items = self
            .changes
            .iter_mut()
            .filter_map(|change| match &mut change.place {
                Some(Put::Item(item)) => Some(&mut **item),
                _ => None,
            });
        items.into_iter().find(|item| item.id == id)
    }

    /// The change at a place, where a new one is on top of the others.
    fn change(&mut self, spot: At) -> Result<&mut Change, String> {
        let old = self
            .changes
            .iter()
            .position(|change| is_same_place(&change.spot, &spot));
        let place = match old {
            Some(old) => old,
            None if self.changes.len() >= MOST => {
                return Err("too many places are changed, call restore() first".into());
            }
            None => {
                self.changes.push(Change {
                    spot,
                    place: None,
                    look: Map::new(),
                });
                self.changes.len() - 1
            }
        };
        Ok(&mut self.changes[place])
    }

    fn set(&mut self, spot: At, place: Put) -> Result<(), String> {
        self.changes
            .retain(|change| !is_same_place(&change.spot, &spot));
        // What lies below it for good.
        if let Some(own) = range(&spot) {
            self.changes.retain(|change| {
                let below = range(&change.spot);
                !below.is_some_and(|below| own.start <= below.start && below.end <= own.end)
            });
        }
        self.change(spot)?.place = Some(place);
        Ok(())
    }
}

impl Daemon {
    /// Another page is open now, or the daemon stops.
    pub(super) fn drop_layer(&mut self) {
        let layer = std::mem::take(&mut self.desk.layer);
        // Unless somebody else has changed it since.
        if let Some((before, _)) = layer
            .brightness
            .filter(|(_, after)| *after == self.desk.state.brightness)
        {
            self.set_brightness(before);
            self.state_changed();
            self.tell_status();
        }
    }

    pub(super) fn drop_old_layer(&mut self, page: &str) {
        let own = &self.desk.layer.page;
        if !self.desk.layer.is_empty()
            && (&own.0, own.1.as_str()) != (&self.desk.state.profile, page)
        {
            self.drop_layer();
        }
    }

    /// Runs a command of a script, which may change the brightness for a while.
    pub(super) fn with_brightness<T>(&mut self, work: impl FnOnce(&mut Self) -> T) -> T {
        let (number, before) = (self.desk.number, self.desk.state.brightness);
        let result = work(self);
        let after = self.desk.state.brightness;
        if self.desk.number == number && after != before {
            self.own_layer();
            let old = self.desk.layer.brightness.map(|(before, _)| before);
            self.desk.layer.brightness = Some((old.unwrap_or(before), after));
        }
        result
    }

    /// For the open page.
    fn own_layer(&mut self) -> &mut Layer {
        if self.desk.layer.is_empty() {
            let page = self.page().map(|page| page.id.clone());
            self.desk.layer.page = (self.desk.state.profile.clone(), page.unwrap_or_default());
        }
        &mut self.desk.layer
    }

    /// The settings that an action changed for an item that is only here.
    pub(super) fn settings_in_layer(
        &mut self,
        provider: &str,
        name: &str,
        settings: &Value,
    ) -> bool {
        let current = self.desk.number;
        let Some(id) = self.turn_to_item(name) else {
            return false;
        };
        let item = self.desk.layer.item_mut(&id);
        let item = item.filter(|item| provider_of(&item.action) == provider);
        let is_here = item.is_some();
        if let Some(item) = item {
            item.settings = settings.clone();
            if let Some(shown) = self.desk.shown.get_mut(&id) {
                shown.slot.item.settings = settings.clone();
            }
        }
        self.turn_to(current);
        is_here
    }

    /// Only for scripts of routines, about the current deck.
    pub(super) fn change_deck(&mut self, call: api::Call) -> Result<Value, String> {
        let is_question = call == api::Call::Items;
        match call {
            api::Call::Items => return Ok(json!(self.shown_items())),
            api::Call::ChangeLook { spot, look } => {
                self.check_spot(&spot)?;
                let spot = self.owner_of(spot);
                let old = self.desk.now.clone();
                let mut old = old;
                let item = item_at(&mut old, &spot).ok_or("nothing is there")?;
                with_changes(&item.look, &look)?;
                let change = self.own_layer().change(spot)?;
                change.look.extend(look);
            }
            api::Call::ClearSpot { spot } => {
                self.check_spot(&spot)?;
                let spot = self.owner_of(spot);
                self.own_layer().set(spot, Put::Nothing)?;
            }
            api::Call::PutItem { spot, item } => {
                self.check_spot(&spot)?;
                self.check_new(&spot, &item)?;
                self.api.next += 1;
                let item = Item {
                    // No other item has such an id, see `run_action`.
                    id: format!("put {}", self.api.next),
                    action: item.action,
                    settings: item.settings,
                    look: item.look,
                    extras: Vec::new(),
                    menu: None,
                    links: Vec::new(),
                    size: Default::default(),
                };
                self.own_layer().set(spot, Put::Item(Box::new(item)))?;
            }
            api::Call::Restore => self.drop_layer(),
            api::Call::Keep => self.keep_layer()?,
            _ => return Err("this is not about the deck".into()),
        }
        if !is_question {
            self.arrange();
        }
        Ok(Value::Null)
    }

    /// Every key that an item covers means the item.
    fn owner_of(&self, spot: At) -> At {
        match spot {
            At::Key { key } => At::Key {
                key: self.desk.spread.owner(key),
            },
            other => other,
        }
    }

    fn check_spot(&self, spot: &At) -> Result<(), String> {
        let deck = self.layout_deck();
        let strip = deck.strip.map_or(0, |(width, _)| width);
        let is_there = match spot {
            At::Key { key } => *key < deck.keys(),
            At::Dial { dial } => *dial < deck.dials,
            At::Strip { x, width, dials } => {
                let end = x.checked_add(*width);
                *width > 0
                    && end.is_some_and(|end| end <= strip)
                    && dials.iter().all(|dial| *dial < deck.dials)
            }
            At::Behind { background } => *background && strip > 0,
        };
        if is_there {
            Ok(())
        } else {
            Err(format!("the deck has no such place: {}", json!(spot)))
        }
    }

    fn check_new(&self, spot: &At, item: &NewItem) -> Result<(), String> {
        let info = self.info(&item.action);
        let info = info.ok_or_else(|| format!("there is no action {}", item.action))?;
        if is_code(info) {
            // It would need a question of its own.
            return Err("an action with code cannot be put there by a script".into());
        }
        let place = match spot {
            At::Key { .. } => Place::Key,
            At::Dial { .. } => Place::Dial,
            At::Strip { .. } | At::Behind { .. } => Place::Strip,
        };
        if !info.places.contains(&place) {
            return Err(format!("{} cannot be in this place", info.name));
        }
        Ok(())
    }

    fn shown_items(&self) -> Vec<ShownItem> {
        let page = &self.desk.now;
        let shown = |spot, item: &Item| ShownItem {
            spot,
            id: item.id.clone(),
            action: item.action.clone(),
            look: item.look.clone(),
        };
        let keys = page.keys.iter();
        let mut all: Vec<ShownItem> = keys
            .map(|(key, item)| shown(At::Key { key: *key }, item))
            .collect();
        let dials = page.dials.iter();
        all.extend(dials.map(|(dial, item)| shown(At::Dial { dial: *dial }, item)));
        all.extend(page.strip.iter().map(|widget| {
            let spot = At::Strip {
                x: widget.x,
                width: widget.width,
                dials: widget.dials.clone(),
            };
            shown(spot, &widget.item)
        }));
        let behind = page.strip_background.iter();
        all.extend(behind.map(|item| shown(At::Behind { background: true }, item)));
        all
    }

    /// Writes the changes into the profile. All of them or none.
    fn keep_layer(&mut self) -> Result<(), String> {
        let mut profile = self.profile().ok_or("no profile is open")?.clone();
        let open = self.page().ok_or("no page is open")?.id.clone();
        // With the items that are there now, to find them again in slideshows and among the pinned.
        let mut now = self
            .desk
            .base
            .with_slides(|show| self.desk.shows.index(&show.id));
        for change in self.desk.layer.changes.clone() {
            if let Some(place) = &change.place {
                let pages = profile.pages.iter_mut();
                let page = pages.into_iter().find(|page| page.id == open);
                let page = page.ok_or("the page is gone")?;
                if is_taken(page, &change.spot) {
                    return Err("a slideshow or an if block is in this place".into());
                }
                let item = match place {
                    Put::Nothing => None,
                    Put::Item(item) => Some(Item {
                        id: new_id(),
                        ..Item::clone(item)
                    }),
                };
                if item.is_none() && item_at(page, &change.spot).is_none() {
                    if item_at(&mut now, &change.spot).is_some() {
                        return Err("what is pinned cannot be cleared on one page".into());
                    }
                    continue;
                }
                put(page, &change.spot, item.clone());
                put(&mut now, &change.spot, item);
            }
            if change.look.is_empty() {
                continue;
            }
            let id = item_at(&mut now, &change.spot).map(|item| item.id.clone());
            if let Some(item) = id.and_then(|id| profile.find_mut(&id)) {
                item.look = with_changes(&item.look, &change.look)?;
            }
        }
        let id = profile.id.clone();
        self.store.save(profile)?;
        self.unsaved.remove(&id);
        self.desk.layer = Layer::default();
        self.tell_profile(&id);
        self.after_change();
        Ok(())
    }
}

/// A slideshow or block has the place, and would show nothing of it.
fn is_taken(page: &Page, spot: &At) -> bool {
    match spot {
        At::Key { key } => page.show_on_key(*key).is_some() || page.block_on_key(*key).is_some(),
        At::Dial { dial } => page.block_on_dial(*dial).is_some(),
        At::Strip { x, width, .. } => {
            let mut empty = page.clone();
            empty.strip.clear();
            !empty.is_free(*x, *width, None)
        }
        At::Behind { .. } => page.block_behind().is_some(),
    }
}

fn new_id() -> String {
    use std::hash::{BuildHasher, Hasher, RandomState};
    // Every `RandomState` has random keys, which is enough for names that must not repeat.
    let random = || RandomState::new().build_hasher().finish();
    format!("{:016x}", random() ^ random().rotate_left(17))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_fields_of_a_look_can_be_changed() {
        let look = json!({
            "title": "a", "icon": "b", "color": "c", "icon_color": "d", "background": "e",
            "accent": "f", "font": "g", "hide_title": true,
        });
        let changed = with_changes(&Look::default(), look.as_object().unwrap()).unwrap();
        for (name, value) in json!(changed).as_object().unwrap() {
            assert!(FIELDS.contains(&name.as_str()), "{name}");
            assert_eq!(look.get(name), Some(value));
        }
        let back = json!({"title": null, "hide_title": null});
        let changed = with_changes(&changed, back.as_object().unwrap()).unwrap();
        assert_eq!((changed.title, changed.hide_title), (None, false));
        for wrong in [json!({"titel": "a"}), json!({"title": 3})] {
            assert!(with_changes(&Look::default(), wrong.as_object().unwrap()).is_err());
        }
    }
}
