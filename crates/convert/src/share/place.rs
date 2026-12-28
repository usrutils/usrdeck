// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Puts something that was shared on a page.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::mem::take;
use std::ops::Range;

use usrdeck_core::action::Place;
use usrdeck_core::block::Block;
use usrdeck_core::model::{DeckInfo, Item, Link, Page, Profile, Widget};

use super::{Area, At, Grid, Inside, Known, Limits, Shared, Spot, page_of};
use crate::{each_item, known, new_id};

/// Narrower widgets could not be read.
const NARROWEST: u32 = 40;

#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    /// The changed profile. It is not saved.
    pub profile: Profile,
    /// Where the new things are.
    pub spots: Vec<Spot>,
    /// What is different now, for people.
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Something is there. With `replace` it goes away.
    Taken(Vec<Spot>),
    /// It cannot be there, for people.
    Unfit(String),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Taken(spots) => {
                let spots: Vec<String> = spots.iter().map(ToString::to_string).collect();
                write!(f, "there is something on {} already", spots.join(", "))
            }
            Self::Unfit(text) => f.write_str(text),
        }
    }
}

impl From<String> for Refused {
    fn from(text: String) -> Self {
        Self::Unfit(text)
    }
}

/// All places that something needs.
#[derive(Debug, Default)]
pub(super) struct Places {
    keys: BTreeSet<u8>,
    /// From left to right.
    strip: Vec<Range<u32>>,
    dials: BTreeSet<u8>,
    background: bool,
}

impl Places {
    pub(super) fn of(page: &Page) -> Self {
        let mut keys: BTreeSet<u8> = page.keys.keys().copied().collect();
        keys.extend(page.shows.iter().flat_map(|show| &show.keys));
        keys.extend(page.blocks.iter().flat_map(|block| &block.keys));
        let shows = page.shows.iter().filter_map(|show| show.strip);
        let blocks = page.blocks.iter().filter_map(|block| block.strip);
        let owners = shows.chain(blocks).map(|strip| strip.range());
        let widgets = page.strip.iter().map(range_of);
        let mut strip: Vec<_> = widgets.chain(owners).collect();
        strip.retain(|range| !range.is_empty());
        strip.sort_by_key(|range| range.start);
        let mut dials: BTreeSet<u8> = page.dials.keys().copied().collect();
        dials.extend(page.blocks.iter().filter_map(|block| block.dial));
        Self {
            keys,
            strip,
            dials,
            background: page.strip_background.is_some() || page.block_behind().is_some(),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.spots().is_empty()
    }

    fn end(&self) -> u32 {
        self.strip.iter().map(|range| range.end).max().unwrap_or(0)
    }

    pub(super) fn are_on(&self, deck: Grid) -> bool {
        self.keys.iter().all(|key| *key < deck.keys())
            && self.dials.iter().all(|dial| *dial < deck.dials)
            && self.end() <= deck.strip
            && !(self.background && deck.strip == 0)
    }

    fn overlaps(&self, range: &Range<u32>) -> bool {
        let mut own = self.strip.iter();
        own.any(|own| own.start < range.end && range.start < own.end)
    }

    fn touches(&self, other: &Self) -> bool {
        !self.keys.is_disjoint(&other.keys)
            || !self.dials.is_disjoint(&other.dials)
            || other.strip.iter().any(|range| self.overlaps(range))
            || self.background && other.background
    }

    /// Whether the other one is only in places of this one.
    fn covers(&self, other: &Self) -> bool {
        let is_covered = |range: &Range<u32>| {
            let mut from = range.start;
            for own in self.strip.iter().filter(|own| own.end > range.start) {
                if own.start <= from {
                    from = from.max(own.end);
                }
            }
            from >= range.end
        };
        other.keys.is_subset(&self.keys)
            && other.dials.is_subset(&self.dials)
            && other.strip.iter().all(is_covered)
            && (self.background || !other.background)
    }

    fn spots(&self) -> Vec<Spot> {
        let keys = self.keys.iter().map(|key| Spot::Key(*key));
        let dials = self.dials.iter().map(|dial| Spot::Dial(*dial));
        let strip = self.strip.iter().map(|range| Spot::Strip(range.start));
        let background = self.background.then_some(Spot::Background);
        keys.chain(dials).chain(strip).chain(background).collect()
    }
}

fn range_of(widget: &Widget) -> Range<u32> {
    widget.x..widget.x.saturating_add(widget.width)
}

fn kind_of(spot: Spot) -> (Place, &'static str) {
    match spot {
        Spot::Key(_) => (Place::Key, "a key"),
        Spot::Dial(_) => (Place::Dial, "a dial"),
        Spot::Strip(_) => (Place::Strip, "the touch strip"),
        Spot::Background => (Place::Strip, "the background of the touch strip"),
    }
}

/// New ids for everything, also where one thing names another. The user allows code by them, so
/// code from a file always has to ask.
fn renew(profile: &mut Profile) {
    known::link_pages(profile);
    let mut shows: HashMap<String, String> = HashMap::new();
    for page in &mut profile.pages {
        let ids = page.shows.iter_mut().map(|show| &mut show.id);
        for id in ids.chain(page.blocks.iter_mut().map(|block| &mut block.id)) {
            let new = new_id();
            shows.insert(std::mem::replace(id, new.clone()), new);
        }
        for test in page.blocks.iter_mut().flat_map(Block::tests_mut) {
            test.id = new_id();
        }
    }
    each_item(profile, |item| {
        item.id = new_id();
        if item.action == "builtin/slideshow"
            && let Some(show) = item.settings.get_mut("show")
            && let Some(new) = show.as_str().and_then(|show| shows.get(show))
        {
            *show = new.as_str().into();
        }
    });
}

/// Takes the only item there is, if there are no slideshows and blocks.
fn single(page: &mut Page) -> Option<(Spot, Item)> {
    if !page.shows.is_empty() || !page.blocks.is_empty() || page.items().count() != 1 {
        return None;
    }
    let keys = take(&mut page.keys).into_iter();
    let dials = take(&mut page.dials).into_iter();
    let strip = take(&mut page.strip).into_iter();
    let background = page.strip_background.take().into_iter();
    keys.map(|(key, item)| (Spot::Key(key), item))
        .chain(dials.map(|(dial, item)| (Spot::Dial(dial), item)))
        .chain(strip.map(|widget| (Spot::Strip(widget.x), widget.item)))
        .chain(background.map(|item| (Spot::Background, item)))
        .next()
}

/// All keys, also those of slideshows and blocks. None: one of them has no place.
fn move_keys(page: &mut Page, to: impl Fn(u8) -> Option<u8>) -> Option<()> {
    let items = |keys: &mut BTreeMap<u8, Item>| {
        let moved = take(keys).into_iter();
        let moved = moved.map(|(key, item)| Some((to(key)?, item)));
        *keys = moved.collect::<Option<_>>()?;
        Some(())
    };
    let list = |keys: &mut Vec<u8>| {
        *keys = keys.iter().map(|key| to(*key)).collect::<Option<_>>()?;
        Some(())
    };
    items(&mut page.keys)?;
    for show in &mut page.shows {
        list(&mut show.keys)?;
        for slide in &mut show.slides {
            items(&mut slide.keys)?;
        }
    }
    for block in &mut page.blocks {
        list(&mut block.keys)?;
        for branch in &mut block.branches {
            items(&mut branch.keys)?;
        }
    }
    Some(())
}

/// Also those on slides and branches.
fn widgets(page: &mut Page) -> impl Iterator<Item = &mut Widget> {
    let slides = page.shows.iter_mut().flat_map(|show| &mut show.slides);
    let branches = page.blocks.iter_mut();
    let branches = branches.flat_map(|block| &mut block.branches);
    let others = slides
        .flat_map(|slide| &mut slide.strip)
        .chain(branches.flat_map(|branch| &mut branch.strip));
    page.strip.iter_mut().chain(others)
}

/// Dials of a widget that moves to `x`. Those below it follow.
fn dials_after(old: Grid, new: Grid, widget: &Widget, x: u32) -> Vec<u8> {
    let mut dials = widget.dials.clone();
    dials.sort_unstable();
    if dials == old.dials_below(widget.x, widget.width) {
        return new.dials_below(x, widget.width);
    }
    let each = i64::from(new.strip / u32::from(new.dials.max(1))).max(1);
    let by = i64::from(x) / each - i64::from(widget.x) / each;
    let moved = widget.dials.iter().map(|dial| i64::from(*dial) + by);
    moved
        .filter_map(|dial| u8::try_from(dial).ok())
        .filter(|dial| *dial < new.dials)
        .collect()
}

/// Whether this can be in the places of a slide or branch.
fn check_limits(content: &Page, needed: &Places, limits: &Limits) -> Result<(), String> {
    if !content.shows.is_empty() || !content.blocks.is_empty() {
        return Err(
            "a slideshow or something with conditions cannot be inside of another one".into(),
        );
    }
    let strip = limits.strip.map_or(0..0, |strip| strip.range());
    let mut ranges = needed.strip.iter();
    let is_inside = needed.keys.iter().all(|key| limits.keys.contains(key))
        && needed.dials.iter().all(|dial| limits.dial == Some(*dial))
        && ranges.all(|range| strip.start <= range.start && range.end <= strip.end)
        && (limits.background || !needed.background);
    if is_inside {
        return Ok(());
    }
    Err("it needs places that do not belong to this slide or condition".into())
}

/// The left edge of what is there, if something is.
fn start_at(page: &Page, x: u32) -> u32 {
    let show = page.show_at(x).and_then(|show| show.strip);
    let block = page.block_at(x).and_then(|block| block.strip);
    let owner = show.or(block).map(|strip| strip.x);
    let widget = page.widget_at(x).map(|widget| widget.x);
    owner.or(widget).unwrap_or(x)
}

/// How wide something new can be there. A widget that is there gives its own width.
fn room_at(area: &Area, x: u32, deck: Grid) -> u32 {
    if let Some(widget) = area.page.widget_at(x) {
        return widget.width;
    }
    let limit = area.limits.as_ref().and_then(|limits| limits.strip);
    let end = limit.map_or(deck.strip, |strip| strip.range().end);
    let others = Places::of(&area.page).strip.into_iter();
    let starts = others.map(|range| range.start);
    let next = starts.filter(|start| *start >= x).min();
    next.unwrap_or(end).min(end).saturating_sub(x)
}

impl Shared {
    /// Puts it on a page, a slide or a branch, with new ids each time. Several things keep their
    /// arrangement: the first key is on the chosen one, or the left edge is at the chosen pixel. A
    /// single item can go to another kind of place, if its action can. Nothing else in the profile
    /// changes.
    pub fn place(
        &self,
        profile: &Profile,
        at: &At,
        spot: &Spot,
        deck: &DeckInfo,
        known: Known,
        replace: bool,
    ) -> Result<Placed, Refused> {
        let deck = Grid::of(deck);
        let mut area = Area::of(page_of(profile, at)?, at.inside.as_ref())?;
        let spot = match *spot {
            Spot::Strip(x) => Spot::Strip(start_at(&area.page, x)),
            spot => spot,
        };
        let exists = match spot {
            Spot::Key(key) => key < deck.keys(),
            Spot::Dial(dial) => dial < deck.dials,
            Spot::Strip(x) => x < deck.strip,
            Spot::Background => deck.strip > 0,
        };
        if !exists {
            return Err(format!("this deck does not have {spot}").into());
        }

        let mut new = self.profile.clone();
        renew(&mut new);
        let mut folders = new.pages.split_off(1);
        let mut content = new.pages.remove(0);
        self.move_to(&mut content, spot, &area, deck, known)?;
        let needed = Places::of(&content);
        if !needed.are_on(deck) {
            return Err("it does not fit on this deck".to_string().into());
        }
        if let Some(limits) = &area.limits {
            check_limits(&content, &needed, limits)?;
        }
        let taken = make_room(&mut area.page, &needed)?;
        if !taken.is_empty() && !replace {
            return Err(Refused::Taken(taken));
        }

        let mut notes = Vec::new();
        let mut used = Places::of(&area.page).dials;
        used.extend(widgets(&mut area.page).flat_map(|widget| widget.dials.clone()));
        used.extend(&needed.dials);
        for widget in widgets(&mut content) {
            let before = widget.dials.len();
            widget.dials.retain(|dial| !used.contains(dial));
            if widget.dials.len() < before {
                notes.push("A dial below it is in use, so the widget does not get it.".into());
            }
        }
        for item in content.items_mut() {
            item.links.retain(|link| match link {
                Link::Key(key) => *key < deck.keys(),
                Link::Dial(dial) => *dial < deck.dials,
            });
        }
        if folders.iter().any(|page| !Places::of(page).are_on(deck)) {
            notes.push("A folder in it has more than this deck can show.".into());
        }

        // A folder that is on all pages belongs to the first one outside of all folders.
        let mut pages = profile.pages.iter();
        let outside = pages.find(|page| page.parent.is_none());
        let parent = at.page.as_ref().or(outside.map(|page| &page.id));
        for page in &mut folders {
            if page.parent.as_ref() == Some(&content.id) {
                page.parent = parent.cloned();
            }
        }
        let mut profile = profile.clone();
        let page = match &at.page {
            None => Some(&mut profile.pinned),
            Some(id) => profile.pages.iter_mut().find(|page| page.id == *id),
        };
        if let Some(page) = page {
            put_back(page, at.inside.as_ref(), join(area.page, content));
        }
        profile.pages.append(&mut folders);
        Ok(Placed {
            profile,
            spots: needed.spots(),
            notes: crate::without_repeats(notes),
        })
    }

    fn move_to(
        &self,
        content: &mut Page,
        spot: Spot,
        area: &Area,
        deck: Grid,
        known: Known,
    ) -> Result<(), Refused> {
        let places = Places::of(content);
        let has_kind = match spot {
            Spot::Key(_) => !places.keys.is_empty(),
            Spot::Dial(_) => !places.dials.is_empty(),
            Spot::Strip(_) => !places.strip.is_empty(),
            Spot::Background => places.background,
        };
        if !has_kind {
            return self.change_kind(content, spot, area, deck, known);
        }
        let (mut by, mut dx, mut dials) = ((0, 0), 0, 0);
        match (spot, places.keys.first(), places.dials.first()) {
            (Spot::Key(key), Some(first), _) => {
                let (from, to) = (self.deck.position(*first), deck.position(key));
                by = (to.0 - from.0, to.1 - from.1);
            }
            (Spot::Dial(dial), _, Some(first)) => dials = i16::from(dial) - i16::from(*first),
            (Spot::Strip(x), ..) => {
                let from = places.strip.first().map_or(0, |range| range.start);
                let (width, room) = (places.end() - from, deck.strip.saturating_sub(x));
                if width > room {
                    return Err(format!(
                        "it needs {width} pixels, and from there to the end of the strip there \
                         are {room}"
                    )
                    .into());
                }
                dx = i64::from(x) - i64::from(from);
            }
            _ => {}
        }
        let moved = move_keys(content, |key| {
            let (column, row) = self.deck.position(key);
            deck.key_at((column + by.0, row + by.1))
        });
        if moved.is_none() {
            return Err("not all of its keys fit there on this deck"
                .to_string()
                .into());
        }
        // What is too far to the right has no place, which `are_on` finds.
        let shifted = |x: u32| u32::try_from(i64::from(x) + dx).unwrap_or(u32::MAX);
        for widget in widgets(content) {
            let x = shifted(widget.x);
            widget.dials = dials_after(self.deck, deck, widget, x);
            widget.x = x;
        }
        let shows = content.shows.iter_mut().map(|show| &mut show.strip);
        let blocks = content.blocks.iter_mut().map(|block| &mut block.strip);
        for strip in shows.chain(blocks).flatten() {
            strip.x = shifted(strip.x);
        }
        let turned = |dial: u8| u8::try_from(i16::from(dial) + dials).unwrap_or(u8::MAX);
        let items = take(&mut content.dials).into_iter();
        content.dials = items.map(|(dial, item)| (turned(dial), item)).collect();
        for block in &mut content.blocks {
            block.dial = block.dial.map(turned);
        }
        Ok(())
    }

    /// Puts a single item on another kind of place.
    fn change_kind(
        &self,
        content: &mut Page,
        spot: Spot,
        area: &Area,
        deck: Grid,
        known: Known,
    ) -> Result<(), Refused> {
        let (place, there) = kind_of(spot);
        let Some((from, mut item)) = single(content) else {
            return Err(format!("nothing in it belongs on {there}").into());
        };
        let info = known.action(&item.action);
        let name = self.name_of(&item.action, known);
        match info {
            _ if kind_of(from).0 == place => {}
            Some(info) if info.places.contains(&place) => {}
            Some(_) => return Err(format!("{name} does not fit on {there}").into()),
            None => {
                return Err(format!("nobody here knows whether {name} fits on {there}").into());
            }
        }
        // A key is linked to a dial, and a widget to a key.
        item.links.clear();
        match spot {
            Spot::Key(key) => {
                content.keys.insert(key, item);
            }
            Spot::Dial(dial) => {
                content.dials.insert(dial, item);
            }
            Spot::Background => content.strip_background = Some(item),
            Spot::Strip(x) => {
                let room = room_at(area, x, deck);
                if room < NARROWEST {
                    return Err(format!(
                        "there are only {room} pixels left, and a widget needs {NARROWEST}"
                    )
                    .into());
                }
                let usual = info.map_or(200, |info| info.width);
                let width = usual.max(NARROWEST).min(room);
                content.strip.push(Widget {
                    x,
                    width,
                    dials: deck.dials_below(x, width),
                    item,
                });
            }
        }
        Ok(())
    }
}

/// Takes away what is in these places, and tells what it was. Of a slideshow or block nobody can
/// take away only a part.
fn make_room(page: &mut Page, needed: &Places) -> Result<Vec<Spot>, String> {
    let mut taken = BTreeSet::new();
    let mut is_free = |own: Page| {
        let places = Places::of(&own);
        if !needed.touches(&places) {
            return Ok(true);
        }
        if !needed.covers(&places) {
            return Err(
                "a slideshow or something with conditions is there, and it has more places"
                    .to_string(),
            );
        }
        taken.extend(places.spots().first());
        Ok(false)
    };
    for show in take(&mut page.shows) {
        let own = Page {
            shows: vec![show.clone()],
            ..Page::default()
        };
        if is_free(own)? {
            page.shows.push(show);
        }
    }
    for block in take(&mut page.blocks) {
        let own = Page {
            blocks: vec![block.clone()],
            ..Page::default()
        };
        if is_free(own)? {
            page.blocks.push(block);
        }
    }
    for key in &needed.keys {
        if page.keys.remove(key).is_some() {
            taken.insert(Spot::Key(*key));
        }
    }
    page.strip.retain(|widget| {
        let is_taken = needed.overlaps(&range_of(widget));
        if is_taken {
            taken.insert(Spot::Strip(widget.x));
        }
        !is_taken
    });
    for dial in &needed.dials {
        let mut was_there = page.dials.remove(dial).is_some();
        // It would win over the new item.
        for widget in &mut page.strip {
            was_there |= widget.dials.contains(dial);
            widget.dials.retain(|own| own != dial);
        }
        if was_there {
            taken.insert(Spot::Dial(*dial));
        }
    }
    if needed.background && page.strip_background.take().is_some() {
        taken.insert(Spot::Background);
    }
    Ok(taken.into_iter().collect())
}

/// Their places are different ones. What was there keeps its order.
fn join(mut page: Page, mut new: Page) -> Page {
    page.keys.append(&mut new.keys);
    page.dials.append(&mut new.dials);
    page.shows.append(&mut new.shows);
    page.blocks.append(&mut new.blocks);
    for widget in new.strip {
        let mut others = page.strip.iter();
        let at = others.position(|other| other.x > widget.x);
        page.strip.insert(at.unwrap_or(page.strip.len()), widget);
    }
    page.strip_background = new.strip_background.or(page.strip_background);
    page
}

fn put_back(page: &mut Page, inside: Option<&Inside>, mut all: Page) {
    match inside {
        None => *page = all,
        Some(Inside::Slide { show, slide }) => {
            let show = page.shows.iter_mut().find(|own| own.id == *show);
            if let Some(slide) = show.and_then(|show| show.slides.get_mut(*slide)) {
                (slide.keys, slide.strip) = (all.keys, all.strip);
            }
        }
        Some(Inside::Branch { block, branch }) => {
            let block = page.blocks.iter_mut().find(|own| own.id == *block);
            if let Some(branch) = block.and_then(|block| block.branches.get_mut(*branch)) {
                branch.dial = all.dials.pop_first().map(|(_, item)| item);
                (branch.keys, branch.strip) = (all.keys, all.strip);
                branch.background = all.strip_background;
            }
        }
    }
}
