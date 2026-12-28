// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Folders are pages that an item leads to. Whatever happens to the item, the page follows: it
//! gets a page of its own, a copy of the page, another place, or takes the page with it.

use std::collections::HashSet;

use serde_json::json;
use usrdeck_core::model::{Item, Look, Page, Profile};

use crate::document::{fresh_pages, new_page};
use crate::spot::new_id;

pub const FOLDER: &str = "builtin/folder";
const BACK: &str = "builtin/folder-back";

/// The page that an item opens.
pub fn page_of(item: &Item) -> Option<&str> {
    (item.action == FOLDER)
        .then(|| item.settings.get("page")?.as_str())
        .flatten()
        .filter(|page| !page.is_empty())
}

/// The ids of all folders that items lead to, and where the items are. None: they are pinned.
fn goals(profile: &Profile) -> Vec<(String, String, Option<String>)> {
    let pages = profile.pages.iter().map(|page| (page, Some(&page.id)));
    let pages = pages.chain([(&profile.pinned, None)]);
    let items = pages.flat_map(|(page, id)| {
        let items = page.items().flat_map(Item::with_extras);
        items.map(move |item| (item, id.cloned()))
    });
    items
        .filter(|(item, _)| item.action == FOLDER)
        .map(|(item, on)| {
            let goal = page_of(item).unwrap_or_default();
            (item.id.clone(), goal.to_string(), on)
        })
        .collect()
}

/// A folder and everything in it, with new ids. The first one is the folder.
pub fn copies(profile: &Profile, folder: &str) -> Vec<Page> {
    let inside = profile.inside(folder);
    let page = profile.page(folder).into_iter();
    let others = profile.pages.iter();
    let others = others.filter(|page| inside.contains(page.id.as_str()));
    let pages: Vec<Page> = page.chain(others).cloned().collect();
    fresh_pages(&pages)
}

/// All pages behind these items, as they are.
pub fn pages_of<'a>(profile: &Profile, items: impl Iterator<Item = &'a Item>) -> Vec<Page> {
    let mut wanted = HashSet::new();
    for page in items.flat_map(Item::with_extras).filter_map(page_of) {
        wanted.insert(page);
        wanted.extend(profile.inside(page));
    }
    let pages = profile.pages.iter();
    pages
        .filter(|page| wanted.contains(page.id.as_str()))
        .cloned()
        .collect()
}

/// Gives pages from the clipboard new ids, and leads the items to them.
pub fn renew(pages: &[Page], items: &mut [&mut Item]) -> Vec<Page> {
    let new = fresh_pages(pages);
    for item in items {
        let goal = page_of(item).map(str::to_string);
        let ix = pages
            .iter()
            .position(|page| Some(&page.id) == goal.as_ref());
        if let Some(ix) = ix {
            item.settings["page"] = new[ix].id.as_str().into();
        }
    }
    new
}

fn new_folder() -> Page {
    let back = Item {
        id: new_id(),
        action: BACK.into(),
        settings: json!({}),
        look: Look::default(),
        extras: Vec::new(),
        menu: None,
        links: Vec::new(),
        size: usrdeck_core::span::KeySize::default(),
    };
    Page {
        keys: [(0, back)].into(),
        ..new_page("Folder".into())
    }
}

/// After every step: makes the pages fit to the items again.
pub fn follow(before: &Profile, profile: &mut Profile) {
    let was = goals(before);
    let now = goals(profile);
    if now.is_empty() && was.is_empty() {
        return;
    }
    let had = |item: &str, page: &str| was.iter().any(|(id, goal, _)| id == item && goal == page);
    let mut used: HashSet<String> = now
        .iter()
        .filter(|(item, page, _)| had(item, page))
        .map(|(_, page, _)| page.clone())
        .collect();
    for (item, page, on) in now {
        let outside = || {
            let mut pages = profile.pages.iter();
            let page = pages.find(|page| page.parent.is_none());
            page.map(|page| page.id.clone())
        };
        let is_old = had(&item, &page);
        let on = match on {
            Some(on) => Some(on),
            // On all pages. Where the folder was made is as good as any other.
            None => profile
                .page(&page)
                .and_then(|page| page.parent.clone())
                .filter(|parent| profile.page(parent).is_some())
                .or_else(outside),
        };
        if profile.page(&page).is_none() {
            let new = Page {
                parent: on,
                ..new_folder()
            };
            lead_to(profile, &item, &new.id);
            profile.pages.push(new);
            continue;
        }
        if !is_old && !used.insert(page.clone()) {
            let mut pages = copies(profile, &page);
            if let Some(first) = pages.first_mut() {
                first.parent = on;
                lead_to(profile, &item, &first.id);
            }
            profile.pages.extend(pages);
            continue;
        }
        // Not into itself, or nobody could get there any more.
        let is_loop = on
            .as_deref()
            .is_some_and(|on| on == page || profile.inside(&page).contains(on));
        if !is_loop
            && let Some(page) = profile.pages.iter_mut().find(|other| other.id == page)
            && page.parent != on
        {
            page.parent = on;
        }
    }
    let left: HashSet<String> = goals(profile)
        .into_iter()
        .map(|(_, page, _)| page)
        .collect();
    for (_, page, _) in was {
        let is_folder = profile
            .page(&page)
            .is_some_and(|page| page.parent.is_some());
        if is_folder && !left.contains(&page) {
            let mut gone: HashSet<String> = profile
                .inside(&page)
                .into_iter()
                .map(String::from)
                .collect();
            gone.insert(page);
            profile.pages.retain(|page| !gone.contains(&page.id));
        }
    }
}

fn lead_to(profile: &mut Profile, item: &str, page: &str) {
    if let Some(item) = profile.find_mut(item) {
        if !item.settings.is_object() {
            item.settings = json!({});
        }
        item.settings["page"] = page.into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::new_profile;
    use crate::spot::{copy_of, tests::item};

    fn folder(id: &str, page: &str) -> Item {
        Item {
            action: FOLDER.into(),
            settings: json!({ "page": page }),
            ..item(id)
        }
    }

    fn step(profile: &mut Profile, change: impl FnOnce(&mut Profile)) {
        let before = profile.clone();
        change(profile);
        follow(&before, profile);
    }

    /// A folder on key 1 with another one in it.
    fn profile() -> Profile {
        let mut profile = new_profile("Test".into());
        step(&mut profile, |profile| {
            profile.pages[0].keys.insert(1, folder("f", ""));
        });
        step(&mut profile, |profile| {
            profile.pages[1].keys.insert(1, folder("deep", ""));
        });
        profile
    }

    #[test]
    fn a_new_folder_has_a_way_back() {
        let profile = profile();
        assert_eq!(profile.pages.len(), 3);
        let page = profile.page(page_of(profile.find("f").unwrap()).unwrap());
        let page = page.unwrap();
        assert_eq!(page.parent.as_ref(), Some(&profile.pages[0].id));
        assert_eq!(page.keys[&0].action, BACK);
        assert_eq!(profile.path(&profile.pages[2].id).len(), 3);
    }

    #[test]
    fn a_copy_gets_its_own_pages() {
        let mut profile = profile();
        step(&mut profile, |profile| {
            let copy = copy_of(profile.find("f").unwrap());
            profile.pages[0].keys.insert(2, copy);
        });
        assert_eq!(profile.pages.len(), 5);
        let goal = |key: u8| page_of(&profile.pages[0].keys[&key]).unwrap();
        assert_ne!(goal(1), goal(2));
        assert_eq!(profile.inside(goal(2)).len(), 1);
    }

    #[test]
    fn pages_go_with_the_item() {
        let mut profile = profile();
        step(&mut profile, |profile| {
            let deep = profile.pages[1].keys.remove(&1).unwrap();
            profile.pages[0].keys.insert(3, deep);
        });
        assert_eq!(profile.pages[2].parent, Some(profile.pages[0].id.clone()));
        step(&mut profile, |profile| {
            profile.pages[0].keys.remove(&1);
        });
        assert_eq!(profile.pages.len(), 2);
        step(&mut profile, |profile| profile.pages[0].keys.clear());
        assert_eq!(profile.pages.len(), 1);
    }

    #[test]
    fn a_folder_does_not_go_into_itself() {
        let mut profile = profile();
        step(&mut profile, |profile| {
            let item = profile.pages[0].keys.remove(&1).unwrap();
            profile.pages[2].keys.insert(4, item);
        });
        assert_eq!(profile.pages[1].parent, Some(profile.pages[0].id.clone()));
    }
}
