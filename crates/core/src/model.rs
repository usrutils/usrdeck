// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Profiles, as they are saved in `profiles/<id>.json`.

use std::collections::BTreeMap;

use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::block::{Block, Branch};
use crate::effect::Effect;
use crate::show::{Show, Slide};
use crate::span::KeySize;

/// The format of the profile files. Goes up when old files need a conversion.
pub const FORMAT: u32 = 5;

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
    /// Keys without a screen that light up in one color, as on the Neo. They are `Page::keys` too
    /// and come after the others.
    #[serde(default)]
    pub touch_keys: u8,
    /// Width and height of the strip. The one of the Neo is only for showing.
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
    /// Shown on every page where the page itself has nothing. Its id and name do not matter.
    #[serde(default, skip_serializing_if = "Page::is_empty")]
    pub pinned: Page,
    /// How the soundboards in it were made. The items on the pages are what counts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub soundboards: Vec<crate::soundboard::Made>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Page {
    pub id: String,
    pub name: String,
    /// The id of the page that this one is a folder on. None: it is outside of all folders.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// By position, from the top left.
    #[serde(deserialize_with = "by_number")]
    pub keys: BTreeMap<u8, Item>,
    /// Dials that have no widget on the strip.
    #[serde(deserialize_with = "by_number")]
    pub dials: BTreeMap<u8, Item>,
    /// Widgets on the touch strip. They do not overlap.
    pub strip: Vec<Widget>,
    /// Lies behind the whole touch strip. Its provider gets it as a widget of the full size, but it
    /// has no input. It shows through widgets without a `Look::background`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strip_background: Option<Item>,
    /// Spaces that change by themselves or by hand.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shows: Vec<Show>,
    /// Spaces that show something else when something is so.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<Block>,
}

/// JSON has only text as keys. Inside of the socket messages, serde does not turn it into numbers
/// by itself.
pub(crate) fn by_number<'de, D, T>(source: D) -> Result<BTreeMap<u8, T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    let items = BTreeMap::<String, T>::deserialize(source)?;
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
    /// Other actions that a dial or the strip starts instead of this one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extras: Vec<Extra>,
    /// Two buttons that come up over a widget when somebody holds a finger on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub menu: Option<Menu>,
    /// Where else it gets its input from, if nothing is there. An item on a key can have a dial,
    /// and a widget can have a key. Others are ignored.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Link>,
    /// On a key: how many keys it wants to cover, see `Page::spread`. Elsewhere it is ignored.
    #[serde(default, skip_serializing_if = "KeySize::is_one")]
    pub size: KeySize,
}

/// Something that controls an item in another place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Link {
    /// Does the same as pressing a dial of the widget.
    Key(u8),
    /// Its turns and presses. The item gets them as if it was on that dial, with its extras.
    Dial(u8),
}

/// The left and the right button. The one in the middle closes the menu. A widget with a menu gets
/// no long taps. The buttons start an action like the press of a dial, and their look has the
/// icon and the title.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Menu {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left: Option<Box<Item>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub right: Option<Box<Item>>,
}

impl Menu {
    pub fn items(&self) -> impl Iterator<Item = &Item> {
        self.left.iter().chain(&self.right).map(AsRef::as_ref)
    }

    pub fn items_mut(&mut self) -> impl Iterator<Item = &mut Item> {
        let buttons = self.left.iter_mut().chain(&mut self.right);
        buttons.map(AsMut::as_mut)
    }
}

/// What somebody does with a dial or a widget. A key has only `PressTwice`, unless a dial is linked
/// to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Gesture {
    /// The dial is pressed.
    Press,
    /// The key or the dial is pressed twice, or two short taps are on the widget. Only where
    /// something wants this, a single one waits for a while, see `ActionInfo::presses_twice`.
    PressTwice,
    /// The dial is turned.
    Turn,
    /// The dial is turned while it is held down. Without actions for this, see
    /// `ActionInfo::turns_pressed`, it is a `Turn`.
    TurnPressed,
    /// A tap on the widget, short or long.
    Tap,
    Swipe,
}

/// An action without a picture. It gets every gesture as if it was on a dial: a tap is a press,
/// and a swipe is a turn by one step, where left is clockwise, like going forward.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Extra {
    pub when: Gesture,
    #[serde(flatten)]
    pub item: Item,
}

/// What the user changed about the picture. Empty fields leave it to the action.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub title: Option<String>,
    /// `pack:name`, such as `ph-bold:play`, or the path of a picture.
    pub icon: Option<String>,
    /// `#rrggbb`, or `accent`
    pub color: Option<String>,
    /// Only of icons, which have `color` without it. Those with colors of their own keep them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_color: Option<String>,
    pub background: Option<String>,
    /// Takes the place of the color `accent` in the drawing. Without it the one of the settings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    /// The family of the font. Without it the one of the deck, and then the one of the settings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    /// When somebody presses, turns or touches it. Without it the one of the settings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effect: Option<Effect>,
    pub hide_title: bool,
}

impl Look {
    /// Whether everything is left to the action.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

impl DeckInfo {
    /// All keys, with the touch keys at the end.
    pub fn keys(&self) -> u8 {
        self.columns
            .saturating_mul(self.rows)
            .saturating_add(self.touch_keys)
    }

    /// Whether an item can take the whole strip for itself. The one of the Neo only shows
    /// something.
    pub fn can_have_panel(&self) -> bool {
        self.strip.is_some() && self.dials > 0
    }
}

impl Item {
    /// What a gesture starts. Nothing: the item itself gets it.
    pub fn extras_for(&self, gesture: Gesture) -> impl Iterator<Item = &Item> {
        let extras = self.extras.iter();
        extras
            .filter(move |extra| extra.when == gesture)
            .map(|extra| &extra.item)
    }

    /// This one, its extras and the buttons of its menu.
    pub fn with_extras(&self) -> impl Iterator<Item = &Item> {
        std::iter::once(self).chain(self.parts())
    }

    /// The extras and the buttons of the menu.
    pub fn parts(&self) -> impl Iterator<Item = &Item> {
        let extras = self.extras.iter().map(|extra| &extra.item);
        extras.chain(self.menu.iter().flat_map(Menu::items))
    }

    pub fn parts_mut(&mut self) -> impl Iterator<Item = &mut Item> {
        let extras = self.extras.iter_mut().map(|extra| &mut extra.item);
        extras.chain(self.menu.iter_mut().flat_map(Menu::items_mut))
    }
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

    /// The items that want the input of this key or dial, in the order of their places. The first
    /// one gets it, but only when nothing on the page has the key or dial itself.
    pub fn linked(&self, link: Link) -> impl Iterator<Item = &Item> {
        let (keys, strip) = match link {
            Link::Dial(_) => (Some(self.keys.values()), None),
            Link::Key(_) => (None, Some(&self.strip)),
        };
        let mut strip: Vec<&Widget> = strip.into_iter().flatten().collect();
        strip.sort_by_key(|widget| widget.x);
        let widgets = strip.into_iter().map(|widget| &widget.item);
        let items = keys.into_iter().flatten().chain(widgets);
        items.filter(move |item| item.links.contains(&link))
    }

    /// The widget at a place on the strip.
    pub fn widget_at(&self, x: u32) -> Option<&Widget> {
        self.strip
            .iter()
            .find(|widget| (widget.x..widget.x.saturating_add(widget.width)).contains(&x))
    }

    /// Whether a widget, slideshow or block fits there. `except` is the one that is being moved.
    pub fn is_free(&self, x: u32, width: u32, except: Option<&str>) -> bool {
        let end = x.saturating_add(width);
        width > 0
            && !self.is_shown_on(x, width, except)
            && self
                .blocks
                .iter()
                .all(|block| Some(block.id.as_str()) == except || !block.overlaps(x, width))
            && self.strip.iter().all(|other| {
                Some(other.item.id.as_str()) == except
                    || end <= other.x
                    || other.x.saturating_add(other.width) <= x
            })
    }

    /// Everything on the page, behind its strip and in its slideshows and blocks, without the
    /// extras.
    pub fn items(&self) -> impl Iterator<Item = &Item> {
        let widgets = self.strip.iter().map(|widget| &widget.item);
        let slides = self.shows.iter().flat_map(|show| &show.slides);
        let branches = self.blocks.iter().flat_map(|block| &block.branches);
        self.keys
            .values()
            .chain(self.dials.values())
            .chain(widgets)
            .chain(&self.strip_background)
            .chain(slides.flat_map(Slide::items))
            .chain(branches.flat_map(Branch::items))
    }

    pub fn items_mut(&mut self) -> impl Iterator<Item = &mut Item> {
        let widgets = self.strip.iter_mut().map(|widget| &mut widget.item);
        let slides = self.shows.iter_mut().flat_map(|show| &mut show.slides);
        let blocks = self.blocks.iter_mut();
        let branches = blocks.flat_map(|block| &mut block.branches);
        self.keys
            .values_mut()
            .chain(self.dials.values_mut())
            .chain(widgets)
            .chain(&mut self.strip_background)
            .chain(slides.flat_map(Slide::items_mut))
            .chain(branches.flat_map(Branch::items_mut))
    }

    /// Finds an item, an extra or a button of a menu.
    pub fn find(&self, id: &str) -> Option<&Item> {
        let mut items = self.items().flat_map(Item::with_extras);
        items.find(|item| item.id == id)
    }

    pub fn find_mut(&mut self, id: &str) -> Option<&mut Item> {
        for item in self.items_mut() {
            if item.id == id {
                return Some(item);
            }
            if let Some(part) = item.parts_mut().find(|part| part.id == id) {
                return Some(part);
            }
        }
        None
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
            extras: Vec::new(),
            menu: None,
            links: Vec::new(),
            size: crate::span::KeySize::default(),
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
    fn extras_are_saved_and_found() {
        let mut page = page();
        page.strip[0].item.extras.push(Extra {
            when: Gesture::Turn,
            item: item("extra"),
        });
        page.strip[0].item.menu = Some(Menu {
            left: None,
            right: Some(Box::new(item("button"))),
        });
        let text = serde_json::to_string(&page).unwrap();
        assert!(text.contains(r#""when":"turn""#), "{text}");
        let mut again: Page = serde_json::from_str(&text).unwrap();
        assert_eq!(again, page);
        again.find_mut("extra").unwrap().action = "test/new".into();
        assert_eq!(again.find("extra").unwrap().action, "test/new");
        assert_eq!(again.find_mut("button").unwrap().id, "button");
        assert_eq!(again.strip[0].item.extras_for(Gesture::Press).count(), 0);
        assert_eq!(again.items().count(), 3);
    }

    #[test]
    fn links_are_saved_and_found_in_order() {
        let mut page = page();
        page.strip[0].item.links = vec![Link::Key(4)];
        page.strip.insert(
            0,
            Widget {
                x: 700,
                ..page.strip[0].clone()
            },
        );
        for (key, dial) in [(5, 2), (3, 2), (1, 1)] {
            let mut item = item(&format!("key-{key}"));
            item.links = vec![Link::Dial(dial)];
            page.keys.insert(key, item);
        }
        let ids = |link| -> Vec<&str> { page.linked(link).map(|item| &item.id[..]).collect() };
        assert_eq!(ids(Link::Dial(2)), ["key-3", "key-5"]);
        assert_eq!(ids(Link::Key(4)).len(), 2);
        assert_eq!(page.linked(Link::Key(4)).count(), 2);
        assert!(ids(Link::Dial(4)).is_empty());
        let text = serde_json::to_string(&page).unwrap();
        assert!(text.contains(r#""links":[{"dial":2}]"#), "{text}");
        assert_eq!(serde_json::from_str::<Page>(&text).unwrap(), page);
        assert!(!serde_json::to_string(&item("a")).unwrap().contains("links"));
    }

    #[test]
    fn a_page_survives_saving() {
        let text = serde_json::to_string(&page()).unwrap();
        assert_eq!(serde_json::from_str::<Page>(&text).unwrap(), page());
    }
}
