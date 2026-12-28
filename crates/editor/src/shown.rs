// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The open page as the deck shows it: with the items of the visible slides in their places, and
//! with pinned items where the page has nothing. The editor changes that picture of the page, and
//! afterwards every item goes back to where it belongs.

use std::collections::{BTreeMap, HashMap, HashSet};

use usrdeck_core::block::{Block, Branch, MOST_BRANCHES};
use usrdeck_core::model::{Item, Page, Profile, Widget};
use usrdeck_core::show::{Runs, Show, Slide, Stretch};
use usrdeck_core::span::Grid;

use crate::spot::new_id;

/// Which slides and branches one looks at, by the ids of their slideshows and blocks.
#[derive(Clone, Debug, Default)]
pub struct Open {
    pub slides: HashMap<String, usize>,
    /// None: nothing fits.
    pub branches: HashMap<String, Option<usize>>,
}

impl Open {
    pub fn slide(&self, show: &str) -> usize {
        self.slides.get(show).copied().unwrap_or(0)
    }

    /// The branch can be gone since.
    pub fn branch(&self, block: &Block) -> Option<usize> {
        let last = block.branches.len().checked_sub(1)?;
        match self.branches.get(&block.id) {
            Some(open) => open.map(|open| open.min(last)),
            None => Some(block.otherwise().unwrap_or(0)),
        }
    }
}

/// Its slideshows and blocks have their spaces, but no slides and branches. `grid` is that of the
/// deck, where some items cover several keys.
pub fn fold(profile: &Profile, page: &Page, open: &Open, grid: Grid) -> Page {
    let mut all = page.with_pinned(&profile.pinned, grid);
    let blocks = all.blocks.iter().map(|block| Block {
        branches: Vec::new(),
        ..block.clone()
    });
    let whole = all.blocks.clone();
    let slide = |show: &Show| match whole.iter().find(|block| block.id == show.id) {
        Some(block) => block.slide(open.branch(block)),
        None => open.slide(&show.id),
    };
    let shows = all.shows.iter().map(|show| Show {
        slides: Vec::new(),
        ..show.clone()
    });
    let shows = shows.collect();
    // The deck gives "on" a color of its own, which must not get into the profile from here.
    for show in &mut all.shows {
        show.runs = Runs::No;
    }
    Page {
        shows,
        blocks: blocks.collect(),
        ..all
            .with_blocks(&Page::default(), grid, |block| open.branch(block))
            .with_slides(slide)
    }
}

/// The items that `fold` took from the pinned ones, without those in slides.
fn pinned_ids(profile: &Profile) -> HashSet<&str> {
    let pinned = &profile.pinned;
    let widgets = pinned.strip.iter().map(|widget| &widget.item);
    let items = pinned
        .keys
        .values()
        .chain(pinned.dials.values())
        .chain(widgets)
        .chain(&pinned.strip_background);
    items.map(|item| item.id.as_str()).collect()
}

pub fn is_pinned(profile: &Profile, id: &str) -> bool {
    pinned_ids(profile).contains(id)
}

fn overlaps(part: Option<Stretch>, widget: &Widget) -> bool {
    let end = widget.x.saturating_add(widget.width);
    let range = part.map(Stretch::range);
    range.is_some_and(|range| widget.x < range.end && range.start < end)
}

/// The parts of the strip that belong to slideshows and blocks.
pub fn parts(page: &Page) -> impl Iterator<Item = Stretch> {
    let blocks = page.blocks.iter().filter_map(|block| block.strip);
    let shows = page.shows.iter().filter_map(|show| show.strip);
    shows.chain(blocks)
}

/// Whether no widget lies across the edge of such a part.
pub fn keeps_edges(view: &Page) -> bool {
    view.strip.iter().all(|widget| {
        parts(view).all(|part| {
            !overlaps(Some(part), widget)
                || part.x <= widget.x && widget.x + widget.width <= part.range().end
        })
    })
}

/// What lies in the places of a block, without what is pinned and only shows through.
fn take_branch(after: &mut Page, block: &Block, is_pinned: &impl Fn(&Item) -> bool) -> Branch {
    let mut branch = Branch::default();
    for key in &block.keys {
        let item = after.keys.remove(key);
        branch.keys.extend(item.map(|item| (*key, item)));
    }
    let (inside, outside) = after
        .strip
        .drain(..)
        .partition(|widget| overlaps(block.strip, widget));
    (branch.strip, after.strip) = (inside, outside);
    if let Some(dial) = block.dial
        && after.dials.get(&dial).is_some_and(|item| !is_pinned(item))
    {
        branch.dial = after.dials.remove(&dial);
    }
    if block.background {
        branch.background = after.strip_background.take_if(|item| !is_pinned(item));
    }
    branch
}

fn put_in_branch(block: &mut Block, open: Option<usize>, new: Branch) {
    let is_empty = new.items().next().is_none();
    match open {
        Some(open) => {
            if let Some(old) = block.branches.get_mut(open) {
                *old = Branch {
                    id: std::mem::take(&mut old.id),
                    when: old.when.take(),
                    ..new
                };
            }
        }
        // Something was put where no branch fits, so it is for all other cases.
        None if !is_empty
            && block.otherwise().is_none()
            && block.branches.len() < MOST_BRANCHES =>
        {
            block.branches.push(Branch {
                id: new_id(),
                ..new
            })
        }
        None => {}
    }
}

/// What was hidden by the page stays, what was moved or changed follows, the rest is deleted.
fn put_back(
    pinned: &mut BTreeMap<u8, Item>,
    before: &BTreeMap<u8, Item>,
    after: &BTreeMap<u8, Item>,
    is_pinned: &impl Fn(&Item) -> bool,
    is_hidden: &impl Fn(&Item, u8) -> bool,
) {
    let was_shown: HashSet<&str> = before.values().map(|item| item.id.as_str()).collect();
    pinned.retain(|place, item| !was_shown.contains(item.id.as_str()) || is_hidden(item, *place));
    let own = after.iter().filter(|(_, item)| is_pinned(item));
    pinned.extend(own.map(|(place, item)| (*place, item.clone())));
}

/// Brings the changes from `before` to `after`, two results of `fold`, to the profile.
pub fn unfold(profile: &mut Profile, id: &str, before: &Page, mut after: Page, open: &Open) {
    let ids: HashSet<String> = pinned_ids(profile).into_iter().map(String::from).collect();
    let is_pinned = |item: &Item| ids.contains(&item.id);
    let Some(at) = profile.pages.iter().position(|page| page.id == id) else {
        return;
    };
    let filled: HashSet<u8> = after.dials.keys().copied().collect();
    let behind = after.strip_background.clone();
    // What is in the visible branches and slides.
    for view in std::mem::take(&mut after.blocks) {
        let branch = take_branch(&mut after, &view, &is_pinned);
        let page = &mut profile.pages[at];
        let mut blocks = page.blocks.iter_mut().chain(&mut profile.pinned.blocks);
        if let Some(block) = blocks.find(|block| block.id == view.id) {
            let open = open.branch(block);
            put_in_branch(block, open, branch);
        }
    }
    for view in &after.shows {
        let mut slide = Slide::default();
        for key in &view.keys {
            slide
                .keys
                .extend(after.keys.remove(key).map(|item| (*key, item)));
        }
        let (inside, outside) = after
            .strip
            .drain(..)
            .partition(|widget| overlaps(view.strip, widget));
        (slide.strip, after.strip) = (inside, outside);
        let page = &mut profile.pages[at];
        let mut shows = page.shows.iter_mut().chain(&mut profile.pinned.shows);
        if let Some(show) = shows.find(|show| show.id == view.id) {
            let last = show.slides.len().saturating_sub(1);
            let index = open.slide(&show.id).min(last);
            if let Some(old) = show.slides.get_mut(index) {
                slide.picture = old.picture.take();
                *old = slide;
            }
        }
    }
    let everywhere: HashSet<String> = after
        .items()
        .map(|item| item.id.clone())
        .chain(profile.pages[at].shows.iter().flat_map(|show| {
            let items = show.slides.iter().flat_map(Slide::items);
            items.map(|item| item.id.clone())
        }))
        .chain(profile.pages[at].blocks.iter().flat_map(|block| {
            let items = block.branches.iter().flat_map(Branch::items);
            items.map(|item| item.id.clone())
        }))
        .collect();
    // A pinned item that something else took the place of is only hidden now.
    let is_left = |item: &Item| !everywhere.contains(&item.id);
    let pinned = &mut profile.pinned;
    put_back(
        &mut pinned.keys,
        &before.keys,
        &after.keys,
        &is_pinned,
        &|item, key| is_left(item) && after.keys.contains_key(&key),
    );
    put_back(
        &mut pinned.dials,
        &before.dials,
        &after.dials,
        &is_pinned,
        &|item, dial| is_left(item) && filled.contains(&dial),
    );

    let shown = |page: &Page, id: &str| {
        let mut widgets = page.strip.iter();
        widgets.find(|widget| widget.item.id == id).cloned()
    };
    pinned.strip.retain_mut(|widget| {
        let id = widget.item.id.clone();
        let Some(was) = shown(before, &id) else {
            return true;
        };
        let Some(now) = shown(&after, &id) else {
            let mut others = after.strip.iter();
            let end = widget.x + widget.width;
            return is_left(&widget.item)
                && others.any(|other| other.x < end && widget.x < other.x + other.width);
        };
        if now != was {
            // Dials that this page has something else for were not shown.
            let hidden = widget.dials.iter().filter(|dial| !was.dials.contains(dial));
            let hidden: Vec<u8> = hidden.copied().collect();
            *widget = now;
            widget.dials.extend(hidden);
            widget.dials.sort_unstable();
            widget.dials.dedup();
        }
        true
    });
    let known: HashSet<String> = pinned.strip.iter().map(|w| w.item.id.clone()).collect();
    let new = after.strip.iter().filter(|widget| is_pinned(&widget.item));
    let new = new.filter(|widget| !known.contains(&widget.item.id));
    pinned.strip.extend(new.cloned());
    pinned.strip.sort_by_key(|widget| widget.x);

    let was_pinned = before.strip_background.as_ref().is_some_and(is_pinned);
    if was_pinned {
        match &behind {
            None => pinned.strip_background = None,
            Some(item) if is_pinned(item) => pinned.strip_background = Some(item.clone()),
            Some(_) => {}
        }
    }
    let page = &mut profile.pages[at];
    let own = |items: BTreeMap<u8, Item>| -> BTreeMap<u8, Item> {
        let items = items.into_iter();
        items.filter(|(_, item)| !is_pinned(item)).collect()
    };
    page.keys = own(after.keys);
    page.dials = own(after.dials);
    after.strip.retain(|widget| !is_pinned(&widget.item));
    page.strip = after.strip;
    page.strip_background = after.strip_background.filter(|item| !is_pinned(item));
    (page.name, page.parent) = (after.name, after.parent);
}

/// Moves items between a page and the pinned ones. Returns whether all of them found a place.
pub fn pin(profile: &mut Profile, page: &str, ids: &[String], on: bool) -> bool {
    let Some(at) = profile.pages.iter().position(|other| other.id == page) else {
        return false;
    };
    let Profile { pages, pinned, .. } = profile;
    let page = &mut pages[at];
    let (from, to) = if on { (page, pinned) } else { (pinned, page) };
    let is_one = |item: &Item| ids.contains(&item.id);
    let mut all = true;
    let place = |from: &mut BTreeMap<u8, Item>, to: &mut BTreeMap<u8, Item>| {
        let places: Vec<u8> = from
            .iter()
            .filter(|(_, item)| is_one(item))
            .map(|(place, _)| *place)
            .collect();
        for place in places {
            to.extend(from.remove(&place).map(|item| (place, item)));
        }
    };
    place(&mut from.keys, &mut to.keys);
    place(&mut from.dials, &mut to.dials);
    let mut left = Vec::new();
    for widget in from.strip.drain(..) {
        if !is_one(&widget.item) {
            left.push(widget);
            continue;
        }
        if to.is_free(widget.x, widget.width, None) {
            to.strip.push(widget);
        } else {
            all = false;
            left.push(widget);
        }
    }
    from.strip = left;
    to.strip.sort_by_key(|widget| widget.x);
    if from.strip_background.as_ref().is_some_and(is_one) {
        to.strip_background = from.strip_background.take();
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spot::tests::item;

    fn widget(id: &str, x: u32, dials: &[u8]) -> Widget {
        Widget {
            x,
            width: 200,
            dials: dials.into(),
            item: item(id),
        }
    }

    fn profile() -> Profile {
        let slide = |id: &str| Slide {
            keys: [(1, item(id))].into(),
            strip: Vec::new(),
            picture: Some(format!("/{id}.png")),
            stay: None,
        };
        let page = Page {
            id: "p".into(),
            keys: [(0, item("a"))].into(),
            shows: vec![Show {
                id: "show".into(),
                keys: vec![1, 2],
                strip: Some(Stretch { x: 0, width: 400 }),
                slides: vec![slide("one"), slide("two")],
                ..Show::default()
            }],
            dials: [(2, item("own dial"))].into(),
            ..Page::default()
        };
        Profile {
            pinned: Page {
                keys: [(0, item("hidden")), (7, item("pin"))].into(),
                strip: vec![widget("wide", 400, &[2, 3])],
                ..Page::default()
            },
            pages: vec![page],
            ..crate::document::new_profile("Test".into())
        }
    }

    /// The second slide.
    fn open() -> Open {
        Open {
            slides: [("show".to_string(), 1)].into(),
            branches: [("block".to_string(), Some(0))].into(),
        }
    }

    fn change(profile: &mut Profile, change: impl FnOnce(&mut Page)) {
        let open = open();
        let before = fold(profile, &profile.pages[0], &open, Grid::default());
        let mut after = before.clone();
        change(&mut after);
        unfold(profile, "p", &before, after, &open);
    }

    fn keys(page: &BTreeMap<u8, Item>) -> Vec<(u8, &str)> {
        let keys = page.iter();
        keys.map(|(key, item)| (*key, item.id.as_str())).collect()
    }

    #[test]
    fn looking_changes_nothing() {
        let mut profile = profile();
        let before = profile.clone();
        change(&mut profile, |page| {
            assert_eq!(keys(&page.keys), [(0, "a"), (1, "two"), (7, "pin")]);
            assert_eq!(page.strip[0].dials, [3]);
        });
        assert_eq!(profile, before);
    }

    #[test]
    fn items_go_where_they_are_dropped() {
        let mut profile = profile();
        change(&mut profile, |page| {
            let own = page.keys.remove(&0).unwrap();
            let pinned = page.keys.remove(&7).unwrap();
            page.keys.insert(2, own);
            page.keys.insert(6, pinned);
            page.strip.push(widget("new", 100, &[0]));
        });
        let page = &profile.pages[0];
        assert!(page.keys.is_empty() && page.strip.is_empty());
        let slide = &page.shows[0].slides[1];
        assert_eq!(keys(&slide.keys), [(1, "two"), (2, "a")]);
        assert_eq!(slide.strip[0].item.id, "new");
        assert_eq!(slide.picture.as_deref(), Some("/two.png"));
        assert_eq!(keys(&page.shows[0].slides[0].keys), [(1, "one")]);
        assert_eq!(keys(&profile.pinned.keys), [(0, "hidden"), (6, "pin")]);
    }

    #[test]
    fn pinned_items_are_hidden_changed_and_deleted() {
        let mut profile = profile();
        change(&mut profile, |page| {
            page.keys.insert(7, item("instead"));
            page.strip[0].width = 300;
        });
        assert_eq!(profile.pages[0].keys[&7].id, "instead");
        assert_eq!(keys(&profile.pinned.keys), [(0, "hidden"), (7, "pin")]);
        assert_eq!(profile.pinned.strip[0].width, 300);
        assert_eq!(profile.pinned.strip[0].dials, [2, 3], "also the hidden one");
        change(&mut profile, |page| {
            page.keys.remove(&7);
        });
        assert_eq!(keys(&profile.pinned.keys), [(0, "hidden"), (7, "pin")]);
        change(&mut profile, |page| {
            page.keys.remove(&7);
            page.strip.clear();
        });
        assert_eq!(keys(&profile.pinned.keys), [(0, "hidden")]);
        assert!(profile.pinned.strip.is_empty());
    }

    #[test]
    fn pins_and_unpins() {
        let mut profile = profile();
        assert!(pin(&mut profile, "p", &["a".into()], true));
        assert!(profile.pages[0].keys.is_empty());
        assert_eq!(profile.pinned.keys[&0].id, "a");
        assert!(is_pinned(&profile, "a"));
        assert!(pin(&mut profile, "p", &["a".into(), "wide".into()], false));
        assert_eq!(profile.pages[0].keys[&0].id, "a");
        assert_eq!(profile.pages[0].strip[0].item.id, "wide");
        // The slideshow is there.
        profile.pinned.strip.push(widget("over", 100, &[]));
        assert!(!pin(&mut profile, "p", &["over".into()], false));
        assert_eq!(profile.pinned.strip.len(), 1);
    }

    #[test]
    fn widgets_do_not_cross_the_edge_of_a_slideshow() {
        let mut view = fold(
            &profile(),
            &profile().pages[0],
            &Open::default(),
            Grid::default(),
        );
        assert!(keeps_edges(&view));
        view.strip.push(widget("across", 300, &[]));
        assert!(!keeps_edges(&view));
    }

    fn with_block() -> Profile {
        let mut profile = profile();
        let test: usrdeck_core::block::Condition =
            serde_json::from_str(r#"{"id":"t","kind":"when/program"}"#).unwrap();
        let branch = |id: &str, when| Branch {
            id: id.into(),
            when,
            keys: [(5, item(id))].into(),
            dial: Some(item(&format!("{id} dial"))),
            ..Branch::default()
        };
        profile.pinned.dials.insert(1, item("below"));
        profile.pages[0].blocks = vec![Block {
            id: "block".into(),
            keys: vec![5],
            strip: Some(Stretch { x: 600, width: 200 }),
            dial: Some(1),
            background: true,
            branches: vec![branch("if", Some(test)), branch("else", None)],
            ..Block::default()
        }];
        profile
    }

    #[test]
    fn changes_go_to_the_open_branch() {
        let mut profile = with_block();
        let before = profile.clone();
        change(&mut profile, |page| {
            assert_eq!(page.keys[&5].id, "if");
            assert_eq!(page.dials[&1].id, "if dial");
            assert!(page.blocks[0].branches.is_empty());
        });
        assert_eq!(profile, before);
        change(&mut profile, |page| {
            page.keys.insert(5, item("new"));
            page.dials.remove(&1);
            page.strip.push(widget("in", 600, &[]));
            page.strip_background = Some(item("behind"));
        });
        let block = &profile.pages[0].blocks[0];
        assert_eq!(block.branches[0].keys[&5].id, "new");
        assert!(block.branches[0].dial.is_none() && block.branches[0].when.is_some());
        assert_eq!(block.branches[0].strip[0].item.id, "in");
        assert_eq!(block.branches[0].background.as_ref().unwrap().id, "behind");
        assert_eq!(block.branches[1], before.pages[0].blocks[0].branches[1]);
        assert!(profile.pages[0].strip_background.is_none());
        // Now the pinned one shows through, and something new only hides it.
        change(&mut profile, |page| {
            assert_eq!(page.dials[&1].id, "below");
            page.dials.insert(1, item("over"));
        });
        let first = &profile.pages[0].blocks[0].branches[0];
        assert_eq!(first.dial.as_ref().unwrap().id, "over");
        assert_eq!(profile.pinned.dials[&1].id, "below");
    }

    #[test]
    fn where_nothing_fits_comes_the_last_branch() {
        let mut profile = with_block();
        profile.pages[0].blocks[0].branches.pop();
        let open = Open {
            branches: [("block".to_string(), None)].into(),
            ..open()
        };
        let before = fold(&profile, &profile.pages[0], &open, Grid::default());
        assert!(!before.keys.contains_key(&5));
        let mut after = before.clone();
        after.keys.insert(5, item("rest"));
        unfold(&mut profile, "p", &before, after, &open);
        let block = &profile.pages[0].blocks[0];
        assert_eq!(block.otherwise(), Some(1));
        assert_eq!(block.branches[1].keys[&5].id, "rest");
        assert!(!block.branches[1].id.is_empty());
    }
}
