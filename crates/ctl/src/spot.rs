// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Places such as `key3`, and what can be put there or taken away.

use std::collections::BTreeMap;
use std::collections::hash_map::RandomState;
use std::fmt;
use std::hash::{BuildHasher, Hasher};
use std::ops::Range;
use std::str::FromStr;

use usrdeck_core::action::Place;
use usrdeck_core::model::{DeckInfo, Item, Page, Widget};
use usrdeck_core::show::Show;
use usrdeck_core::span::{Grid, KeySize, WHOLE};

/// Narrower widgets could not be read, and the window does not make them either.
pub const MIN_WIDTH: u32 = 40;

/// Keys and dials count from 0 in here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Spot {
    Key(u8),
    Dial(u8),
    /// Pixels from the left.
    Strip(u32),
    /// Behind the whole strip.
    Background,
    Id(String),
}

impl FromStr for Spot {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let digits = |name| {
            let digits = text.strip_prefix(name)?;
            let is_number = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
            is_number.then_some(digits)
        };
        let from_one = |digits: &str| {
            let number = digits.parse::<u8>().ok();
            let number = number.and_then(|number| number.checked_sub(1));
            number.ok_or_else(|| format!("{text} does not exist, they count from 1"))
        };
        if let Some(digits) = digits("key") {
            from_one(digits).map(Self::Key)
        } else if let Some(digits) = digits("dial") {
            from_one(digits).map(Self::Dial)
        } else if let Some(digits) = digits("strip") {
            let x = digits.parse().map(Self::Strip);
            x.map_err(|_| format!("{text} is outside of the strip"))
        } else if text == "background" {
            Ok(Self::Background)
        } else if ["", "key", "dial", "strip"].contains(&text) {
            Err("use a place such as key3, dial2 or strip200, or an id".into())
        } else {
            Ok(Self::Id(text.into()))
        }
    }
}

impl fmt::Display for Spot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Key(key) => write!(f, "key{}", u32::from(*key) + 1),
            Self::Dial(dial) => write!(f, "dial{}", u32::from(*dial) + 1),
            Self::Strip(x) => write!(f, "strip{x}"),
            Self::Background => f.write_str("background"),
            Self::Id(id) => f.write_str(id),
        }
    }
}

impl Spot {
    /// None for an id, which can be anywhere.
    pub fn kind(&self) -> Option<Place> {
        match self {
            Self::Key(_) => Some(Place::Key),
            Self::Dial(_) => Some(Place::Dial),
            Self::Strip(_) | Self::Background => Some(Place::Strip),
            Self::Id(_) => None,
        }
    }
}

/// What the deck has, with a Stream Deck + when nobody knows of any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shape {
    pub name: String,
    pub keys: u8,
    pub dials: u8,
    /// The width of the strip, 0 when there is none.
    pub strip: u32,
    /// The keys with a picture.
    pub grid: Grid,
}

impl Shape {
    pub fn of(deck: Option<&DeckInfo>) -> Self {
        deck.map_or_else(
            || Self {
                name: "a Stream Deck +".into(),
                keys: 8,
                dials: 4,
                strip: 800,
                grid: Grid {
                    columns: 4,
                    rows: 2,
                },
            },
            |deck| Self {
                name: deck.name.clone(),
                keys: deck.keys(),
                dials: deck.dials,
                strip: deck.strip.map_or(0, |(width, _)| width),
                grid: deck.grid(),
            },
        )
    }

    /// The dials whose middle is below this part of the strip.
    pub fn dials_below(&self, x: u32, width: u32) -> Vec<u8> {
        let each = self.strip / u32::from(self.dials.max(1));
        let part = x..x.saturating_add(width);
        let is_below = |dial: &u8| part.contains(&(u32::from(*dial) * each + each / 2));
        (0..self.dials)
            .filter(|dial| each > 0 && is_below(dial))
            .collect()
    }
}

/// An item that was taken from its place. The width is only there when it was on the strip.
#[derive(Clone, Debug, PartialEq)]
pub struct Taken {
    pub item: Item,
    pub width: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    Exactly(u32),
    /// Narrower is fine too when there is less room.
    About(u32),
}

/// Something that has some of the places of a page: a slideshow, or conditions.
#[derive(Default)]
struct Owner {
    /// What to say to somebody who wants such a place.
    why: String,
    keys: Vec<u8>,
    range: Range<u32>,
    dial: Option<u8>,
    background: bool,
}

/// The places of a page, or those that a slide of a slideshow has.
pub struct Board<'a> {
    keys: &'a mut BTreeMap<u8, Item>,
    /// A slide has none of its own.
    dials: Option<&'a mut BTreeMap<u8, Item>>,
    strip: &'a mut Vec<Widget>,
    /// A slide has none either.
    background: Option<&'a mut Option<Item>>,
    shape: &'a Shape,
    /// None: all of the deck.
    own_keys: Option<Vec<u8>>,
    range: Range<u32>,
    taken: Vec<Owner>,
}

const IN_BLOCK: &str = "depends on conditions, see `condition show`. What it shows is changed in \
                        the window of usrdeck";

pub fn name_of(show: &Show) -> &str {
    if show.name.is_empty() {
        &show.id
    } else {
        &show.name
    }
}

fn stretch(show: &Show) -> Range<u32> {
    show.strip.map_or(0..0, |strip| strip.range())
}

pub fn range_of(widget: &Widget) -> Range<u32> {
    widget.x..widget.x.saturating_add(widget.width)
}

impl<'a> Board<'a> {
    pub fn of_page(page: &'a mut Page, shape: &'a Shape) -> Self {
        let shows = page.shows.iter().map(|show| Owner {
            why: format!(
                "belongs to the slideshow {}, use --slideshow and --slide for it",
                name_of(show)
            ),
            keys: show.keys.clone(),
            range: stretch(show),
            ..Owner::default()
        });
        let blocks = page.blocks.iter().map(|block| Owner {
            why: IN_BLOCK.into(),
            keys: block.keys.clone(),
            range: block.strip.map_or(0..0, |strip| strip.range()),
            dial: block.dial,
            background: block.background,
        });
        Self {
            taken: shows.chain(blocks).collect(),
            keys: &mut page.keys,
            dials: Some(&mut page.dials),
            strip: &mut page.strip,
            background: Some(&mut page.strip_background),
            shape,
            own_keys: None,
            range: 0..shape.strip,
        }
    }

    pub fn of_slide(show: &'a mut Show, slide: usize, shape: &'a Shape) -> Result<Self, String> {
        let problem = format!("{} has {} slides", name_of(show), show.slides.len());
        let (range, keys) = (stretch(show), show.keys.clone());
        let slide = show.slides.get_mut(slide).ok_or(problem)?;
        Ok(Self {
            keys: &mut slide.keys,
            dials: None,
            strip: &mut slide.strip,
            background: None,
            shape,
            own_keys: Some(keys),
            range,
            taken: Vec::new(),
        })
    }

    /// Whether a place exists here and can have an item.
    fn check(&self, spot: &Spot) -> Result<(), String> {
        let shape = self.shape;
        let how_many = |count: u8, what: &str| match count {
            0 => format!("{} has no {what}s", shape.name),
            1 => format!("{} has only 1 {what}", shape.name),
            count => format!("{} has only {count} {what}s", shape.name),
        };
        let mut taken = self.taken.iter();
        let owner = match spot {
            Spot::Key(key) => {
                if *key >= shape.keys {
                    return Err(how_many(shape.keys, "key"));
                }
                if self.own_keys.as_ref().is_some_and(|own| !own.contains(key)) {
                    return Err(format!("{spot} is not in the slideshow"));
                }
                taken.find(|owner| owner.keys.contains(key))
            }
            Spot::Dial(_) if self.dials.is_none() => {
                return Err(
                    "a slide has only keys and widgets. A widget on it can have \
                            dials, see `item resize --dials`"
                        .into(),
                );
            }
            Spot::Dial(dial) if *dial >= shape.dials => {
                return Err(how_many(shape.dials, "dial"));
            }
            Spot::Background if self.background.is_none() => {
                return Err("a slide has no background, use slide picture for it".into());
            }
            Spot::Strip(_) | Spot::Background if shape.strip == 0 => {
                return Err(format!("{} has no touch strip", shape.name));
            }
            Spot::Strip(x) => {
                if !self.range.contains(x) {
                    return Err(if self.own_keys.is_some() {
                        format!("{spot} is not in the slideshow")
                    } else {
                        format!("the strip is only {} pixels wide", shape.strip)
                    });
                }
                taken.find(|owner| owner.range.contains(x))
            }
            Spot::Dial(dial) => taken.find(|owner| owner.dial == Some(*dial)),
            Spot::Background => taken.find(|owner| owner.background),
            Spot::Id(_) => None,
        };
        owner.map_or(Ok(()), |owner| Err(format!("{spot} {}", owner.why)))
    }

    fn widget(&self, x: u32) -> Option<usize> {
        let mut widgets = self.strip.iter();
        widgets.position(|widget| range_of(widget).contains(&x))
    }

    pub fn is_empty(&self, spot: &Spot) -> bool {
        match spot {
            Spot::Key(key) => !self.keys.contains_key(key),
            Spot::Dial(dial) => !self
                .dials
                .as_ref()
                .is_some_and(|all| all.contains_key(dial)),
            Spot::Strip(x) => self.widget(*x).is_none(),
            Spot::Background => self.background.as_ref().is_none_or(|item| item.is_none()),
            Spot::Id(_) => true,
        }
    }

    pub fn find(&mut self, spot: &Spot) -> Result<&mut Item, String> {
        self.check(spot)?;
        let item = match spot {
            Spot::Key(key) => self.keys.get_mut(key),
            Spot::Dial(dial) => self.dials.as_mut().and_then(|dials| dials.get_mut(dial)),
            Spot::Strip(x) => self.widget(*x).map(|ix| &mut self.strip[ix].item),
            Spot::Background => self.background.as_mut().and_then(|item| item.as_mut()),
            Spot::Id(_) => None,
        };
        item.ok_or_else(|| format!("there is nothing on {spot}"))
    }

    pub fn find_widget(&mut self, spot: &Spot) -> Result<&mut Widget, String> {
        self.check(spot)?;
        let Spot::Strip(x) = spot else {
            return Err(format!("{spot} is not on the touch strip"));
        };
        let widget = self.widget(*x).map(|ix| &mut self.strip[ix]);
        widget.ok_or_else(|| format!("there is nothing on {spot}"))
    }

    pub fn take(&mut self, spot: &Spot) -> Result<Taken, String> {
        self.check(spot)?;
        let taken = match spot {
            Spot::Key(key) => self.keys.remove(key).map(|item| (item, None)),
            Spot::Dial(dial) => {
                let dials = self.dials.as_mut();
                let item = dials.and_then(|dials| dials.remove(dial));
                item.map(|item| (item, None))
            }
            Spot::Strip(x) => self.widget(*x).map(|ix| {
                let widget = self.strip.remove(ix);
                (widget.item, Some(widget.width))
            }),
            Spot::Background => {
                let item = self.background.as_mut().and_then(|item| item.take());
                item.map(|item| (item, None))
            }
            Spot::Id(_) => None,
        };
        let (item, width) = taken.ok_or_else(|| format!("there is nothing on {spot}"))?;
        Ok(Taken { item, width })
    }

    /// Puts an item on a free place.
    pub fn put(&mut self, spot: &Spot, item: Item, width: Width) -> Result<(), String> {
        self.check(spot)?;
        match spot {
            Spot::Key(key) => {
                self.keys.insert(*key, item);
            }
            Spot::Dial(dial) => {
                // The widget would win, and the new item would do nothing.
                for widget in self.strip.iter_mut() {
                    widget.dials.retain(|linked| linked != dial);
                }
                if let Some(dials) = &mut self.dials {
                    dials.insert(*dial, item);
                }
            }
            Spot::Strip(x) => {
                let width = match width {
                    Width::Exactly(width) => width,
                    Width::About(width) => width.min(self.room(*x, None)).max(MIN_WIDTH),
                };
                self.fits(*x, width, None)?;
                let mut dials = self.shape.dials_below(*x, width);
                dials.retain(|dial| !self.is_dial_taken(*dial));
                self.strip.push(Widget {
                    x: *x,
                    width,
                    dials,
                    item,
                });
                self.sort();
            }
            Spot::Background => {
                if let Some(background) = &mut self.background {
                    **background = Some(item);
                }
            }
            Spot::Id(id) => return Err(no_item(id)),
        }
        Ok(())
    }

    fn sort(&mut self) {
        self.strip.sort_by_key(|widget| widget.x);
    }

    fn is_dial_taken(&self, dial: u8) -> bool {
        let own = self.dials.as_ref();
        own.is_some_and(|dials| dials.contains_key(&dial))
            || self.strip.iter().any(|widget| widget.dials.contains(&dial))
    }

    /// Free pixels to the right of a place.
    fn room(&self, x: u32, except: Option<&str>) -> u32 {
        let others = self.strip.iter();
        let others = others.filter(|widget| Some(widget.item.id.as_str()) != except);
        let blocks = self.taken.iter().map(|owner| owner.range.clone());
        let taken = others.map(range_of).chain(blocks);
        let starts = taken.filter(|range| range.end > x).map(|range| range.start);
        let end = starts
            .min()
            .map_or(self.range.end, |start| start.min(self.range.end));
        end.saturating_sub(x)
    }

    fn fits(&self, x: u32, width: u32, except: Option<&str>) -> Result<(), String> {
        if width < MIN_WIDTH {
            return Err(format!("a widget needs at least {MIN_WIDTH} pixels"));
        }
        let room = self.room(x, except);
        if x < self.range.start || width > room {
            return Err(format!("at strip{x} there is room for only {room} pixels"));
        }
        Ok(())
    }

    /// Changes the place and size of a widget. Dials that it had only because they are below it
    /// follow.
    pub fn resize(
        &mut self,
        spot: &Spot,
        x: Option<u32>,
        width: Option<u32>,
    ) -> Result<(), String> {
        let old = self.find_widget(spot)?.clone();
        let (x, width) = (x.unwrap_or(old.x), width.unwrap_or(old.width));
        self.fits(x, width, Some(&old.item.id))?;
        let mut dials = old.dials.clone();
        dials.sort_unstable();
        if dials == self.shape.dials_below(old.x, old.width) {
            dials = self.shape.dials_below(x, width);
            dials.retain(|dial| old.dials.contains(dial) || !self.is_dial_taken(*dial));
        }
        let widget = self.find_widget(spot)?;
        (widget.x, widget.width, widget.dials) = (x, width, dials);
        self.sort();
        Ok(())
    }

    /// How many keys the item on a key covers. They have to be there and free.
    pub fn cover(&mut self, spot: &Spot, size: KeySize) -> Result<(), String> {
        let id = self.find(spot)?.id.clone();
        let Spot::Key(first) = spot else {
            return Err("only an item on a key covers several keys".into());
        };
        let grid = self.shape.grid;
        let place = |key: u8| (key % grid.columns.max(1), key / grid.columns.max(1));
        let (x, y) = place(*first);
        let room = KeySize {
            columns: grid.columns.saturating_sub(x).max(1),
            rows: grid.rows.saturating_sub(y).max(1),
        };
        let too_many = |wanted: u8, room: u8| wanted != WHOLE && wanted > room;
        if too_many(size.columns, room.columns) {
            let count = room.columns;
            return Err(format!(
                "the row ends {count} keys from {spot} on, counting it"
            ));
        }
        if too_many(size.rows, room.rows) {
            return Err(format!(
                "{spot} has only {} rows from there down",
                room.rows
            ));
        }
        let keys = grid.keys(*first, size);
        for key in keys.into_iter().filter(|key| key != first) {
            let other = Spot::Key(key);
            self.check(&other)?;
            if self.keys.contains_key(&key) {
                return Err(format!("there is something on {other}, move it away first"));
            }
            let covers = |(at, item): (&u8, &Item)| {
                item.id != id && grid.keys(*at, item.size).contains(&key)
            };
            if self.keys.iter().any(covers) {
                return Err(format!("another item covers {other} already"));
            }
        }
        self.find(spot)?.size = size;
        Ok(())
    }

    /// A dial belongs to one widget only.
    pub fn link(&mut self, spot: &Spot, dials: &[u8]) -> Result<(), String> {
        if let Some(dial) = dials.iter().find(|dial| **dial >= self.shape.dials) {
            let (number, Shape { name, dials, .. }) = (u32::from(*dial) + 1, self.shape);
            return Err(format!("there is no dial {number}, {name} has {dials}"));
        }
        self.find_widget(spot)?;
        for widget in self.strip.iter_mut() {
            widget.dials.retain(|dial| !dials.contains(dial));
        }
        self.find_widget(spot)?.dials = dials.into();
        Ok(())
    }
}

pub fn no_item(id: &str) -> String {
    format!("there is no item {id}. Places are written like key3, dial2 or strip200")
}

pub fn new_id() -> String {
    // Every `RandomState` has random keys, which is enough for names that must not repeat.
    let random = || RandomState::new().build_hasher().finish();
    format!("{:016x}", random() ^ random().rotate_left(17))
}

/// New ids for an item, its extras and its menu buttons.
pub fn renew(item: &mut Item) {
    item.id = new_id();
    for part in item.parts_mut() {
        part.id = new_id();
    }
}

#[cfg(test)]
pub mod tests {
    use serde_json::Value;
    use usrdeck_core::model::Look;
    use usrdeck_core::show::{Slide, Stretch};

    use super::*;

    pub fn item(id: &str) -> Item {
        Item {
            id: id.into(),
            action: "test/one".into(),
            settings: Value::Null,
            look: Look::default(),
            extras: Vec::new(),
            menu: None,
            links: Vec::new(),
            size: usrdeck_core::span::KeySize::default(),
        }
    }

    fn page() -> Page {
        Page {
            keys: [(0, item("a"))].into(),
            shows: vec![Show {
                id: "show".into(),
                keys: vec![7],
                strip: Some(Stretch { x: 600, width: 200 }),
                slides: vec![Slide::default()],
                ..Show::default()
            }],
            ..Page::default()
        }
    }

    #[test]
    fn reads_places() {
        assert_eq!("key1".parse(), Ok(Spot::Key(0)));
        assert_eq!("dial4".parse(), Ok(Spot::Dial(3)));
        assert_eq!("strip0".parse(), Ok(Spot::Strip(0)));
        assert_eq!("background".parse(), Ok(Spot::Background));
        assert_eq!("key-x".parse(), Ok(Spot::Id("key-x".into())));
        for wrong in ["key0", "key", "", "key999", "strip99999999999"] {
            assert!(wrong.parse::<Spot>().is_err(), "{wrong}");
        }
        assert_eq!(Spot::Key(0).to_string(), "key1");
    }

    #[test]
    fn widgets_get_the_room_that_there_is() {
        let (mut page, shape) = (page(), Shape::of(None));
        let mut board = Board::of_page(&mut page, &shape);
        let put =
            |board: &mut Board, x, width| board.put(&Spot::Strip(x), item(&format!("w{x}")), width);
        put(&mut board, 400, Width::About(400)).unwrap();
        assert_eq!(board.strip[0].width, 200, "the slideshow starts at 600");
        assert_eq!(board.strip[0].dials, [2]);
        let error = put(&mut board, 100, Width::Exactly(301)).unwrap_err();
        assert!(error.contains("300 pixels"), "{error}");
        put(&mut board, 100, Width::Exactly(300)).unwrap();
        assert_eq!(board.strip[0].dials, [0, 1]);
        for x in [390, 700, 800] {
            assert!(put(&mut board, x, Width::About(50)).is_err(), "{x}");
        }

        board.resize(&Spot::Strip(150), Some(0), Some(400)).unwrap();
        assert_eq!(board.strip[0].dials, [0, 1]);
        board.link(&Spot::Strip(0), &[2]).unwrap();
        assert!(board.strip[1].dials.is_empty());
        let dial = Spot::Dial(2);
        board.put(&dial, item("d"), Width::About(0)).unwrap();
        assert!(board.strip[0].dials.is_empty());
        assert!(board.link(&Spot::Strip(0), &[4]).is_err());
    }

    #[test]
    fn an_item_covers_only_free_keys() {
        let (mut page, shape) = (page(), Shape::of(None));
        page.keys.insert(2, item("b"));
        page.keys.insert(4, item("c"));
        let mut board = Board::of_page(&mut page, &shape);
        let size = |columns, rows| KeySize { columns, rows };
        let mut cover = |key, columns, rows| board.cover(&Spot::Key(key), size(columns, rows));
        assert_eq!(cover(0, 2, 1), Ok(()));
        assert!(cover(0, 3, 1).unwrap_err().contains("something on key3"));
        assert!(cover(0, 5, 1).unwrap_err().contains("ends 4 keys"));
        assert!(cover(0, 1, 3).unwrap_err().contains("only 2 rows"));
        assert!(cover(1, 1, 1).unwrap_err().contains("nothing on key2"));
        assert_eq!(cover(2, WHOLE, 1), Ok(()));
        // The last key belongs to a slideshow.
        assert!(cover(4, WHOLE, 1).unwrap_err().contains("slideshow show"));
        assert_eq!(cover(4, 3, 1), Ok(()));
        assert!(cover(0, 2, 2).is_err());
        assert_eq!(page.keys[&0].size, size(2, 1));
    }

    #[test]
    fn slideshows_keep_their_places() {
        let (mut page, shape) = (page(), Shape::of(None));
        let mut board = Board::of_page(&mut page, &shape);
        let error = board.find(&Spot::Key(7)).unwrap_err();
        assert!(error.contains("slideshow show"), "{error}");
        assert!(board.find(&Spot::Key(8)).is_err());
        let mut slide = Board::of_slide(&mut page.shows[0], 0, &shape).unwrap();
        let about = Width::About(800);
        slide.put(&Spot::Key(7), item("b"), about).unwrap();
        assert!(slide.put(&Spot::Key(1), item("c"), about).is_err());
        assert!(slide.put(&Spot::Dial(1), item("c"), about).is_err());
        slide.put(&Spot::Strip(600), item("c"), about).unwrap();
        assert_eq!(slide.strip[0].width, 200);
        assert!(Board::of_slide(&mut page.shows[0], 1, &shape).is_err());
    }
}
