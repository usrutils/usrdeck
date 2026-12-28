// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Folders, which are pages inside of other pages, and what is pinned to all pages.

use std::collections::HashSet;

use crate::block::Block;
use crate::model::{Item, Page, Profile};
use crate::show::Show;
use crate::span::Grid;

impl Profile {
    pub fn page(&self, id: &str) -> Option<&Page> {
        self.pages.iter().find(|page| page.id == id)
    }

    /// The pages next to this one, and the page itself: in the same folder, or outside of all.
    pub fn level(&self, page: &Page) -> impl Iterator<Item = &Page> {
        let parent = page.parent.clone();
        self.pages
            .iter()
            .filter(move |other| other.parent == parent)
    }

    /// The way to a page, from the outermost one to the page itself.
    pub fn path(&self, page: &str) -> Vec<&Page> {
        let mut path: Vec<&Page> = Vec::new();
        let mut next = self.page(page);
        // A loop ends where it would start again.
        while let Some(page) = next.filter(|page| path.iter().all(|other| other.id != page.id)) {
            path.push(page);
            next = page.parent.as_deref().and_then(|id| self.page(id));
        }
        path.reverse();
        path
    }

    /// The ids of all pages inside of a folder, at any depth, without the folder.
    pub fn inside(&self, folder: &str) -> HashSet<&str> {
        let ids = self.pages.iter().map(|page| page.id.as_str());
        ids.filter(|id| *id != folder)
            .filter(|id| self.path(id).iter().any(|page| page.id == folder))
            .collect()
    }

    /// The pages, and then what is pinned.
    pub fn all_pages(&self) -> impl Iterator<Item = &Page> {
        self.pages.iter().chain([&self.pinned])
    }

    pub fn all_pages_mut(&mut self) -> impl Iterator<Item = &mut Page> {
        self.pages.iter_mut().chain([&mut self.pinned])
    }

    /// Finds an item, an extra or a button of a menu, also a pinned one.
    pub fn find(&self, id: &str) -> Option<&Item> {
        self.all_pages().find_map(|page| page.find(id))
    }

    pub fn find_mut(&mut self, id: &str) -> Option<&mut Item> {
        self.all_pages_mut().find_map(|page| page.find_mut(id))
    }

    /// The page as the deck shows it, with pinned items in free places and the open slides. Of
    /// blocks it has the branches without a condition.
    pub fn as_shown(&self, page: &Page, grid: Grid, slide: impl Fn(&Show) -> usize) -> Page {
        self.as_shown_with(page, grid, slide, Block::otherwise)
    }

    /// The same with these branches.
    pub fn as_shown_with(
        &self,
        page: &Page,
        grid: Grid,
        slide: impl Fn(&Show) -> usize,
        branch: impl Fn(&Block) -> Option<usize>,
    ) -> Page {
        let all = page.with_pinned(&self.pinned, grid);
        let open = |show: &Show| match all.block(&show.id) {
            Some(block) => block.slide(branch(block)),
            None => slide(show),
        };
        all.with_blocks(&self.pinned, grid, &branch)
            .with_slides(open)
    }
}

impl Page {
    /// Whether nothing is on it.
    pub fn is_empty(&self) -> bool {
        self.items().next().is_none() && self.shows.is_empty() && self.blocks.is_empty()
    }

    /// Fills free places with what is pinned. What the page has itself always wins, also the
    /// empty spaces of its slideshows and the keys that an item covers on this deck. Those of its
    /// blocks are filled by `with_blocks`.
    #[must_use]
    pub fn with_pinned(&self, pinned: &Self, grid: Grid) -> Self {
        let mut page = self.clone();
        let spread = self.spread(grid);
        let is_key_free = |key: u8| self.is_key_free(key) && !spread.is_covered(key);
        for show in &pinned.shows {
            let is_free = show.keys.iter().all(|key| is_key_free(*key))
                && show
                    .strip
                    .is_none_or(|strip| self.is_free(strip.x, strip.width, None));
            if is_free {
                page.shows.push(show.clone());
            }
        }
        for block in &pinned.blocks {
            let is_free = block.keys.iter().all(|key| is_key_free(*key))
                && block
                    .strip
                    .is_none_or(|strip| self.is_free(strip.x, strip.width, None))
                && block.dial.is_none_or(|dial| {
                    self.dial(dial).is_none() && self.block_on_dial(dial).is_none()
                })
                && !(block.background
                    && (self.strip_background.is_some() || self.block_behind().is_some()));
            if is_free {
                page.blocks.push(block.clone());
            }
        }
        for (key, item) in &pinned.keys {
            if is_key_free(*key) {
                page.keys.insert(*key, item.clone());
            }
        }
        for widget in &pinned.strip {
            if self.is_free(widget.x, widget.width, None) {
                let mut widget = widget.clone();
                widget.dials.retain(|dial| self.dial(*dial).is_none());
                page.strip.push(widget);
            }
        }
        for (dial, item) in &pinned.dials {
            if self.dial(*dial).is_none() {
                page.dials.insert(*dial, item.clone());
            }
        }
        if page.strip_background.is_none() {
            page.strip_background.clone_from(&pinned.strip_background);
        }
        page
    }

    pub fn is_key_free(&self, key: u8) -> bool {
        !self.keys.contains_key(&key)
            && self.show_on_key(key).is_none()
            && self.block_on_key(key).is_none()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::model::{FORMAT, Look, Widget};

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

    fn page(id: &str, parent: Option<&str>) -> Page {
        Page {
            id: id.into(),
            parent: parent.map(Into::into),
            ..Page::default()
        }
    }

    fn profile(pages: Vec<Page>) -> Profile {
        Profile {
            format: FORMAT,
            id: "test".into(),
            name: "Test".into(),
            pages,
            pinned: Page::default(),
            soundboards: Vec::new(),
        }
    }

    #[test]
    fn folders_have_levels_and_paths() {
        let profile = profile(vec![
            page("a", None),
            page("b", None),
            page("folder", Some("a")),
            page("deep", Some("folder")),
        ]);
        let ids = |pages: Vec<&Page>| -> Vec<String> {
            pages.into_iter().map(|page| page.id.clone()).collect()
        };
        let level = |id: &str| ids(profile.level(profile.page(id).unwrap()).collect());
        assert_eq!(level("a"), ["a", "b"]);
        assert_eq!(level("deep"), ["deep"]);
        assert_eq!(ids(profile.path("deep")), ["a", "folder", "deep"]);
        assert_eq!(profile.inside("a"), HashSet::from(["folder", "deep"]));
        assert!(profile.inside("b").is_empty());
    }

    #[test]
    fn a_loop_ends() {
        let profile = profile(vec![page("a", Some("b")), page("b", Some("a"))]);
        assert_eq!(profile.path("a").len(), 2);
    }

    #[test]
    fn pinned_items_fill_only_free_places() {
        let widget = |id: &str, x, width, dials: &[u8]| Widget {
            x,
            width,
            dials: dials.into(),
            item: item(id),
        };
        let own = Page {
            keys: [(0, item("own"))].into(),
            strip: vec![widget("own-widget", 0, 300, &[2])],
            shows: vec![Show {
                id: "show".into(),
                keys: vec![5],
                ..Show::default()
            }],
            ..page("a", None)
        };
        let mut profile = profile(vec![own]);
        profile.pinned = Page {
            keys: [0, 1, 5]
                .map(|key| (key, item(&format!("key-{key}"))))
                .into(),
            dials: [(0, item("dial-0")), (2, item("dial-2"))].into(),
            strip: vec![
                widget("covered", 200, 200, &[]),
                widget("free", 400, 200, &[2, 3]),
            ],
            strip_background: Some(item("behind")),
            ..Page::default()
        };
        let shown = profile.as_shown(&profile.pages[0], Grid::default(), |_| 0);
        let ids: Vec<_> = shown.items().map(|item| item.id.as_str()).collect();
        assert_eq!(
            ids,
            ["own", "key-1", "dial-0", "own-widget", "free", "behind"]
        );
        assert_eq!(shown.dial(2).unwrap().id, "own-widget");
        assert_eq!(shown.dial(3).unwrap().id, "free");
        assert_eq!(profile.find("covered").unwrap().id, "covered");
    }
}
