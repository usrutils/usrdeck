// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Slideshows: spaces of a page that take turns in showing several sets of items or pictures.

use std::collections::BTreeMap;
use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::draw::ACCENT;
use crate::model::{Gesture, Item, Page, Widget, by_number};

/// These spaces belong to the slideshow. No other item of the page can be there.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Show {
    /// Unique in the profile.
    pub id: String,
    pub name: String,
    pub keys: Vec<u8>,
    pub strip: Option<Stretch>,
    /// Seconds until the next slide. None: only by hand.
    pub every: Option<u32>,
    /// What goes to the next slide, on every slide. It wins over what the items do with it, but
    /// not while there is only one slide. `Press`: a key, or a dial or key that belongs to a
    /// widget. `Tap`: a short tap on the strip. Others are ignored.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changes_on: Vec<Gesture>,
    /// With `changes_on`: whether that press also reaches the item that is shown.
    #[serde(skip_serializing_if = "Runs::is_no")]
    pub runs: Runs,
    pub change: Change,
    pub slides: Vec<Slide>,
}

/// What makes a toggle of a slideshow: a press runs the action of the open slide and goes on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Runs {
    /// The press only changes the slide.
    #[default]
    No,
    /// A short press runs the action when it ends. A long one only changes the slide, for when
    /// the picture is wrong.
    Short,
    /// The action is held as long as the key, and the slide changes after that.
    Held,
}

impl Runs {
    pub fn is_no(&self) -> bool {
        *self == Self::No
    }
}

/// A part of the touch strip.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stretch {
    pub x: u32,
    pub width: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Slide {
    /// Only on keys of the slideshow.
    #[serde(deserialize_with = "by_number")]
    pub keys: BTreeMap<u8, Item>,
    /// Only inside its part of the strip. `Widget::x` counts from the start of the whole strip.
    pub strip: Vec<Widget>,
    /// The path of one picture for all spaces together, behind the items. It shows through items
    /// without a `Look::background`.
    pub picture: Option<String>,
    /// Seconds until the next slide, in place of `Show::every`. It does nothing in a slideshow
    /// that changes only by hand.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stay: Option<u32>,
}

/// How one slide becomes the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Change {
    pub kind: ChangeKind,
    /// How long it takes. The daemon takes 2000 at most.
    pub ms: u32,
}

impl Default for Change {
    fn default() -> Self {
        Self {
            kind: ChangeKind::Fade,
            ms: 300,
        }
    }
}

/// Going back turns the directions around.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChangeKind {
    None,
    #[default]
    Fade,
    /// The new slide pushes the old one out to the left.
    SlideLeft,
    SlideRight,
    SlideUp,
    SlideDown,
    /// The new slide comes from the right and covers the old one.
    Cover,
    /// One space after the other fades, from the top left.
    KeyByKey,
    /// What both slides have moves, grows and changes its color. Everything else fades.
    Morph,
}

impl Stretch {
    pub fn range(self) -> Range<u32> {
        self.x..self.x.saturating_add(self.width)
    }
}

impl Show {
    /// The index can be one from before slides were removed.
    pub fn slide(&self, index: usize) -> Option<&Slide> {
        self.slides.get(index).or(self.slides.last())
    }

    /// Seconds until the slide after this one. None: only by hand.
    pub fn time_of(&self, index: usize) -> Option<u32> {
        let own = self.slide(index).and_then(|slide| slide.stay);
        self.every.map(|every| own.unwrap_or(every).max(1))
    }

    /// A toggle in the places of this slide, which is what "off" looks like. "On" starts with
    /// the same action. `new_id` is for the show and for everything on the second slide.
    pub fn toggle(slide: Slide, new_id: impl Fn() -> String) -> Self {
        let mut on = slide.clone();
        for item in on.items_mut() {
            item.id = new_id();
            for part in item.parts_mut() {
                part.id = new_id();
            }
        }
        let starts = slide.strip.iter().map(|widget| widget.x).min();
        let ends = slide.strip.iter().map(|widget| widget.x + widget.width);
        let strip = starts
            .zip(ends.max())
            .map(|(x, end)| Stretch { x, width: end - x });
        let mut changes_on = vec![Gesture::Press];
        changes_on.extend(strip.map(|_| Gesture::Tap));
        Self {
            id: new_id(),
            keys: slide.keys.keys().copied().collect(),
            strip,
            changes_on,
            runs: Runs::Short,
            change: Change {
                kind: ChangeKind::None,
                ms: 0,
            },
            slides: vec![slide, on],
            ..Self::default()
        }
    }

    /// Whether this changes the slide.
    pub fn listens_to(&self, gesture: Gesture) -> bool {
        self.slides.len() > 1 && self.changes_on.contains(&gesture)
    }

    /// The open slide. With a press for the next one, the items of a place share its links and
    /// dials, so nobody has to set them on each slide.
    fn shared(&self, index: usize) -> Option<Slide> {
        let mut slide = self.slide(index)?.clone();
        if self.changes_on.is_empty() {
            return Some(slide);
        }
        for (key, item) in &mut slide.keys {
            let same = self.slides.iter().filter_map(|slide| slide.keys.get(key));
            share_links(item, same);
        }
        if !self.runs.is_no() && index > 0 {
            self.show_that_it_is_on(&mut slide);
        }
        // With several widgets nobody knows which ones belong together.
        if let [widget] = slide.strip.as_mut_slice()
            && self.slides.iter().all(|slide| slide.strip.len() < 2)
        {
            let same = || self.slides.iter().flat_map(|slide| &slide.strip);
            share_links(&mut widget.item, same().map(|widget| &widget.item));
            if widget.dials.is_empty()
                && let Some(other) = same().find(|other| !other.dials.is_empty())
            {
                widget.dials.clone_from(&other.dials);
            }
        }
        Some(slide)
    }

    /// Whoever has not chosen another look for "on" still has to see it.
    fn show_that_it_is_on(&self, slide: &mut Slide) {
        let Some(off) = self.slides.first() else {
            return;
        };
        for (key, item) in &mut slide.keys {
            if off.keys.get(key).is_some_and(|off| off.look == item.look) {
                item.look.color = Some(ACCENT.into());
            }
        }
        for (widget, off) in slide.strip.iter_mut().zip(&off.strip) {
            if off.item.look == widget.item.look {
                widget.item.look.color = Some(ACCENT.into());
            }
        }
    }

    fn overlaps(&self, x: u32, width: u32) -> bool {
        self.strip
            .is_some_and(|own| x < own.range().end && own.x < x.saturating_add(width))
    }
}

fn share_links<'a>(item: &mut Item, mut same: impl Iterator<Item = &'a Item>) {
    if item.links.is_empty()
        && let Some(other) = same.find(|other| !other.links.is_empty())
    {
        item.links.clone_from(&other.links);
    }
}

impl Slide {
    pub fn items(&self) -> impl Iterator<Item = &Item> {
        let widgets = self.strip.iter().map(|widget| &widget.item);
        self.keys.values().chain(widgets)
    }

    pub fn items_mut(&mut self) -> impl Iterator<Item = &mut Item> {
        let widgets = self.strip.iter_mut().map(|widget| &mut widget.item);
        self.keys.values_mut().chain(widgets)
    }
}

impl Page {
    pub fn show(&self, id: &str) -> Option<&Show> {
        self.shows.iter().find(|show| show.id == id)
    }

    /// The slideshow that has this key.
    pub fn show_on_key(&self, key: u8) -> Option<&Show> {
        self.shows.iter().find(|show| show.keys.contains(&key))
    }

    /// The slideshow at a place on the strip.
    pub fn show_at(&self, x: u32) -> Option<&Show> {
        self.shows.iter().find(|show| show.overlaps(x, 1))
    }

    /// Whether a slideshow has something of these columns. `except` is the one being moved.
    pub(crate) fn is_shown_on(&self, x: u32, width: u32, except: Option<&str>) -> bool {
        self.shows
            .iter()
            .any(|show| Some(show.id.as_str()) != except && show.overlaps(x, width))
    }

    /// The page as it looks now, with the items of the open slides in their places and without
    /// slideshows. `open` tells the index of the slide.
    #[must_use]
    pub fn with_slides(&self, open: impl Fn(&Show) -> usize) -> Self {
        let mut page = Self {
            shows: Vec::new(),
            ..self.clone()
        };
        for show in &self.shows {
            page.keys.retain(|key, _| !show.keys.contains(key));
            page.strip
                .retain(|widget| !show.overlaps(widget.x, widget.width));
            if let Some(slide) = show.shared(open(show)) {
                let keys = slide.keys.into_iter();
                page.keys
                    .extend(keys.filter(|(key, _)| show.keys.contains(key)));
                // In front, because the first widget with a dial gets it.
                page.strip.splice(0..0, slide.strip);
            }
        }
        page
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::model::{Link, Look};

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
        let slide = |key: &str, widget: &str| Slide {
            keys: [(1, item(key))].into(),
            strip: vec![Widget {
                x: 400,
                width: 100,
                dials: vec![2],
                item: item(widget),
            }],
            picture: None,
            stay: None,
        };
        Page {
            keys: [(0, item("fixed"))].into(),
            shows: vec![Show {
                id: "show".into(),
                keys: vec![1, 2],
                strip: Some(Stretch { x: 400, width: 400 }),
                every: Some(5),
                slides: vec![slide("a", "b"), slide("c", "d")],
                ..Show::default()
            }],
            ..Page::default()
        }
    }

    #[test]
    fn only_the_open_slide_is_there() {
        let page = page();
        let ids = |page: &Page| -> Vec<String> { page.items().map(|i| i.id.clone()).collect() };
        assert_eq!(ids(&page.with_slides(|_| 0)), ["fixed", "a", "b"]);
        let second = page.with_slides(|_| 9);
        assert_eq!(ids(&second), ["fixed", "c", "d"]);
        assert_eq!(second.dial(2).unwrap().id, "d");
        assert_eq!(ids(&page), ["fixed", "a", "b", "c", "d"]);
    }

    #[test]
    fn a_slide_can_have_its_own_time() {
        let mut show = page().shows.remove(0);
        show.slides[1].stay = Some(20);
        assert_eq!(
            [0, 1, 9].map(|at| show.time_of(at)),
            [Some(5), Some(20), Some(20)]
        );
        show.slides[0].stay = Some(0);
        assert_eq!(show.time_of(0), Some(1));
        show.every = None;
        assert_eq!(show.time_of(1), None);
        let text = serde_json::to_string(&show).unwrap();
        assert!(text.contains(r#""stay":20"#), "{text}");
        let old = r#"{"keys":{},"strip":[],"picture":null}"#;
        let old: Slide = serde_json::from_str(old).unwrap();
        assert_eq!(old, Slide::default());
        assert_eq!(
            serde_json::to_string(&old).unwrap().matches("stay").count(),
            0
        );
    }

    #[test]
    fn slides_share_what_belongs_to_the_place() {
        let mut page = page();
        page.shows[0].slides[0].keys.get_mut(&1).unwrap().links = vec![Link::Dial(0)];
        page.shows[0].slides[1].strip[0].dials.clear();
        let second = |page: &Page| {
            let page = page.with_slides(|_| 1);
            (page.dial(2).is_some(), page.keys[&1].links.len())
        };
        assert_eq!(second(&page), (false, 0));
        page.shows[0].changes_on = vec![Gesture::Press];
        assert_eq!(second(&page), (true, 1));
        assert!(page.shows[0].listens_to(Gesture::Press));
        assert!(!page.shows[0].listens_to(Gesture::Tap));

        let text = serde_json::to_string(&page.shows[0]).unwrap();
        assert!(text.contains(r#""changes_on":["press"]"#), "{text}");
        page.shows[0].changes_on.clear();
        let text = serde_json::to_string(&page.shows[0]).unwrap();
        assert!(!text.contains("changes_on"), "{text}");
        page.shows[0].slides.truncate(1);
        page.shows[0].changes_on = vec![Gesture::Press];
        assert!(!page.shows[0].listens_to(Gesture::Press));
    }

    #[test]
    fn a_toggle_has_the_same_action_twice() {
        let mut page = page();
        let slide = page.shows[0].slides[0].clone();
        let ids = std::cell::Cell::new(0);
        let new_id = || {
            ids.set(ids.get() + 1);
            format!("new-{}", ids.get())
        };
        let mut show = Show::toggle(slide.clone(), new_id);
        assert_eq!(show.slides[0], slide);
        assert_eq!(show.changes_on, [Gesture::Press, Gesture::Tap]);
        let ids: std::collections::BTreeSet<_> = show
            .slides
            .iter()
            .flat_map(Slide::items)
            .flat_map(Item::with_extras)
            .map(|item| item.id.clone())
            .collect();
        assert_eq!(ids.len(), 2 * slide.items().count());
        assert_eq!(serde_json::to_value(show.runs).unwrap(), "short");

        // Without a look of its own, "on" has the accent color. Any other look stays.
        page.shows = vec![show.clone()];
        let color = |page: &Page, index| {
            let page = page.with_slides(|_| index);
            page.keys[&1].look.color.clone()
        };
        assert_eq!(color(&page, 0), None);
        assert_eq!(color(&page, 1).as_deref(), Some(ACCENT));
        for item in show.slides[1].items_mut() {
            item.look.title = Some("On".into());
        }
        page.shows = vec![show];
        assert_eq!(color(&page, 1), None);
    }

    #[test]
    fn its_spaces_are_taken() {
        let page = page();
        assert!(page.is_free(0, 400, None));
        assert!(!page.is_free(300, 101, None));
        assert!(page.is_free(300, 200, Some("show")));
        assert_eq!(page.show_on_key(2).unwrap().id, "show");
        assert!(page.show_on_key(0).is_none());
        assert!(page.show_at(399).is_none() && page.show_at(799).is_some());
    }

    #[test]
    fn slides_are_saved_and_found() {
        let mut page = page();
        page.find_mut("d").unwrap().settings = Value::Bool(true);
        assert_eq!(page.find("d").unwrap().settings, Value::Bool(true));
        // As inside of a socket message, where numbers in keys are difficult.
        let value = serde_json::to_value(&page).unwrap();
        assert_eq!(serde_json::from_value::<Page>(value).unwrap(), page);
        let text = serde_json::to_string(&Page::default()).unwrap();
        assert!(!text.contains("shows"), "{text}");
    }
}
