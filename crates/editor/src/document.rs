// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The profiles as the editor sees them, with undo and redo.
//!
//! Every step keeps the whole list. Profiles that did not change are shared, so this is cheap,
//! and what has to be saved is simply what differs from the daemon.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use usrdeck_core::model::{FORMAT, Item, Page, Profile};

use crate::spot::{copy_of, new_id};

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
    undo: Vec<State>,
    redo: Vec<State>,
    /// The field that made the last step, and when.
    last: Option<(String, Instant)>,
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

fn make_fresh(profile: &mut Profile) {
    profile.pages = fresh_pages(&profile.pages);
    for item in profile.pinned.items_mut() {
        *item = copy_of(item);
    }
    for show in &mut profile.pinned.shows {
        show.id = new_id();
    }
}

/// Also for extras and the buttons of menus, like `items`.
fn with_parts(item: &mut Item, change: &impl Fn(&mut Item)) {
    change(item);
    item.parts_mut().for_each(change);
}

fn for_all_items(profile: &mut Profile, change: impl Fn(&mut Item)) {
    let pages = profile.pages.iter_mut().chain([&mut profile.pinned]);
    for item in pages.flat_map(Page::items_mut) {
        with_parts(item, &change);
    }
}

fn items(profile: &Profile) -> impl Iterator<Item = &Item> {
    let pages = profile.pages.iter().chain([&profile.pinned]);
    pages.flat_map(Page::items).flat_map(Item::with_extras)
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
        if self.profile().is_none()
            && let Some(first) = self.now.profiles.first()
        {
            self.now.profile = first.id.clone();
        }
        if self.page().is_none()
            && let Some(page) = self.profile().and_then(|profile| profile.pages.first())
        {
            self.now.page = page.id.clone();
        }
    }

    pub fn profiles(&self) -> &[Arc<Profile>] {
        &self.now.profiles
    }

    pub fn profile(&self) -> Option<&Arc<Profile>> {
        let mut profiles = self.now.profiles.iter();
        profiles.find(|profile| profile.id == self.now.profile)
    }

    pub fn page(&self) -> Option<&Page> {
        let mut pages = self.profile()?.pages.iter();
        pages.find(|page| page.id == self.now.page)
    }

    /// A page as the daemon has it. Its pictures show that one.
    pub fn saved_page(&self, profile: &str, page: &str) -> Option<&Page> {
        let mut pages = self.saved.get(profile)?.pages.iter();
        pages.find(|other| other.id == page)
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
                result = Some(change(Arc::make_mut(profile)));
            }
        });
        result
    }

    pub fn change_page<T>(
        &mut self,
        field: Option<&str>,
        change: impl FnOnce(&mut Page) -> T,
    ) -> Option<T> {
        let open = self.now.page.clone();
        self.change_profile(field, |profile| {
            let page = profile.pages.iter_mut().find(|page| page.id == open);
            page.map(change)
        })
        .flatten()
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
    }

    pub fn duplicate_page(&mut self, id: &str) {
        let new = self.change_profile(None, |profile| {
            let ix = profile.pages.iter().position(|page| page.id == id)?;
            let page = std::slice::from_ref(&profile.pages[ix]);
            let mut page = fresh_pages(page).remove(0);
            page.name = format!("{} copy", page.name);
            let id = page.id.clone();
            profile.pages.insert(ix + 1, page);
            Some(id)
        });
        if let Some(Some(id)) = new {
            self.now.page = id;
        }
    }

    /// The last page stays.
    pub fn delete_page(&mut self, id: &str) {
        let ix = self.profile().and_then(|profile| {
            let ix = profile.pages.iter().position(|page| page.id == id)?;
            (profile.pages.len() > 1).then_some(ix)
        });
        let Some(ix) = ix else { return };
        let is_open = self.now.page == id;
        self.change_profile(None, |profile| {
            profile.pages.remove(ix);
        });
        let pages = self.profile().map(|profile| &profile.pages);
        if is_open && let Some(page) = pages.and_then(|pages| pages.get(ix.saturating_sub(1))) {
            self.now.page = page.id.clone();
        }
    }

    pub fn move_page(&mut self, id: &str, to: usize) {
        self.change_profile(None, |profile| {
            if let Some(from) = profile.pages.iter().position(|page| page.id == id) {
                let page = profile.pages.remove(from);
                profile.pages.insert(to.min(profile.pages.len()), page);
            }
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
        self.step(None, |state| state.profiles.push(Arc::new(profile)));
        self.sort();
        self.open(&id, None);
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

    /// The daemon has this version of a profile now. Actions can change their own settings, and
    /// undoing something else must not take that back, so those go into every step.
    pub fn daemon_has(&mut self, theirs: Profile) {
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
                Change::Save(profile) => document.daemon_has((*profile).clone()),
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
