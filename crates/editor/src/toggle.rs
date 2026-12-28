// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Toggles: slideshows with one slide for off and one for on. Most of them do the same in both, so
//! a change of what they do goes to the other slide as well.

use std::collections::HashSet;

use usrdeck_core::model::Item;
use usrdeck_core::show::{Show, Slide};

use crate::shown::Open;
use crate::spot::new_id;

pub fn is_toggle(show: &Show) -> bool {
    !show.runs.is_no() && show.slides.len() == 2
}

fn does_the_same(one: &Item, other: &Item) -> bool {
    let extras = one.extras.iter().zip(&other.extras);
    one.action == other.action
        && one.settings == other.settings
        && one.menu == other.menu
        && one.extras.len() == other.extras.len()
        && extras
            .into_iter()
            .all(|(one, other)| one.when == other.when && does_the_same(&one.item, &other.item))
}

/// Items in the same places, as far as both slides have one there.
fn is_same(one: &Slide, other: &Slide) -> bool {
    one.keys.keys().eq(other.keys.keys())
        && one.strip.len() == other.strip.len()
        && one
            .items()
            .zip(other.items())
            .all(|(one, other)| does_the_same(one, other))
}

/// Whether on and off do the same.
pub fn does_one_thing(show: &Show) -> bool {
    matches!(show.slides.as_slice(), [off, on] if is_same(off, on))
}

/// The ids and the look stay.
fn copy_what_it_does(from: &Item, to: &mut Item) {
    let mut ids = std::mem::take(&mut to.extras)
        .into_iter()
        .map(|extra| extra.item.id);
    let extras = from.extras.iter().map(|extra| {
        let mut extra = extra.clone();
        extra.item.id = ids.next().unwrap_or_else(new_id);
        extra
    });
    to.extras = extras.collect();
    to.action.clone_from(&from.action);
    to.settings.clone_from(&from.settings);
    to.menu.clone_from(&from.menu);
}

fn with_new_ids(mut item: Item) -> Item {
    item.id = new_id();
    for extra in &mut item.extras {
        extra.item.id = new_id();
    }
    item
}

/// Makes the other slide do what this one does.
pub fn copy_to_other(show: &mut Show, from: usize) {
    let [off, on] = show.slides.as_mut_slice() else {
        return;
    };
    let (from, to) = if from == 0 { (off, on) } else { (on, off) };
    to.keys.retain(|key, _| from.keys.contains_key(key));
    for (key, item) in &from.keys {
        match to.keys.get_mut(key) {
            Some(other) => copy_what_it_does(item, other),
            None => {
                to.keys.insert(*key, with_new_ids(item.clone()));
            }
        }
    }
    let mut old = std::mem::take(&mut to.strip).into_iter();
    let widgets = from.strip.iter().map(|widget| {
        let mut new = widget.clone();
        new.item = match old.next() {
            Some(mut other) => {
                copy_what_it_does(&widget.item, &mut other.item);
                other.item
            }
            None => with_new_ids(widget.item.clone()),
        };
        new
    });
    to.strip = widgets.collect();
}

/// After a change of the open slides. `apart`: toggles that shall do two things from now on.
pub fn follow(before: &[Show], shows: &mut Vec<Show>, open: &Open, apart: &HashSet<String>) {
    shows.retain_mut(|show| {
        let old = before.iter().find(|old| old.id == show.id);
        let Some(old) = old.filter(|old| is_toggle(old) && is_toggle(show)) else {
            return true;
        };
        if !does_one_thing(old) || apart.contains(&show.id) {
            return true;
        }
        let at = open.slide(&show.id).min(1);
        // Whoever deletes the item does not want to press twice for that.
        if show.slides[at].items().next().is_none() && old.slides[at].items().next().is_some() {
            return false;
        }
        if !does_one_thing(show) {
            copy_to_other(show, at);
        }
        true
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spot::tests::item;
    use usrdeck_core::show::Runs;

    fn show() -> Show {
        let mut slide = Slide::default();
        slide.keys.insert(3, item("a"));
        Show::toggle(slide, new_id)
    }

    #[test]
    fn on_does_what_off_does_until_they_are_apart() {
        let before = vec![show()];
        assert!(is_toggle(&before[0]) && does_one_thing(&before[0]));
        let mut open = Open::default();
        let id = before[0].id.clone();
        open.slides.insert(id.clone(), 1);

        let mut shows = before.clone();
        let on = shows[0].slides[1].keys.get_mut(&3).unwrap();
        on.action = "x/other".into();
        on.look.title = Some("On".into());
        let changed = shows.clone();
        follow(&before, &mut shows, &open, &HashSet::new());
        let off = &shows[0].slides[0].keys[&3];
        assert_eq!((off.action.as_str(), &off.look.title), ("x/other", &None));
        assert_eq!(off.id, "a");

        let mut shows = changed.clone();
        follow(&before, &mut shows, &open, &HashSet::from([id]));
        assert_eq!(shows, changed);

        // Two different things stay what they are.
        let mut shows = changed.clone();
        shows[0].slides[1].keys.get_mut(&3).unwrap().action = "x/third".into();
        let third = shows.clone();
        follow(&changed, &mut shows, &open, &HashSet::new());
        assert_eq!(shows, third);
    }

    #[test]
    fn without_its_item_it_is_gone() {
        let before = vec![show()];
        let mut shows = before.clone();
        shows[0].slides[0].keys.clear();
        follow(&before, &mut shows, &Open::default(), &HashSet::new());
        assert!(shows.is_empty());
        // A slideshow has empty slides.
        let mut before = before;
        before[0].runs = Runs::No;
        let mut shows = before.clone();
        shows[0].slides[0].keys.clear();
        follow(&before, &mut shows, &Open::default(), &HashSet::new());
        assert_eq!(shows.len(), 1);
    }
}
