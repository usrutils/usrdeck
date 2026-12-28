// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What the formats of other programs have in common: a plugin and an action for every item, and
//! dials that each have a fixed part of the touch strip.

use std::collections::BTreeMap;

use serde_json::{Map, Value};
use usrdeck_core::model::{Item, Page, Profile, Widget};
use usrdeck_core::span::{Grid, KeySize};

/// The part of the strip that belongs to one dial.
pub const DIAL_WIDTH: u32 = 200;
/// Our own actions in files of other programs. Those cannot run them, but keep them.
const OWN: &str = "org.usrutils.usrdeck";

/// `com.example.plugin` and `com.example.plugin.action` become `provider/action`.
pub fn action_id(plugin: &str, action: &str) -> String {
    if plugin == OWN {
        let action = action.strip_prefix(OWN).unwrap_or(action);
        return action.trim_start_matches('.').replacen('.', "/", 1);
    }
    format!("{plugin}/{action}")
}

/// The other way around: the plugin and the action.
pub fn plugin_and_action(id: &str, notes: &mut Vec<String>) -> (String, String) {
    match id.split_once('/') {
        // An action of another program, which has the name of its plugin in it or at least a dot.
        Some((plugin, action)) if action.contains('.') => (plugin.into(), action.into()),
        _ => {
            notes.push(format!("{id} only works in usrdeck."));
            (OWN.into(), format!("{OWN}.{}", id.replacen('/', ".", 1)))
        }
    }
}

/// Keeps something in the settings that usrdeck has no place for, so an export can bring it back.
pub fn keep(settings: &mut Value, key: &str, value: Value) {
    if !settings.is_object() {
        *settings = Value::Object(Map::new());
    }
    settings[key] = value;
}

/// Takes it out again. Only the format that it came from gets it.
pub fn kept(settings: &mut Value, key: &str) -> Option<Value> {
    settings.as_object_mut()?.remove(key)
}

/// An empty text means the same as none.
pub fn text(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|text| !text.trim().is_empty())
        .map(str::to_owned)
}

/// `#rrggbb`, except for the color that every item has at first.
pub fn color(value: &Value, usual: &str) -> Option<String> {
    let color = value.as_str()?;
    let digits = color.strip_prefix('#')?;
    let right = digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit());
    (right && !color.eq_ignore_ascii_case(usual)).then(|| color.to_ascii_lowercase())
}

/// A dial with its part of the strip.
pub fn widget(dial: u8, item: Item) -> Widget {
    Widget {
        x: u32::from(dial) * DIAL_WIDTH,
        width: DIAL_WIDTH,
        dials: vec![dial],
        item,
    }
}

/// The pages without what only usrdeck has: pinned items, slideshows, if blocks, menus and added actions.
pub fn plain_pages(profile: &Profile, notes: &mut Vec<String>) -> Vec<Page> {
    if !profile.pinned.is_empty() {
        notes.push("What was pinned is now on every page by itself.".into());
    }
    for page in profile.all_pages() {
        if !page.shows.is_empty() {
            notes.push("Of every slideshow, only the first slide is taken along.".into());
        }
        if !page.blocks.is_empty() {
            notes.push(
                "If blocks are left out. What they show when nothing else fits is taken along."
                    .into(),
            );
        }
        let mut slides = page.shows.iter().flat_map(|show| &show.slides);
        if slides.any(|slide| slide.picture.is_some()) {
            notes.push("Pictures behind the slides are left out.".into());
        }
    }
    let mut pages = Vec::new();
    for page in &profile.pages {
        let mut page = profile.as_shown(page, Grid::default(), |_| 0);
        for item in page.items_mut() {
            if !item.extras.is_empty() {
                notes.push(format!("Left out the added actions of {}.", item.action));
            }
            if item.menu.is_some() {
                notes.push(format!("Left out the menu of {}.", item.action));
            }
            if !item.size.is_one() {
                notes.push(format!("{} is now on one key only.", item.action));
            }
            item.size = KeySize::default();
            item.extras.clear();
            item.menu = None;
        }
        pages.push(page);
    }
    pages
}

/// One item for each dial. Widgets that are larger, elsewhere or without a dial do not fit.
pub fn dials<'a>(page: &'a Page, notes: &mut Vec<String>) -> BTreeMap<u8, &'a Item> {
    let mut dials: BTreeMap<u8, &Item> = page.dials.iter().map(|(at, item)| (*at, item)).collect();
    for widget in &page.strip {
        let action = &widget.item.action;
        let dial = widget.dials.iter().min().copied();
        let dial = dial.or_else(|| u8::try_from(widget.x / DIAL_WIDTH).ok());
        let Some(dial) = dial else {
            continue;
        };
        if dials.contains_key(&dial) && widget.dials.is_empty() {
            notes.push(format!(
                "Left out the widget {action}: its place belongs to a dial."
            ));
            continue;
        }
        if *widget != self::widget(dial, widget.item.clone()) {
            notes.push(format!(
                "The widget {action} now has one dial and a quarter of the strip."
            ));
        }
        dials.insert(dial, &widget.item);
    }
    dials
}
