// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The profiles as the editor sees them, with undo and redo.
//!
//! Every step keeps the whole list. Profiles that did not change are shared, so this is cheap,
//! and what has to be saved is simply what differs from the daemon.

use std::borrow::Cow;
use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use usrdeck_core::block::{Block, MOST_BRANCHES, Test};
use usrdeck_core::model::{FORMAT, Item, Look, Page, Profile};
use usrdeck_core::show::{Show, Stretch};

use crate::folders;
use crate::shown::{self, Open};
use crate::spot::{Shape, copy_of, new_id};
use crate::toggle;
use crate::whole::{self, Step};

const STEPS_KEPT: usize = 200;
/// Typing in one field is one step until there is a pause.
const PAUSE: Duration = Duration::from_millis(1200);

#[derive(Clone, Default)]
struct State {
    profiles: Vec<Arc<Profile>>,
    profile: String,
    page: String,
}

#[derive(Default)]
pub struct Document {
    now: State,
    /// What the daemon has.
    saved: HashMap<String, Arc<Profile>>,
    /// What is on its way to the daemon, the oldest first.
    sent: HashMap<String, Vec<Arc<Profile>>>,
    undo: Vec<State>,
    redo: Vec<State>,
    /// The field that made the last step, and when.
    last: Option<(String, Instant)>,
    /// The slides and branches that are open here.
    open: Open,
    /// Those that the deck shows.
    deck_open: Open,
    /// Toggles that get two actions, although both are still the same.
    apart: HashSet<String>,
    /// The open page with its slides and pinned items. Made when somebody looks.
    view: OnceCell<Option<Page>>,
    deck_view: RefCell<Option<Rc<Page>>>,
}

/// What the daemon has to do so that it has the same profiles.
#[derive(Debug, PartialEq)]
pub enum Change {
    Save(Arc<Profile>),
    Delete(String),
}

pub fn new_page(name: String) -> Page {
    Page {
        id: new_id(),
        name,
        ..Page::default()
    }
}

pub fn new_profile(name: String) -> Profile {
    Profile {
        format: FORMAT,
        id: new_id(),
        name,
        pages: vec![new_page("Page 1".into())],
        pinned: Page::default(),
    }
}

/// Copies with new ids for everything inside, since those must be unique. What leads from one of
/// these pages to another leads to the copy.
pub fn fresh_pages(pages: &[Page]) -> Vec<Page> {
    let ids: HashMap<&str, String> = pages
        .iter()
        .map(|page| (page.id.as_str(), new_id()))
        .collect();
    let copy = |page: &Page| {
        let mut page = page.clone();
        page.id = ids[page.id.as_str()].clone();
        if let Some(parent) = page.parent.as_deref().and_then(|parent| ids.get(parent)) {
            page.parent = Some(parent.clone());
        }
        for show in &mut page.shows {
            show.id = new_id();
        }
        renew_blocks(&mut page.blocks);
        for item in page.items_mut() {
            *item = copy_of(item);
            with_parts(item, &|item| {
                let goal = item.settings.get("page").and_then(|page| page.as_str());
                if let Some(goal) = goal.and_then(|goal| ids.get(goal)) {
                    item.settings["page"] = goal.as_str().into();
                }
            });
        }
        page
    };
    pages.iter().map(copy).collect()
}

pub fn renew_blocks(blocks: &mut [Block]) {
    for block in blocks {
        block.id = new_id();
        for test in block.tests_mut() {
            test.id = new_id();
        }
    }
}

fn make_fresh(profile: &mut Profile) {
    profile.pages = fresh_pages(&profile.pages);
    for item in profile.pinned.items_mut() {
        *item = copy_of(item);
    }
    for show in &mut profile.pinned.shows {
        show.id = new_id();
    }
    renew_blocks(&mut profile.pinned.blocks);
}

/// Also for extras and the buttons of menus, like `items`.
fn with_parts(item: &mut Item, change: &impl Fn(&mut Item)) {
    change(item);
    item.parts_mut().for_each(change);
}

fn for_all_items(profile: &mut Profile, change: impl Fn(&mut Item)) {
    let pages = profile.all_pages_mut();
    for item in pages.flat_map(Page::items_mut) {
        with_parts(item, &change);
    }
}

fn items(profile: &Profile) -> impl Iterator<Item = &Item> {
    let pages = profile.all_pages();
    pages.flat_map(Page::items).flat_map(Item::with_extras)
}

pub fn tests(profile: &Profile) -> impl Iterator<Item = &Test> {
    let blocks = profile.all_pages().flat_map(|page| &page.blocks);
    blocks.flat_map(Block::tests)
}

/// The actions of tests start with it. Those of items never have a space.
pub const TEST: &str = "test ";

/// So its settings are drawn, changed and allowed like those of an item.
pub fn item_of_test(test: &Test) -> Item {
    Item {
        id: test.id.clone(),
        action: format!("{TEST}{}", test.kind),
        settings: test.settings.clone(),
        look: Look::default(),
        extras: Vec::new(),
        menu: None,
        links: Vec::new(),
    }
}

impl Document {
    /// From the daemon, also after the connection came back. Unsaved changes stay.
    pub fn load(&mut self, profiles: Vec<Profile>) {
        let theirs: Vec<Arc<Profile>> = profiles.into_iter().map(Arc::new).collect();
        let is_first = self.now.profiles.is_empty();
        let mut merged = Vec::new();
        for profile in &theirs {
            let ours = self.now.profiles.iter().find(|p| p.id == profile.id);
            let was = self.saved.get(&profile.id);
            match (ours, was) {
                (Some(ours), Some(was)) if ours != was => merged.push(Arc::clone(ours)),
                // Deleted here, and the daemon does not know yet.
                (None, Some(_)) => {}
                _ => merged.push(Arc::clone(profile)),
            }
        }
        for ours in &self.now.profiles {
            let is_new = !self.saved.contains_key(&ours.id);
            if is_new && !merged.iter().any(|profile| profile.id == ours.id) {
                merged.push(Arc::clone(ours));
            }
        }
        self.sent.clear();
        self.saved = theirs
            .into_iter()
            .map(|profile| (profile.id.clone(), profile))
            .collect();
        self.now.profiles = merged;
        if is_first {
            self.sort();
        }
        self.settle();
    }

    fn sort(&mut self) {
        self.now
            .profiles
            .sort_by_key(|profile| profile.name.to_lowercase());
    }

    /// Makes sure that the open profile and page exist.
    fn settle(&mut self) {
        self.view.take();
        self.deck_view.take();
        if self.profile().is_none()
            && let Some(first) = self.now.profiles.first()
        {
            self.now.profile = first.id.clone();
        }
        if self.raw_page().is_none()
            && let Some(page) = self.profile().and_then(|profile| profile.pages.first())
        {
            self.now.page = page.id.clone();
        }
    }

    pub fn profiles(&self) -> &[Arc<Profile>] {
        &self.now.profiles
    }

    /// Also those that undo or redo can bring back.
    pub fn all_profiles(&self) -> Vec<Arc<Profile>> {
        let states = self.undo.iter().chain(&self.redo).chain([&self.now]);
        let profiles = states.flat_map(|state| &state.profiles);
        let mut all: Vec<Arc<Profile>> = Vec::new();
        for profile in profiles.chain(self.saved.values()) {
            if !all.iter().any(|known| Arc::ptr_eq(known, profile)) {
                all.push(Arc::clone(profile));
            }
        }
        all
    }

    /// Of any profile, also in extras. A test of a block looks like an item.
    pub fn item(&self, id: &str) -> Option<Cow<'_, Item>> {
        let mut profiles = self.now.profiles.iter();
        profiles.find_map(|profile| {
            let item = items(profile).find(|item| item.id == id).map(Cow::Borrowed);
            item.or_else(|| {
                let test = tests(profile).find(|test| test.id == id)?;
                Some(Cow::Owned(item_of_test(test)))
            })
        })
    }

    /// Of any profile, wherever it is. Returns whether something is different now.
    pub fn change_item(
        &mut self,
        field: Option<&str>,
        id: &str,
        change: impl FnOnce(&mut Item),
    ) -> bool {
        self.step(field, |state| {
            let mut profiles = state.profiles.iter_mut();
            let has_test = |profile: &Profile| tests(profile).any(|test| test.id == id);
            let profile = profiles
                .find(|profile| items(profile).any(|item| item.id == id) || has_test(profile));
            let Some(profile) = profile else { return };
            if has_test(profile) {
                let pages = Arc::make_mut(profile).all_pages_mut();
                let mut tests = pages
                    .flat_map(|page| &mut page.blocks)
                    .flat_map(Block::tests_mut);
                if let Some(test) = tests.find(|test| test.id == id) {
                    let mut item = item_of_test(test);
                    change(&mut item);
                    test.settings = item.settings;
                }
                return;
            }
            let mut pages = Arc::make_mut(profile).all_pages_mut();
            if let Some(item) = pages.find_map(|page| page.find_mut(id)) {
                change(item);
            }
        })
    }

    /// What the daemon has.
    pub fn saved(&self, profile: &str) -> Option<&Arc<Profile>> {
        self.saved.get(profile)
    }

    pub fn profile(&self) -> Option<&Arc<Profile>> {
        let mut profiles = self.now.profiles.iter();
        profiles.find(|profile| profile.id == self.now.profile)
    }

    fn raw_page(&self) -> Option<&Page> {
        self.profile()?.page(&self.now.page)
    }

    /// The open page as it looks, with its slides and what is pinned.
    pub fn page(&self) -> Option<&Page> {
        let view = self.view.get_or_init(|| {
            let page = self.raw_page()?;
            Some(shown::fold(self.profile()?, page, &self.open))
        });
        view.as_ref()
    }

    /// A page as the daemon has it. Its pictures show that one.
    pub fn saved_page(&self, profile: &str, page: &str) -> Option<Rc<Page>> {
        let known = self.deck_view.borrow().clone();
        if let Some(known) = known.filter(|known| known.id == page) {
            return Some(known);
        }
        let profile = self.saved.get(profile)?;
        let view = shown::fold(profile, profile.page(page)?, &self.deck_open);
        let view = Rc::new(view);
        *self.deck_view.borrow_mut() = Some(Rc::clone(&view));
        Some(view)
    }

    pub fn open_slide(&self, show: &str) -> usize {
        self.open.slide(show)
    }

    pub fn go_to_slide(&mut self, show: &str, index: usize) {
        self.open.slides.insert(show.into(), index);
        self.last = None;
        self.view.take();
    }

    pub fn deck_has_slide(&mut self, show: &str, index: usize) {
        self.deck_open.slides.insert(show.into(), index);
        self.deck_view.take();
    }

    /// None: nothing fits.
    pub fn open_branch(&self, block: &Block) -> Option<usize> {
        self.open.branch(block)
    }

    pub fn go_to_branch(&mut self, block: &str, open: Option<usize>) {
        self.open.branches.insert(block.into(), open);
        self.last = None;
        self.view.take();
    }

    pub fn deck_has_branch(&mut self, block: &str, open: Option<usize>) {
        self.deck_open.branches.insert(block.into(), open);
        self.deck_view.take();
    }

    /// A block with its branches, on the open page or pinned.
    pub fn block(&self, id: &str) -> Option<&Block> {
        let pinned = self.profile().and_then(|profile| profile.pinned.block(id));
        self.raw_page()?.block(id).or(pinned)
    }

    pub fn change_block(&mut self, field: Option<&str>, id: &str, change: impl FnOnce(&mut Block)) {
        let open = self.now.page.clone();
        self.change_profile(field, |profile| {
            let page = profile.pages.iter_mut().filter(|page| page.id == open);
            let pages = page.chain([&mut profile.pinned]);
            let mut blocks = pages.flat_map(|page| &mut page.blocks);
            if let Some(block) = blocks.find(|block| block.id == id) {
                change(block);
            }
        });
    }

    /// A slideshow with its slides, on the open page or pinned.
    pub fn show(&self, id: &str) -> Option<&Show> {
        let pinned = self.profile().and_then(|profile| profile.pinned.show(id));
        self.raw_page()?.show(id).or(pinned)
    }

    pub fn is_apart(&self, toggle: &str) -> bool {
        self.apart.contains(toggle)
    }

    pub fn set_apart(&mut self, toggle: &str, is_apart: bool) {
        if is_apart {
            self.apart.insert(toggle.into());
        } else {
            self.apart.remove(toggle);
        }
    }

    pub fn change_show(&mut self, field: Option<&str>, id: &str, change: impl FnOnce(&mut Show)) {
        let open = self.now.page.clone();
        self.change_profile(field, |profile| {
            let page = profile.pages.iter_mut().filter(|page| page.id == open);
            let pages = page.chain([&mut profile.pinned]);
            let mut shows = pages.flat_map(|page| &mut page.shows);
            if let Some(show) = shows.find(|show| show.id == id) {
                change(show);
            }
        });
    }

    /// Returns whether another page is open now.
    pub fn open(&mut self, profile: &str, page: Option<&str>) -> bool {
        let before = (self.now.profile.clone(), self.now.page.clone());
        if self.now.profiles.iter().any(|other| other.id == profile) {
            self.now.profile = profile.into();
        }
        if let Some(page) = page {
            self.now.page = page.into();
        }
        self.settle();
        self.last = None;
        before != (self.now.profile.clone(), self.now.page.clone())
    }

    /// Changes something as one step. Steps in a row with the same `field` become one.
    fn step(&mut self, field: Option<&str>, change: impl FnOnce(&mut State)) -> bool {
        let before = self.now.clone();
        change(&mut self.now);
        if self.now.profiles == before.profiles {
            return false;
        }
        let now = Instant::now();
        let goes_on = field.is_some_and(|field| {
            self.last
                .as_ref()
                .is_some_and(|(last, at)| last == field && now - *at < PAUSE)
        });
        if !goes_on {
            self.undo.push(before);
            if self.undo.len() > STEPS_KEPT {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last = field.map(|field| (field.into(), now));
        self.settle();
        true
    }

    pub fn change_profile<T>(
        &mut self,
        field: Option<&str>,
        change: impl FnOnce(&mut Profile) -> T,
    ) -> Option<T> {
        let mut result = None;
        self.step(field, |state| {
            let open = &state.profile;
            let mut profiles = state.profiles.iter_mut();
            if let Some(profile) = profiles.find(|profile| profile.id == *open) {
                let before = Arc::clone(profile);
                let profile = Arc::make_mut(profile);
                result = Some(change(profile));
                folders::follow(&before, profile);
            }
        });
        result
    }

    pub fn change_page<T>(
        &mut self,
        field: Option<&str>,
        change: impl FnOnce(&mut Page) -> T,
    ) -> Option<T> {
        let before = self.page()?.clone();
        let mut after = before.clone();
        let result = change(&mut after);
        if !shown::keeps_edges(&after) {
            return None;
        }
        // Where nothing fits, what is put there needs a branch of its own.
        let is_full = |view: &Block| {
            let Some(block) = self.block(&view.id) else {
                return false;
            };
            let has_new = view.keys.iter().any(|key| after.keys.contains_key(key))
                || after.strip.iter().any(|widget| {
                    let part = view.strip.map(Stretch::range);
                    part.is_some_and(|part| part.contains(&widget.x))
                        && !before.strip.contains(widget)
                });
            let is_closed = self.open.branch(block).is_none();
            is_closed && has_new && block.branches.len() >= MOST_BRANCHES
        };
        if after != before && after.blocks.iter().any(is_full) {
            return None;
        }
        let open = self.open.clone();
        let page = self.now.page.clone();
        let apart = self.apart.clone();
        self.change_profile(field, |profile| {
            if after == before {
                return;
            }
            let shows_of = |page: &Page| page.shows.clone();
            let old: Vec<Show> = profile
                .all_pages_mut()
                .flat_map(|page| shows_of(page))
                .collect();
            shown::unfold(profile, &page, &before, after, &open);
            for page in profile.all_pages_mut() {
                toggle::follow(&old, &mut page.shows, &open, &apart);
            }
        });
        self.open_new_branches();
        Some(result)
    }

    /// Something was put where nothing fits, and is in the last branch now.
    fn open_new_branches(&mut self) {
        let blocks = self.raw_page().map_or(&[][..], |page| &page.blocks);
        let new: Vec<_> = blocks
            .iter()
            .filter(|block| self.open.branch(block).is_none())
            .filter_map(|block| Some((block.id.clone(), block.otherwise()?)))
            .collect();
        for (block, open) in new {
            self.open.branches.insert(block, Some(open));
            self.view.take();
        }
    }

    /// Changes the page itself, with all slides and without what is pinned.
    pub fn change_raw_page<T>(&mut self, change: impl FnOnce(&mut Page) -> T) -> Option<T> {
        let open = self.now.page.clone();
        self.change_profile(None, |profile| {
            let page = profile.pages.iter_mut().find(|page| page.id == open);
            page.map(change)
        })
        .flatten()
    }

    /// Moves or copies a slideshow or a block with everything in it.
    pub fn move_whole(&mut self, shape: Shape, step: &Step) -> bool {
        let Some(new) = self.with_whole(shape, step) else {
            return false;
        };
        self.change_profile(None, |profile| *profile = new);
        true
    }

    pub fn can_move_whole(&self, shape: Shape, step: &Step) -> bool {
        self.with_whole(shape, step).is_some()
    }

    fn with_whole(&self, shape: Shape, step: &Step) -> Option<Profile> {
        let mut profile = (**self.profile()?).clone();
        whole::apply(&mut profile, &self.now.page, self.page()?, shape, step).then_some(profile)
    }

    /// Whether an item shows up on all pages.
    pub fn is_pinned(&self, id: &str) -> bool {
        self.profile()
            .is_some_and(|profile| shown::is_pinned(profile, id))
    }

    /// Returns whether all of them found a place.
    pub fn pin(&mut self, ids: &[String], on: bool) -> bool {
        let page = self.now.page.clone();
        let pinned = self.change_profile(None, |profile| shown::pin(profile, &page, ids, on));
        pinned.unwrap_or(false)
    }

    /// While somebody types.
    pub fn rename_folder(&mut self, field: &str, id: &str, name: &str) {
        self.change_profile(Some(field), |profile| {
            if let Some(page) = profile.pages.iter_mut().find(|page| page.id == id) {
                page.name = name.into();
            }
        });
    }

    pub fn add_page(&mut self) {
        let page = new_page(String::new());
        let id = page.id.clone();
        self.change_profile(None, |profile| {
            let names: Vec<_> = profile.pages.iter().map(|page| page.name.clone()).collect();
            let name = (profile.pages.len() + 1..)
                .map(|number| format!("Page {number}"))
                .find(|name| !names.contains(name));
            profile.pages.push(Page {
                name: name.unwrap_or_default(),
                ..page
            });
        });
        self.now.page = id;
        self.settle();
    }

    pub fn duplicate_page(&mut self, id: &str) {
        let new = self.change_profile(None, |profile| {
            let ix = profile.pages.iter().position(|page| page.id == id)?;
            let mut pages = folders::copies(profile, id);
            let page = pages.first_mut()?;
            page.name = format!("{} copy", page.name);
            let id = page.id.clone();
            profile.pages.splice(ix + 1..ix + 1, pages);
            Some(id)
        });
        if let Some(Some(id)) = new {
            self.now.page = id;
            self.settle();
        }
    }

    /// The pages in the tabs.
    pub fn level(&self) -> Vec<&Page> {
        let (Some(profile), Some(page)) = (self.profile(), self.raw_page()) else {
            return Vec::new();
        };
        profile.level(page).collect()
    }

    /// The last page outside of folders stays. The folders on a page go with it.
    pub fn delete_page(&mut self, id: &str) {
        let Some(profile) = self.profile() else {
            return;
        };
        let Some(page) = profile.page(id) else { return };
        let level: Vec<&str> = profile.level(page).map(|page| page.id.as_str()).collect();
        if page.parent.is_none() && level.len() < 2 {
            return;
        }
        let mut gone = profile.inside(id);
        gone.insert(id);
        let next = gone.contains(self.now.page.as_str()).then(|| {
            let at = level.iter().position(|other| *other == id).unwrap_or(0);
            let beside = if at > 0 {
                level.get(at - 1)
            } else {
                level.get(1)
            };
            let beside = beside.map(|id| (*id).to_string());
            beside.or_else(|| page.parent.clone())
        });
        let gone: Vec<String> = gone.into_iter().map(String::from).collect();
        self.change_profile(None, |profile| {
            profile.pages.retain(|page| !gone.contains(&page.id));
        });
        if let Some(Some(next)) = next {
            self.now.page = next;
        }
        self.settle();
    }

    /// Moves a page among the ones in its folder.
    pub fn move_page(&mut self, id: &str, to: usize) {
        self.change_profile(None, |profile| {
            let Some(from) = profile.pages.iter().position(|page| page.id == id) else {
                return;
            };
            let parent = profile.pages[from].parent.clone();
            let page = profile.pages.remove(from);
            let others = profile.pages.iter().enumerate();
            let mut others = others.filter(|(_, page)| page.parent == parent);
            let at = others.nth(to).map_or(profile.pages.len(), |(at, _)| at);
            profile.pages.insert(at, page);
        });
    }

    /// Adds a profile and opens it. It gets another id when that one is taken.
    pub fn add_profile(&mut self, mut profile: Profile) {
        if profile.pages.is_empty() {
            profile.pages.push(new_page("Page 1".into()));
        }
        if self.now.profiles.iter().any(|other| other.id == profile.id) || profile.id.is_empty() {
            profile.id = new_id();
            make_fresh(&mut profile);
        }
        let id = profile.id.clone();
        self.keep_profile(profile);
        self.open(&id, None);
    }

    /// Adds it without opening it. Its id must be new.
    pub fn keep_profile(&mut self, profile: Profile) {
        self.step(None, |state| state.profiles.push(Arc::new(profile)));
        self.sort();
    }

    pub fn duplicate_profile(&mut self) {
        let Some(mut profile) = self.profile().map(|profile| profile.as_ref().clone()) else {
            return;
        };
        profile.id = new_id();
        profile.name = format!("{} copy", profile.name);
        make_fresh(&mut profile);
        self.add_profile(profile);
    }

    /// The last profile stays.
    pub fn delete_profile(&mut self) {
        if self.now.profiles.len() < 2 {
            return;
        }
        self.step(None, |state| {
            let open = state.profile.clone();
            state.profiles.retain(|profile| profile.id != open);
        });
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        let Some(before) = self.undo.pop() else {
            return false;
        };
        self.redo.push(std::mem::replace(&mut self.now, before));
        self.last = None;
        self.settle();
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(after) = self.redo.pop() else {
            return false;
        };
        self.undo.push(std::mem::replace(&mut self.now, after));
        self.last = None;
        self.settle();
        true
    }

    /// The end of a field, so the next change is a step of its own.
    pub fn end_field(&mut self) {
        self.last = None;
    }

    /// Everything that the daemon does not have yet.
    pub fn unsaved(&self) -> Vec<Change> {
        let changed = self.now.profiles.iter().filter(|profile| {
            let saved = self.saved.get(&profile.id);
            saved.is_none_or(|saved| saved != *profile)
        });
        let gone = self.saved.keys().filter(|id| {
            let mut profiles = self.now.profiles.iter();
            !profiles.any(|profile| profile.id == **id)
        });
        changed
            .map(|profile| Change::Save(Arc::clone(profile)))
            .chain(gone.map(|id| Change::Delete(id.clone())))
            .collect()
    }

    /// The daemon will answer with the same profile.
    pub fn sent(&mut self, profile: Arc<Profile>) {
        self.sent
            .entry(profile.id.clone())
            .or_default()
            .push(profile);
    }

    /// Whether this is only the answer to a change from here.
    fn is_answer(&mut self, theirs: &Profile) -> bool {
        let Some(sent) = self.sent.get_mut(&theirs.id) else {
            return false;
        };
        let Some(at) = sent.iter().position(|sent| **sent == *theirs) else {
            return false;
        };
        sent.drain(..=at);
        true
    }

    /// The daemon has this version of a profile now. Actions can change their own settings, and
    /// undoing something else must not take that back, so those go into every step.
    pub fn daemon_has(&mut self, theirs: Profile) {
        if self.is_answer(&theirs) {
            self.saved.insert(theirs.id.clone(), Arc::new(theirs));
            return;
        }
        let theirs = Arc::new(theirs);
        let before = self.saved.insert(theirs.id.clone(), Arc::clone(&theirs));
        let ours = self.now.profiles.iter().find(|p| p.id == theirs.id);
        let was_saved = match (&before, ours) {
            (Some(before), Some(ours)) => before == ours,
            (None, None) => true,
            _ => false,
        };
        let Some(before) = before else {
            if was_saved {
                self.now.profiles.push(theirs);
                self.settle();
            }
            return;
        };
        let own: HashMap<&str, &Item> = items(&before)
            .map(|item| (item.id.as_str(), item))
            .collect();
        let changed: HashMap<&str, &Item> = items(&theirs)
            .filter(|item| {
                own.get(item.id.as_str())
                    .is_some_and(|own| own.settings != item.settings)
            })
            .map(|item| (item.id.as_str(), item))
            .collect();
        let states = self.undo.iter_mut().chain(&mut self.redo);
        for state in states.chain(std::iter::once(&mut self.now)) {
            for profile in &mut state.profiles {
                if profile.id != theirs.id || changed.is_empty() {
                    continue;
                }
                for_all_items(Arc::make_mut(profile), |item| {
                    // Only where the old value still is. A newer one from here wins.
                    if let Some(new) = changed.get(item.id.as_str())
                        && own[item.id.as_str()].settings == item.settings
                    {
                        item.settings = new.settings.clone();
                    }
                });
            }
        }
        if was_saved {
            for profile in &mut self.now.profiles {
                if profile.id == theirs.id {
                    *profile = Arc::clone(&theirs);
                }
            }
            self.settle();
        }
    }

    pub fn daemon_deleted(&mut self, id: &str) {
        self.sent.remove(id);
        let saved = self.saved.remove(id);
        let is_same = |profile: &Arc<Profile>| profile.id == id && saved.as_ref() == Some(profile);
        self.now.profiles.retain(|profile| !is_same(profile));
        self.settle();
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::spot::tests::item;

    fn document() -> Document {
        let mut profile = new_profile("One".into());
        profile.id = "one".into();
        profile.pages[0].id = "p".into();
        profile.pages[0].keys.insert(0, item("a"));
        let mut document = Document::default();
        document.load(vec![profile]);
        document
    }

    fn rename(document: &mut Document, name: &str, field: Option<&str>) {
        document.change_page(field, |page| page.name = name.into());
    }

    fn name(document: &Document) -> &str {
        &document.page().unwrap().name
    }

    /// Acts like the daemon.
    fn save(document: &mut Document) -> usize {
        let changes = document.unsaved();
        let count = changes.len();
        for change in changes {
            match change {
                Change::Save(profile) => {
                    document.sent(Arc::clone(&profile));
                    document.daemon_has((*profile).clone());
                }
                Change::Delete(id) => document.daemon_deleted(&id),
            }
        }
        assert!(document.unsaved().is_empty());
        count
    }

    #[test]
    fn typing_is_one_step() {
        let mut document = document();
        for text in ["N", "Ne", "New"] {
            rename(&mut document, text, Some("name"));
        }
        rename(&mut document, "Other", None);
        document.undo();
        assert_eq!(name(&document), "New");
        document.undo();
        assert_eq!(name(&document), "Page 1");
        assert!(!document.undo() && document.unsaved().is_empty());
        document.redo();
        document.redo();
        assert_eq!(name(&document), "Other");
        document.undo();
        rename(&mut document, "Third", None);
        assert!(!document.can_redo());
    }

    #[test]
    fn a_change_without_effect_is_no_step() {
        let mut document = document();
        rename(&mut document, "Page 1", None);
        assert!(!document.can_undo());
    }

    #[test]
    fn deleted_profiles_and_pages_come_back() {
        let mut document = document();
        document.add_page();
        assert_eq!(name(&document), "Page 2");
        document.duplicate_profile();
        assert_eq!(document.profile().unwrap().name, "One copy");
        assert_eq!(save(&mut document), 2);
        document.delete_profile();
        assert_eq!(document.unsaved().len(), 1);
        assert_eq!(save(&mut document), 1);
        assert_eq!(document.profiles().len(), 1);
        document.delete_profile();
        assert_eq!(document.profiles().len(), 1, "the last one stays");
        document.undo();
        assert_eq!(document.profiles().len(), 2);
        assert_eq!(save(&mut document), 1);
    }

    #[test]
    fn a_copy_shares_no_ids() {
        let mut document = document();
        document.duplicate_page("p");
        assert_eq!(name(&document), "Page 1 copy");
        assert_ne!(document.page().unwrap().keys[&0].id, "a");
        document.delete_page(&document.page().unwrap().id.clone());
        assert_eq!(document.page().unwrap().id, "p");
    }

    #[test]
    fn settings_from_an_action_survive_undo() {
        let mut document = document();
        rename(&mut document, "New", None);
        save(&mut document);
        let mut theirs = (**document.profile().unwrap()).clone();
        theirs.pages[0].keys.get_mut(&0).unwrap().settings = json!({"count": 3});
        document.daemon_has(theirs);
        document.undo();
        assert_eq!(name(&document), "Page 1");
        assert_eq!(document.page().unwrap().keys[&0].settings["count"], 3);
    }

    #[test]
    fn saved_settings_can_be_undone() {
        let count = |document: &Document| {
            let page = document.page().unwrap();
            page.keys[&0].settings["count"].clone()
        };
        let set = |document: &mut Document, count: u32| {
            document.change_page(None, |page| {
                page.keys.get_mut(&0).unwrap().settings = json!({"count": count});
            });
        };
        let mut document = document();
        set(&mut document, 1);
        save(&mut document);
        set(&mut document, 2);
        save(&mut document);
        document.undo();
        assert_eq!(count(&document), 1);
        save(&mut document);
        document.redo();
        assert_eq!(count(&document), 2);
        save(&mut document);

        // Undone before the answer comes.
        set(&mut document, 3);
        let profile = Arc::clone(document.profile().unwrap());
        document.sent(Arc::clone(&profile));
        document.undo();
        document.daemon_has((*profile).clone());
        assert_eq!(count(&document), 2);
        assert_eq!(document.unsaved().len(), 1);
    }

    #[test]
    fn unsaved_changes_survive_a_new_connection() {
        let mut document = document();
        let theirs = (**document.profile().unwrap()).clone();
        rename(&mut document, "Mine", None);
        document.add_profile(new_profile("Two".into()));
        document.load(vec![theirs]);
        assert_eq!(document.profiles().len(), 2);
        assert_eq!(document.unsaved().len(), 2);
        document.open("one", None);
        assert_eq!(name(&document), "Mine");
    }
}
