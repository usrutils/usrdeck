// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Moving a slideshow or a block with everything in it. Other steps only see the items of the
//! open slides and branches; this one changes the page itself.
//!
//! Such a step gives places new numbers. What is in the way goes to the places that get free, so
//! nothing is lost, and what is pinned stays pinned.

use std::collections::{BTreeMap, HashSet};

use usrdeck_core::block::Block;
use usrdeck_core::model::{Item, Page, Profile, Widget};
use usrdeck_core::show::{Show, Stretch};

use crate::document::renew_blocks;
use crate::spot::{Shape, copy_beside, new_id};
use crate::strip::{self, Strip};

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// These keys and all others of their slideshows and blocks, by columns and rows.
    Keys {
        keys: Vec<u8>,
        by: (i32, i32),
        copy: bool,
    },
    Dial {
        from: u8,
        to: u8,
        copy: bool,
    },
    /// The id of a widget, a slideshow or a block, and where its left edge would like to be.
    Strip {
        id: String,
        x: i64,
        snap: bool,
        copy: bool,
    },
    /// Two of these change places.
    Swap {
        one: String,
        other: String,
    },
}

/// What a page has in slideshows and blocks, by id and with the keys.
fn groups(page: &Page) -> impl Iterator<Item = (&str, &[u8])> {
    let shows = page.shows.iter().map(|show| (&*show.id, &*show.keys));
    let blocks = page.blocks.iter().map(|block| (&*block.id, &*block.keys));
    shows.chain(blocks)
}

/// Everything on the page as it looks. What is pinned but hidden there stays where it is.
fn ids(view: &Page) -> HashSet<String> {
    let items = view.items().map(|item| item.id.as_str());
    let all = items.chain(groups(view).map(|(id, _)| id));
    all.map(String::from).collect()
}

/// Returns whether it is possible. Otherwise the profile can be half changed.
pub fn apply(profile: &mut Profile, page: &str, view: &Page, shape: Shape, step: &Step) -> bool {
    let Some(at) = profile.pages.iter().position(|other| other.id == page) else {
        return false;
    };
    let shown = ids(view);
    let Profile { pages, pinned, .. } = profile;
    let page = &mut pages[at];
    match step {
        Step::Keys { keys, by, copy } => {
            let Some(keys) = new_keys(view, shape, keys, *by, *copy) else {
                return false;
            };
            if *copy {
                return copy_keys(page, pinned, &keys);
            }
            renumber(page, &keys, &|_| true) && renumber(pinned, &keys, &|id| shown.contains(id))
        }
        Step::Dial { from, to, copy } => {
            if from == to || *from >= shape.dials || *to >= shape.dials {
                return false;
            }
            if *copy {
                return copy_dial(page, pinned, view, *from, *to);
            }
            swap_dials(page, (*from, *to), &|_| true)
                && swap_dials(pinned, (*from, *to), &|id| shown.contains(id))
        }
        Step::Strip { id, x, snap, copy } => {
            let Some(strip) = shape.strip else {
                return false;
            };
            let mut parts = flat(view);
            let Some(width) = width_of(&parts, id) else {
                return false;
            };
            let except = (!copy).then_some(id.as_str());
            let place = strip::fit(&parts, strip, *x, width, except, *snap);
            let Some(place) = place.filter(|place| place.1 == width) else {
                return false;
            };
            if *copy {
                return copy_part(page, pinned, id, place.0);
            }
            strip::place(&mut parts, strip, id, place);
            put_parts(page, pinned, strip, view, &parts)
        }
        Step::Swap { one, other } => {
            let Some(strip) = shape.strip else {
                return false;
            };
            let mut parts = flat(view);
            strip::swap(&mut parts, strip, one, other);
            put_parts(page, pinned, strip, view, &parts)
        }
    }
}

// Keys

/// Where every key goes. None: something has no room, or would be torn apart.
fn new_keys(
    view: &Page,
    shape: Shape,
    keys: &[u8],
    (columns, rows): (i32, i32),
    copy: bool,
) -> Option<BTreeMap<u8, u8>> {
    let mut moved: Vec<u8> = keys.to_vec();
    for (_, group) in groups(view) {
        if group.iter().any(|key| keys.contains(key)) {
            moved.extend(group);
        }
    }
    let new: BTreeMap<u8, u8> = moved
        .iter()
        .map(|key| Some((*key, shape.key_beside(*key, columns, rows)?)))
        .collect::<Option<_>>()?;
    if new.is_empty() || (columns, rows) == (0, 0) {
        return None;
    }
    let targets: Vec<u8> = new.values().copied().collect();
    let in_the_way = |key: &u8| targets.contains(key) && (copy || !new.contains_key(key));
    for (_, group) in groups(view) {
        let count = group.iter().filter(|key| in_the_way(key)).count();
        if count > 0 && (copy || count < group.len()) {
            return None;
        }
    }
    if copy {
        return Some(new);
    }
    let mut all = new.clone();
    for target in targets.iter().filter(|key| in_the_way(key)) {
        // Back along the way until there is a free place, so an arrangement stays one.
        let mut place = *target;
        while let Some(before) = new.iter().find(|(_, to)| **to == place) {
            place = *before.0;
        }
        all.insert(*target, place);
    }
    Some(all)
}

fn renumber(page: &mut Page, new: &BTreeMap<u8, u8>, is_shown: &impl Fn(&str) -> bool) -> bool {
    let place = |key: u8| new.get(&key).copied().unwrap_or(key);
    let count = page.keys.len();
    let keys = std::mem::take(&mut page.keys).into_iter();
    let keys = keys.map(|(key, item)| {
        let to = if is_shown(&item.id) { place(key) } else { key };
        (to, item)
    });
    page.keys = keys.collect();
    // Two in one place: something pinned is hidden there.
    if page.keys.len() != count {
        return false;
    }
    for show in page.shows.iter_mut().filter(|show| is_shown(&show.id)) {
        renumber_show(show, &place);
    }
    for block in page.blocks.iter_mut().filter(|block| is_shown(&block.id)) {
        renumber_block(block, &place);
    }
    true
}

fn renumber_items(items: &mut BTreeMap<u8, Item>, place: &impl Fn(u8) -> u8) {
    let old = std::mem::take(items).into_iter();
    items.extend(old.map(|(key, item)| (place(key), item)));
}

fn renumber_keys(keys: &mut [u8], place: &impl Fn(u8) -> u8) {
    for key in keys.iter_mut() {
        *key = place(*key);
    }
    keys.sort_unstable();
}

fn renumber_show(show: &mut Show, place: &impl Fn(u8) -> u8) {
    renumber_keys(&mut show.keys, place);
    for slide in &mut show.slides {
        renumber_items(&mut slide.keys, place);
    }
}

fn renumber_block(block: &mut Block, place: &impl Fn(u8) -> u8) {
    renumber_keys(&mut block.keys, place);
    for branch in &mut block.branches {
        renumber_items(&mut branch.keys, place);
    }
}

// Copies. They go on the page, also those of something pinned.

fn new_show(show: &Show) -> Show {
    let mut show = show.clone();
    show.id = new_id();
    for item in show.slides.iter_mut().flat_map(|slide| slide.items_mut()) {
        *item = copy_beside(item);
    }
    show
}

fn new_block(block: &Block) -> Block {
    let mut block = block.clone();
    renew_blocks(std::slice::from_mut(&mut block));
    for branch in &mut block.branches {
        branch.id = new_id();
        for item in branch.items_mut() {
            *item = copy_beside(item);
        }
    }
    block
}

fn drop_strip(block: &mut Block) {
    block.strip = None;
    for branch in &mut block.branches {
        branch.strip.clear();
    }
}

fn drop_keys(block: &mut Block) {
    block.keys.clear();
    for branch in &mut block.branches {
        branch.keys.clear();
    }
}

fn drop_background(block: &mut Block) {
    block.background = false;
    for branch in &mut block.branches {
        branch.background = None;
    }
}

fn drop_dial(block: &mut Block) {
    block.dial = None;
    for branch in &mut block.branches {
        branch.dial = None;
    }
}

fn copy_keys(page: &mut Page, pinned: &Page, new: &BTreeMap<u8, u8>) -> bool {
    let place = |key: u8| new.get(&key).copied().unwrap_or(key);
    let is_moved = |keys: &[u8]| keys.iter().any(|key| new.contains_key(key));
    let both = [&*page, pinned];
    let shows = both.iter().flat_map(|page| &page.shows);
    let shows = shows.filter(|show| is_moved(&show.keys)).map(|show| {
        let mut show = new_show(show);
        show.strip = None;
        for slide in &mut show.slides {
            slide.strip.clear();
        }
        renumber_show(&mut show, &place);
        show
    });
    let shows: Vec<_> = shows.collect();
    let blocks = both.iter().flat_map(|page| &page.blocks);
    let blocks = blocks.filter(|block| is_moved(&block.keys)).map(|block| {
        let mut block = new_block(block);
        drop_strip(&mut block);
        drop_dial(&mut block);
        drop_background(&mut block);
        renumber_block(&mut block, &place);
        block
    });
    let blocks: Vec<_> = blocks.collect();
    let in_groups = |key: &u8| {
        groups(page)
            .chain(groups(pinned))
            .any(|(_, keys)| keys.contains(key))
    };
    let items = new.iter().filter(|(key, _)| !in_groups(key));
    let items = items.filter_map(|(key, to)| {
        let item = page.keys.get(key).or(pinned.keys.get(key))?;
        Some((*to, copy_beside(item)))
    });
    let items: Vec<_> = items.collect();
    for key in shows
        .iter()
        .flat_map(|show| &show.keys)
        .chain(blocks.iter().flat_map(|block| &block.keys))
    {
        page.keys.remove(key);
    }
    page.keys.extend(items);
    page.shows.extend(shows);
    page.blocks.extend(blocks);
    true
}

fn copy_dial(page: &mut Page, pinned: &Page, view: &Page, from: u8, to: u8) -> bool {
    if view.block_on_dial(to).is_some() {
        return false;
    }
    let block = page.block_on_dial(from).or(pinned.block_on_dial(from));
    let Some(mut block) = block.map(new_block) else {
        return false;
    };
    drop_strip(&mut block);
    drop_keys(&mut block);
    drop_background(&mut block);
    block.dial = Some(to);
    // A link would win over the branches.
    for widget in all_widgets(page, &|_| true) {
        widget.dials.retain(|dial| *dial != to);
    }
    page.dials.remove(&to);
    page.blocks.push(block);
    true
}

fn copy_part(page: &mut Page, pinned: &Page, id: &str, x: u32) -> bool {
    let shift = |strip: &mut Vec<Widget>, from: u32| {
        for widget in strip {
            widget.x = x + (widget.x - from);
            // They stay with the first one.
            widget.dials.clear();
        }
    };
    if let Some(show) = page.show(id).or(pinned.show(id)) {
        let mut show = new_show(show);
        let Some(part) = &mut show.strip else {
            return false;
        };
        let from = std::mem::replace(&mut part.x, x);
        show.keys.clear();
        for slide in &mut show.slides {
            slide.keys.clear();
            shift(&mut slide.strip, from);
        }
        page.shows.push(show);
        return true;
    }
    let Some(block) = page.block(id).or(pinned.block(id)) else {
        return false;
    };
    let mut block = new_block(block);
    let Some(part) = &mut block.strip else {
        return false;
    };
    let from = std::mem::replace(&mut part.x, x);
    drop_keys(&mut block);
    drop_dial(&mut block);
    drop_background(&mut block);
    for branch in &mut block.branches {
        shift(&mut branch.strip, from);
    }
    page.blocks.push(block);
    true
}

// Dials

fn all_widgets<'a>(
    page: &'a mut Page,
    is_shown: &impl Fn(&str) -> bool,
) -> impl Iterator<Item = &'a mut Widget> {
    let shows = page.shows.iter_mut().filter(|show| is_shown(&show.id));
    let slides = shows.flat_map(|show| &mut show.slides);
    let blocks = page.blocks.iter_mut().filter(|block| is_shown(&block.id));
    let branches = blocks.flat_map(|block| &mut block.branches);
    let own = page.strip.iter_mut();
    own.filter(|widget| is_shown(&widget.item.id))
        .chain(slides.flat_map(|slide| &mut slide.strip))
        .chain(branches.flat_map(|branch| &mut branch.strip))
}

/// The links of widgets go along.
fn swap_dials(page: &mut Page, (one, other): (u8, u8), is_shown: &impl Fn(&str) -> bool) -> bool {
    let place = |dial: u8| match dial {
        _ if dial == one => other,
        _ if dial == other => one,
        _ => dial,
    };
    let count = page.dials.len();
    let dials = std::mem::take(&mut page.dials).into_iter();
    let dials = dials.map(|(dial, item)| {
        let to = if is_shown(&item.id) {
            place(dial)
        } else {
            dial
        };
        (to, item)
    });
    page.dials = dials.collect();
    if page.dials.len() != count {
        return false;
    }
    for block in page.blocks.iter_mut().filter(|block| is_shown(&block.id)) {
        block.dial = block.dial.map(place);
    }
    for widget in all_widgets(page, is_shown) {
        for dial in &mut widget.dials {
            *dial = place(*dial);
        }
        widget.dials.sort_unstable();
    }
    true
}

// The strip

fn parts(page: &Page) -> impl Iterator<Item = (&str, Stretch)> {
    let shows = page.shows.iter().map(|show| (&*show.id, show.strip));
    let blocks = page.blocks.iter().map(|block| (&*block.id, block.strip));
    let all = shows.chain(blocks);
    all.filter_map(|(id, strip)| Some((id, strip?)))
}

fn is_inside(widget: &Widget, part: Stretch) -> bool {
    part.range().contains(&widget.x)
}

/// The page with one widget in the place of each slideshow and block.
fn flat(view: &Page) -> Page {
    let is_free = |widget: &&Widget| !parts(view).any(|(_, part)| is_inside(widget, part));
    let own = view.strip.iter().filter(is_free).cloned();
    let groups = parts(view).map(|(id, part)| Widget {
        x: part.x,
        width: part.width,
        dials: Vec::new(),
        item: Item {
            id: id.into(),
            ..stand_in()
        },
    });
    let mut strip: Vec<Widget> = own.chain(groups).collect();
    strip.sort_by_key(|widget| widget.x);
    // Their dials are taken.
    let blocks = view.blocks.iter().map(|block| Block {
        dial: block.dial,
        ..Block::default()
    });
    Page {
        strip,
        blocks: blocks.collect(),
        ..Page::default()
    }
}

fn stand_in() -> Item {
    Item {
        id: String::new(),
        action: String::new(),
        settings: serde_json::Value::Null,
        look: usrdeck_core::model::Look::default(),
        extras: Vec::new(),
        menu: None,
        links: Vec::new(),
        size: usrdeck_core::span::KeySize::default(),
    }
}

fn width_of(parts: &Page, id: &str) -> Option<u32> {
    let mut widgets = parts.strip.iter();
    Some(widgets.find(|widget| widget.item.id == id)?.width)
}

/// Brings the places from `flat` to the page. None of the groups can have another width.
fn put_parts(page: &mut Page, pinned: &mut Page, strip: Strip, view: &Page, after: &Page) -> bool {
    let new = |id: &str| {
        let mut widgets = after.strip.iter();
        widgets.find(|widget| widget.item.id == id)
    };
    let is_whole = |(id, part): (&str, Stretch)| new(id).is_some_and(|w| w.width == part.width);
    if !parts(view).all(is_whole) {
        return false;
    }
    let dials = after.strip.iter().flat_map(|widget| &widget.dials);
    let blocks = view.blocks.iter().filter_map(|block| block.dial.as_ref());
    let taken: Vec<u8> = dials.chain(blocks).copied().collect();
    let shift = |widgets: &mut Vec<Widget>, from: u32, to: u32| {
        for widget in widgets {
            let below = strip::dials_below(strip, widget.x, widget.width);
            widget.x = to + (widget.x - from);
            // Only those that were linked because they are below.
            if widget.dials == below {
                widget.dials = strip::dials_below(strip, widget.x, widget.width);
                widget.dials.retain(|dial| !taken.contains(dial));
            }
        }
    };
    for page in [page, pinned] {
        for widget in &mut page.strip {
            let id = &widget.item.id;
            let was = view.strip.iter().find(|widget| widget.item.id == *id);
            let Some((was, new)) = was.zip(new(id)) else {
                continue;
            };
            (widget.x, widget.width) = (new.x, new.width);
            if was.dials != new.dials {
                // Links of something pinned can be hidden on this page. Those stay.
                widget.dials.retain(|dial| !was.dials.contains(dial));
                widget.dials.extend(&new.dials);
                widget.dials.sort_unstable();
                widget.dials.dedup();
            }
        }
        page.strip.sort_by_key(|widget| widget.x);
        for show in &mut page.shows {
            let place = show.strip.as_mut().zip(new(&show.id));
            if let Some((part, new)) = place.filter(|(part, new)| part.x != new.x) {
                let from = std::mem::replace(&mut part.x, new.x);
                for slide in &mut show.slides {
                    shift(&mut slide.strip, from, new.x);
                }
            }
        }
        for block in &mut page.blocks {
            let place = block.strip.as_mut().zip(new(&block.id));
            if let Some((part, new)) = place.filter(|(part, new)| part.x != new.x) {
                let from = std::mem::replace(&mut part.x, new.x);
                for branch in &mut block.branches {
                    shift(&mut branch.strip, from, new.x);
                }
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use usrdeck_core::block::Branch;
    use usrdeck_core::show::Slide;

    use super::*;
    use crate::document::new_profile;
    use crate::shown::{Open, fold};
    use crate::spot::tests::item;

    fn show(id: &str, keys: &[u8]) -> Show {
        let slide = |slide: u8| Slide {
            keys: keys
                .iter()
                .map(|key| (*key, item(&format!("{id}{slide}{key}"))))
                .collect(),
            ..Slide::default()
        };
        Show {
            id: id.into(),
            keys: keys.into(),
            slides: vec![slide(1), slide(2)],
            ..Show::default()
        }
    }

    fn widget(id: &str, x: u32, width: u32, dials: &[u8]) -> Widget {
        Widget {
            x,
            width,
            dials: dials.into(),
            item: item(id),
        }
    }

    fn part(id: &str, x: u32, width: u32, dials: &[u8]) -> Block {
        let branch = |name: &str| Branch {
            id: name.into(),
            strip: vec![widget(&format!("{id}{name}"), x, width, dials)],
            ..Branch::default()
        };
        Block {
            id: id.into(),
            strip: Some(Stretch { x, width }),
            branches: vec![branch("1"), branch("2")],
            ..Block::default()
        }
    }

    fn profile(page: Page) -> Profile {
        let mut profile = new_profile("One".into());
        profile.pages = vec![Page {
            id: "p".into(),
            ..page
        }];
        profile
    }

    fn run(profile: &mut Profile, step: Step) -> bool {
        let view = fold(
            profile,
            &profile.pages[0],
            &Open::default(),
            Shape::default().grid(),
        );
        let mut after = profile.clone();
        let is_done = apply(&mut after, "p", &view, Shape::default(), &step);
        if is_done {
            *profile = after;
        }
        is_done
    }

    fn keys(keys: &[u8], by: (i32, i32), copy: bool) -> Step {
        Step::Keys {
            keys: keys.into(),
            by,
            copy,
        }
    }

    fn slide_keys(show: &Show, slide: usize) -> Vec<(u8, &str)> {
        let keys = show.slides[slide].keys.iter();
        keys.map(|(key, item)| (*key, item.id.as_str())).collect()
    }

    #[test]
    fn a_slideshow_moves_with_all_slides() {
        let mut one = profile(Page {
            keys: [(1, item("a")), (6, item("b"))].into(),
            shows: vec![show("s", &[0, 4])],
            ..Page::default()
        });
        assert!(run(&mut one, keys(&[4], (1, 0), false)));
        let page = &one.pages[0];
        assert_eq!(page.shows[0].keys, [1, 5]);
        assert_eq!(slide_keys(&page.shows[0], 1), [(1, "s20"), (5, "s24")]);
        // What was in the way has its place now.
        assert_eq!(page.keys[&0].id, "a");
        assert_eq!(page.keys[&6].id, "b");
        // Not over the edge.
        assert!(!run(&mut one, keys(&[1], (0, 1), false)));
        assert!(!run(&mut one, keys(&[1], (3, 0), false)));
    }

    #[test]
    fn two_slideshows_change_places_whole() {
        let mut one = profile(Page {
            shows: vec![
                show("s", &[0, 1]),
                show("t", &[4, 5]),
                show("u", &[2, 3, 6]),
            ],
            ..Page::default()
        });
        assert!(run(&mut one, keys(&[0], (0, 1), false)));
        let shows = &one.pages[0].shows;
        assert_eq!(
            (&*shows[0].keys, &*shows[1].keys),
            (&[4, 5][..], &[0, 1][..])
        );
        assert_eq!(slide_keys(&shows[1], 0), [(0, "t14"), (1, "t15")]);
        // Nothing is torn apart.
        assert!(!run(&mut one, keys(&[4], (2, 0), false)));
        assert!(!run(&mut one, keys(&[4], (1, 0), false)));
    }

    #[test]
    fn a_long_row_moves_by_one() {
        let mut one = profile(Page {
            keys: [(3, item("a"))].into(),
            shows: vec![show("s", &[0, 1, 2])],
            ..Page::default()
        });
        assert!(run(&mut one, keys(&[0], (1, 0), false)));
        assert_eq!(one.pages[0].shows[0].keys, [1, 2, 3]);
        assert_eq!(one.pages[0].keys[&0].id, "a");
    }

    #[test]
    fn copies_have_new_ids() {
        let mut one = profile(Page {
            keys: [(5, item("a"))].into(),
            shows: vec![show("s", &[0, 1])],
            ..Page::default()
        });
        assert!(run(&mut one, keys(&[0], (0, 1), true)));
        let page = &one.pages[0];
        assert!(page.keys.is_empty());
        assert_eq!(page.shows[1].keys, [4, 5]);
        let ids: HashSet<&str> = page.items().map(|item| item.id.as_str()).collect();
        assert_eq!(ids.len(), 8);
        assert_ne!(page.shows[0].id, page.shows[1].id);
        // Not over itself or something else.
        assert!(!run(&mut one, keys(&[0], (1, 0), true)));
        assert!(!run(&mut one, keys(&[0], (0, 1), true)));
    }

    #[test]
    fn what_is_pinned_stays_pinned() {
        let mut one = profile(Page {
            keys: [(1, item("a")), (2, item("b"))].into(),
            ..Page::default()
        });
        one.pinned.shows = vec![show("s", &[0])];
        one.pinned.keys = [(2, item("hidden"))].into();
        assert!(run(&mut one, keys(&[0], (1, 0), false)));
        assert_eq!(one.pinned.shows[0].keys, [1]);
        assert_eq!(one.pages[0].keys[&0].id, "a");
        assert!(run(&mut one, keys(&[1], (1, 0), false)));
        assert_eq!(one.pages[0].keys[&1].id, "b");
        assert_eq!(one.pinned.keys[&2].id, "hidden");
    }

    #[test]
    fn parts_of_the_strip_move_and_swap() {
        let mut one = profile(Page {
            strip: vec![widget("w", 400, 200, &[2])],
            blocks: vec![part("b", 0, 200, &[0])],
            ..Page::default()
        });
        let step = |x: i64| Step::Strip {
            id: "b".into(),
            x,
            snap: true,
            copy: false,
        };
        assert!(run(&mut one, step(605)));
        let block = &one.pages[0].blocks[0];
        assert_eq!(block.strip.unwrap().x, 600);
        assert_eq!(block.branches[1].strip[0].x, 600);
        assert_eq!(block.branches[1].strip[0].dials, [3]);
        let swap = Step::Swap {
            one: "w".into(),
            other: "b".into(),
        };
        assert!(run(&mut one, swap));
        let page = &one.pages[0];
        assert_eq!((page.strip[0].x, &*page.strip[0].dials), (600, &[3][..]));
        assert_eq!(page.blocks[0].strip.unwrap().x, 400);
        assert_eq!(page.blocks[0].branches[0].strip[0].dials, [2]);
        let copy = Step::Strip {
            id: "b".into(),
            x: 0,
            snap: true,
            copy: true,
        };
        assert!(run(&mut one, copy));
        let page = &one.pages[0];
        assert_eq!(page.blocks[1].strip.unwrap().x, 0);
        assert_ne!(page.blocks[1].branches[0].id, page.blocks[0].branches[0].id);
    }

    #[test]
    fn a_part_keeps_its_width() {
        let mut one = profile(Page {
            strip: vec![widget("w", 300, 200, &[])],
            blocks: vec![part("b", 0, 300, &[])],
            ..Page::default()
        });
        one.pages[0].strip.push(widget("v", 700, 100, &[]));
        let step = Step::Strip {
            id: "b".into(),
            x: 500,
            snap: true,
            copy: false,
        };
        assert!(!run(&mut one, step));
    }

    #[test]
    fn dials_change_places_with_their_links() {
        let mut block = part("b", 0, 0, &[]);
        block.strip = None;
        block.dial = Some(0);
        let mut one = profile(Page {
            strip: vec![widget("w", 200, 200, &[1])],
            blocks: vec![block],
            ..Page::default()
        });
        let step = |copy| Step::Dial {
            from: 0,
            to: 1,
            copy,
        };
        assert!(run(&mut one, step(false)));
        assert_eq!(one.pages[0].blocks[0].dial, Some(1));
        assert_eq!(one.pages[0].strip[0].dials, [0]);
        assert!(run(
            &mut one,
            Step::Dial {
                from: 1,
                to: 0,
                copy: true
            }
        ));
        assert_eq!(one.pages[0].blocks[1].dial, Some(0));
        assert!(one.pages[0].strip[0].dials.is_empty());
    }
}
