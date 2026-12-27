// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Profiles, as they are saved in `profiles/<id>.json`.

use std::collections::BTreeMap;

use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// The format of the profile files. Goes up when old files need a conversion.
pub const FORMAT: u32 = 1;

/// What a deck has. Sizes are in pixels.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeckInfo {
    /// The serial number.
    pub id: String,
    pub name: String,
    pub columns: u8,
    pub rows: u8,
    pub key_size: u32,
    pub dials: u8,
    /// Width and height of the touch strip.
    pub strip: Option<(u32, u32)>,
    pub simulated: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub format: u32,
    pub id: String,
    pub name: String,
    /// Never empty.
    pub pages: Vec<Page>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Page {
    pub id: String,
    pub name: String,
    /// By position, from the top left.
    #[serde(deserialize_with = "by_number")]
    pub keys: BTreeMap<u8, Item>,
    /// Dials that have no widget on the strip.
    #[serde(deserialize_with = "by_number")]
    pub dials: BTreeMap<u8, Item>,
    /// Widgets on the touch strip. They do not overlap.
    pub strip: Vec<Widget>,
}

/// JSON has only text as keys. Inside of the socket messages, serde does not turn it into numbers
/// by itself.
fn by_number<'de, D: Deserializer<'de>>(source: D) -> Result<BTreeMap<u8, Item>, D::Error> {
    let items = BTreeMap::<String, Item>::deserialize(source)?;
    let items = items.into_iter().map(|(number, item)| {
        let number = number.parse().map_err(D::Error::custom)?;
        Ok((number, item))
    });
    items.collect()
}

/// Something on the touch strip, at any place and in any width.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Widget {
    pub x: u32,
    pub width: u32,
    /// These dials belong to the widget. It wins over `Page::dials`.
    #[serde(default)]
    pub dials: Vec<u8>,
    #[serde(flatten)]
    pub item: Item,
}

/// An action that somebody put on a key, a dial or the strip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    /// Unique in all profiles.
    pub id: String,
    /// `provider/action`, such as `builtin/clock`.
    pub action: String,
    #[serde(default)]
    pub settings: Value,
    #[serde(default)]
    pub look: Look,
}

/// What the user changed about the picture. Empty fields leave it to the action.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub title: Option<String>,
    /// `pack:name`, such as `ph-bold:play`, or the path of a picture.
    pub icon: Option<String>,
    /// `#rrggbb`
    pub color: Option<String>,
    pub background: Option<String>,
    pub hide_title: bool,
}

impl Page {
    /// The item that gets the turns and presses of a dial.
    pub fn dial(&self, dial: u8) -> Option<&Item> {
        let widget = self
            .strip
            .iter()
            .find(|widget| widget.dials.contains(&dial));
        widget
            .map(|widget| &widget.item)
            .or_else(|| self.dials.get(&dial))
    }

    /// The widget at a place on the strip.
    pub fn widget_at(&self, x: u32) -> Option<&Widget> {
        self.strip
            .iter()
            .find(|widget| (widget.x..widget.x.saturating_add(widget.width)).contains(&x))
    }

    /// Whether a widget fits there. `except` is the one that is being moved.
    pub fn is_free(&self, x: u32, width: u32, except: Option<&str>) -> bool {
        let end = x.saturating_add(width);
        width > 0
            && self.strip.iter().all(|other| {
                Some(other.item.id.as_str()) == except
                    || end <= other.x
                    || other.x.saturating_add(other.width) <= x
            })
    }

    pub fn items(&self) -> impl Iterator<Item = &Item> {
        let widgets = self.strip.iter().map(|widget| &widget.item);
        self.keys.values().chain(self.dials.values()).chain(widgets)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str) -> Item {
        Item {
            id: id.into(),
            action: "builtin/clock".into(),
            settings: Value::Null,
            look: Look::default(),
        }
    }

    fn page() -> Page {
        Page {
            dials: [(0, item("dial-0")), (3, item("dial-3"))].into(),
            strip: vec![Widget {
                x: 200,
                width: 600,
                dials: vec![1, 3],
                item: item("wide"),
            }],
            ..Page::default()
        }
    }

    #[test]
    fn a_widget_wins_over_a_dial() {
        let page = page();
        assert_eq!(page.dial(0).unwrap().id, "dial-0");
        assert_eq!(page.dial(3).unwrap().id, "wide");
        assert!(page.dial(2).is_none());
    }

    #[test]
    fn widgets_do_not_overlap() {
        let page = page();
        assert!(page.is_free(0, 200, None));
        assert!(!page.is_free(0, 201, None));
        assert!(page.is_free(0, 800, Some("wide")));
        assert!(page.widget_at(199).is_none());
        assert_eq!(page.widget_at(799).unwrap().item.id, "wide");
        assert!(page.widget_at(800).is_none());
    }

    #[test]
    fn a_page_survives_saving() {
        let text = serde_json::to_string(&page()).unwrap();
        assert_eq!(serde_json::from_str::<Page>(&text).unwrap(), page());
    }
}
