// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Profiles on disk, one JSON file for each.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;
use usrdeck_core::block::{Block, DEEPEST, MOST_BRANCHES, MOST_TESTS, Test};
use usrdeck_core::file::Problem;
use usrdeck_core::file::kinds::PROFILE;
use usrdeck_core::model::{FORMAT, Item, Page, Profile};
use usrdeck_core::show::{Show, Stretch};
use usrdeck_core::span::Grid;

pub struct Store {
    folder: PathBuf,
    profiles: BTreeMap<String, Profile>,
    /// Files that could not be read and still have their name. Saving must not replace them.
    taken: HashSet<String>,
}

impl Store {
    /// Never empty afterwards.
    pub fn open(folder: PathBuf) -> Result<Self, String> {
        fs::create_dir_all(&folder)
            .map_err(|error| format!("cannot create {}: {error}", folder.display()))?;
        let mut store = Self {
            folder,
            profiles: BTreeMap::new(),
            taken: HashSet::new(),
        };
        let entries = fs::read_dir(&store.folder)
            .map_err(|error| format!("cannot read {}: {error}", store.folder.display()))?;
        for entry in entries.flatten() {
            let path = entry.path();
            let id = path.file_stem().and_then(|name| name.to_str());
            if path
                .extension()
                .is_some_and(|extension| extension == "json")
                && let Some(id) = id.filter(|id| !id.starts_with('.'))
            {
                store.load(id.to_owned(), &path);
            }
        }
        store.never_empty();
        Ok(store)
    }

    fn load(&mut self, id: String, path: &Path) {
        match PROFILE.load::<Profile>(path) {
            Ok(mut profile) => {
                // Copied by hand, a file still has the old name inside.
                profile.id.clone_from(&id);
                repair(&mut profile);
                self.profiles.insert(id, profile);
            }
            Err(problem) => {
                eprintln!("usrdeckd: {}: {problem}", path.display());
                if !matches!(problem, Problem::Broken(_)) || !keep_aside(path) {
                    self.taken.insert(id);
                }
            }
        }
    }

    fn never_empty(&mut self) {
        if !self.profiles.is_empty() {
            return;
        }
        let mut id = String::from("default");
        while self.taken.contains(&id) {
            id.push_str("-2");
        }
        let profile = Profile {
            format: FORMAT,
            id,
            name: "Default".into(),
            pages: vec![first_page()],
            pinned: Page::default(),
            soundboards: Vec::new(),
        };
        if let Err(error) = self.write(&profile) {
            eprintln!("usrdeckd: {error}");
        }
        self.profiles.insert(profile.id.clone(), profile);
    }

    /// Sorted by name.
    pub fn all(&self) -> Vec<&Profile> {
        let mut profiles: Vec<_> = self.profiles.values().collect();
        profiles.sort_by_cached_key(|profile| (profile.name.to_lowercase(), profile.id.clone()));
        profiles
    }

    pub fn get(&self, id: &str) -> Option<&Profile> {
        self.profiles.get(id)
    }

    /// The item and the profile that it is in.
    pub fn item(&self, id: &str) -> Option<(&Profile, &Item)> {
        let mut profiles = self.profiles.values();
        profiles.find_map(|profile| Some((profile, profile.find(id)?)))
    }

    /// The place for the settings of an item, for a change that is written with `write_again`.
    pub fn item_mut(&mut self, id: &str) -> Option<(&str, &mut Item)> {
        let mut profiles = self.profiles.iter_mut();
        profiles.find_map(|(profile, content)| Some((profile.as_str(), content.find_mut(id)?)))
    }

    /// The test of a block and the profile that it is in.
    pub fn test(&self, id: &str) -> Option<(&Profile, &Test)> {
        let mut profiles = self.profiles.values();
        profiles.find_map(|profile| {
            let blocks = profile.all_pages().flat_map(|page| &page.blocks);
            let test = blocks.flat_map(Block::tests).find(|test| test.id == id)?;
            Some((profile, test))
        })
    }

    /// The settings of an item or a test, see `item_mut`.
    pub fn settings_mut(&mut self, id: &str) -> Option<(&str, &mut Value)> {
        if self.item(id).is_some() {
            return self
                .item_mut(id)
                .map(|(profile, item)| (profile, &mut item.settings));
        }
        let mut profiles = self.profiles.iter_mut();
        profiles.find_map(|(profile, content)| {
            let blocks = content.all_pages_mut().flat_map(|page| &mut page.blocks);
            let test = blocks
                .flat_map(Block::tests_mut)
                .find(|test| test.id == id)?;
            Some((profile.as_str(), &mut test.settings))
        })
    }

    pub fn save(&mut self, mut profile: Profile) -> Result<(), String> {
        check(&profile)?;
        if self.taken.contains(&profile.id) {
            return Err(format!(
                "there is a file that usrdeck cannot read at {}",
                self.path(&profile.id).display()
            ));
        }
        profile.format = FORMAT;
        self.write(&profile)?;
        self.profiles.insert(profile.id.clone(), profile);
        Ok(())
    }

    pub fn write_again(&self, id: &str) -> Result<(), String> {
        self.get(id).map_or(Ok(()), |profile| self.write(profile))
    }

    pub fn delete(&mut self, id: &str) -> Result<(), String> {
        if !self.profiles.contains_key(id) {
            return Err(format!("there is no profile {id}"));
        }
        match fs::remove_file(self.path(id)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(format!("cannot delete the profile: {error}"));
            }
            _ => {}
        }
        self.profiles.remove(id);
        self.never_empty();
        Ok(())
    }

    fn path(&self, id: &str) -> PathBuf {
        self.folder.join(format!("{id}.json"))
    }

    /// Runs on the thread that also reads the input, so nothing on the decks reacts for up to half a
    /// second when another program on Windows holds the file, and a thread for saving belongs here.
    fn write(&self, profile: &Profile) -> Result<(), String> {
        let path = self.path(&profile.id);
        PROFILE
            .save(&path, profile)
            .map_err(|error| format!("cannot save {}: {error}", path.display()))
    }
}

/// Renames a broken file, so that a new one does not replace it. False: it is still there.
pub fn keep_aside(path: &Path) -> bool {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let aside = path.with_extension(format!("json.broken-{}", time.as_secs()));
    match fs::rename(path, &aside) {
        Ok(()) => eprintln!("usrdeckd: it is now called {}", aside.display()),
        Err(error) => eprintln!("usrdeckd: cannot rename it: {error}"),
    }
    !path.exists()
}

fn first_page() -> Page {
    Page {
        id: "page-1".into(),
        name: "Page 1".into(),
        ..Page::default()
    }
}

/// The id is also the name of the file.
fn is_id(id: &str) -> bool {
    let is_plain = |letter: char| letter.is_ascii_alphanumeric() || "-_.".contains(letter);
    !id.is_empty() && id.len() <= 100 && !id.starts_with('.') && id.chars().all(is_plain)
}

fn check(profile: &Profile) -> Result<(), String> {
    if !is_id(&profile.id) {
        return Err("the id of a profile can have letters, digits, - and _".into());
    }
    if profile.pages.is_empty() {
        return Err("a profile needs a page".into());
    }
    let mut ids = HashSet::new();
    for page in &profile.pages {
        if page.id.is_empty() || !ids.insert(&page.id) {
            return Err(format!("the page {} has no id of its own", page.name));
        }
        match &page.parent {
            Some(parent) if profile.page(parent).is_none() => {
                return Err(format!(
                    "the folder {} is on a page that is not there",
                    page.name
                ));
            }
            Some(_) if is_in_itself(profile, page) => {
                return Err(format!("the folder {} is inside of itself", page.name));
            }
            _ => {}
        }
    }
    let mut items = HashSet::new();
    let mut shows = HashSet::new();
    for page in profile.all_pages() {
        let place = if std::ptr::eq(page, &raw const profile.pinned) {
            "among the pinned items".to_owned()
        } else {
            format!("on the page {}", page.name)
        };
        if let Some(item) = page
            .items()
            .flat_map(Item::with_extras)
            .find(|item| item.id.is_empty() || !items.insert(&item.id))
        {
            return Err(format!("{} {place} has no id of its own", item.action));
        }
        let mut tests = page.blocks.iter().flat_map(Block::tests);
        if let Some(test) = tests.find(|test| test.id.is_empty() || !items.insert(&test.id)) {
            return Err(format!("{} {place} has no id of its own", test.kind));
        }
        for widget in &page.strip {
            let own = Some(widget.item.id.as_str());
            if let Some(show) = shows_at(page, widget.x, widget.width).next() {
                return Err(format!("a widget {place} is in the way of {}", name(show)));
            }
            if let Some(block) = blocks_at(page, widget.x, widget.width).next() {
                return Err(format!(
                    "a widget {place} is in the way of {}",
                    block_name(block)
                ));
            }
            if !page.is_free(widget.x, widget.width, own) {
                return Err(format!("widgets overlap {place}"));
            }
        }
        for (at, show) in page.shows.iter().enumerate() {
            if show.id.is_empty() || !shows.insert(&show.id) {
                return Err(format!("{} {place} has no id of its own", name(show)));
            }
            check_show(show, page, &page.shows[..at])
                .map_err(|problem| format!("{} {place} {problem}", name(show)))?;
        }
        for (at, block) in page.blocks.iter().enumerate() {
            if block.id.is_empty() || !shows.insert(&block.id) {
                return Err(format!(
                    "{} {place} has no id of its own",
                    block_name(block)
                ));
            }
            check_block(block, page, &page.blocks[..at])
                .map_err(|problem| format!("{} {place} {problem}", block_name(block)))?;
        }
    }
    Ok(())
}

/// Whether the way out of a folder never ends.
fn is_in_itself(profile: &Profile, page: &Page) -> bool {
    let path = profile.path(&page.id);
    path.first().is_some_and(|first| first.parent.is_some())
}

fn name(show: &Show) -> String {
    if show.name.is_empty() {
        "a slideshow".into()
    } else {
        format!("the slideshow {}", show.name)
    }
}

fn shows_at(page: &Page, x: u32, width: u32) -> impl Iterator<Item = &Show> {
    let end = x.saturating_add(width);
    page.shows.iter().filter(move |show| {
        let range = show.strip.map(Stretch::range).unwrap_or_default();
        x < range.end && range.start < end
    })
}

fn block_name(block: &Block) -> String {
    if block.name.is_empty() {
        "an if block".into()
    } else {
        format!("the if block {}", block.name)
    }
}

fn blocks_at(page: &Page, x: u32, width: u32) -> impl Iterator<Item = &Block> {
    let end = x.saturating_add(width);
    page.blocks.iter().filter(move |block| {
        let range = block.strip.map(Stretch::range).unwrap_or_default();
        x < range.end && range.start < end
    })
}

/// `before` are the blocks that were checked already.
fn check_block(block: &Block, page: &Page, before: &[Block]) -> Result<(), String> {
    // Its branches have to fit like slides. Slideshows and blocks may not share anything.
    let as_shows = before
        .iter()
        .map(|other| other.as_show(&Page::default(), Grid::default()));
    let others: Vec<Show> = page.shows.iter().cloned().chain(as_shows).collect();
    check_show(
        &block.as_show(&Page::default(), Grid::default()),
        page,
        &others,
    )?;
    let is_taken = |dial| before.iter().any(|other| other.dial == Some(dial));
    if let Some(dial) = block.dial
        && (page.dials.contains_key(&dial) || is_taken(dial))
    {
        let number = u32::from(dial) + 1;
        return Err(format!("needs dial {number}, but something else is there"));
    }
    if block.background
        && (page.strip_background.is_some() || before.iter().any(|other| other.background))
    {
        return Err("needs the place behind the strip, but something else is there".into());
    }
    if block.branches.len() > MOST_BRANCHES {
        return Err(format!("has more than {MOST_BRANCHES} branches"));
    }
    let mut ids = HashSet::new();
    for (at, branch) in block.branches.iter().enumerate() {
        let number = at + 1;
        if branch.id.is_empty() || !ids.insert(&branch.id) {
            return Err(format!("has no id of its own for branch {number}"));
        }
        if branch.dial.is_some() && block.dial.is_none() {
            return Err("has something on a dial, which is not a part of it".into());
        }
        if branch.background.is_some() && !block.background {
            return Err("has something behind the strip, which is not a part of it".into());
        }
        match &branch.when {
            None if number < block.branches.len() => {
                return Err(format!(
                    "never gets past branch {number}, because it has no condition"
                ));
            }
            Some(when) if when.depth() > DEEPEST => {
                return Err(format!(
                    "has more than {DEEPEST} groups inside of each other in branch {number}"
                ));
            }
            Some(when) if when.tests().len() > MOST_TESTS => {
                return Err(format!(
                    "has more than {MOST_TESTS} conditions in branch {number}"
                ));
            }
            _ => {}
        }
    }
    Ok(())
}

/// `before` are the slideshows that were checked already.
fn check_show(show: &Show, page: &Page, before: &[Show]) -> Result<(), String> {
    let mut keys = HashSet::new();
    for key in &show.keys {
        let number = u32::from(*key) + 1;
        if !keys.insert(key) {
            return Err(format!("has key {number} twice"));
        }
        if page.keys.contains_key(key) {
            return Err(format!("needs key {number}, but something else is there"));
        }
        if before.iter().any(|other| other.keys.contains(key)) {
            return Err(format!(
                "shares key {number} with another slideshow or if block"
            ));
        }
    }
    let range = show.strip.map(Stretch::range).unwrap_or_default();
    if before.iter().any(|other| {
        let other = other.strip.map(Stretch::range).unwrap_or_default();
        range.start < other.end && other.start < range.end
    }) {
        return Err("shares a part of the strip with another slideshow or if block".into());
    }
    for slide in &show.slides {
        if let Some(key) = slide.keys.keys().find(|key| !keys.contains(key)) {
            let number = u32::from(*key) + 1;
            return Err(format!(
                "has something on key {number}, which is not a part of it"
            ));
        }
        for (at, widget) in slide.strip.iter().enumerate() {
            let end = widget.x.saturating_add(widget.width);
            if widget.x < range.start || end > range.end {
                return Err("has a widget outside of its part of the strip".into());
            }
            let mut others = slide.strip[..at].iter();
            if others.any(|other| widget.x < other.x.saturating_add(other.width) && other.x < end) {
                return Err("has widgets that overlap".into());
            }
        }
    }
    Ok(())
}

/// Files that somebody wrote by hand should open too.
fn repair(profile: &mut Profile) {
    if profile.pages.is_empty() {
        profile.pages.push(first_page());
    }
    let mut pages = HashSet::new();
    for page in &mut profile.pages {
        make_unique(&mut page.id, &mut pages, "page");
    }
    // One at a time, because taking one page out of a loop repairs the others.
    for at in 0..profile.pages.len() {
        let page = &profile.pages[at];
        let is_lost = page
            .parent
            .as_ref()
            .is_some_and(|parent| !pages.contains(parent));
        if is_lost || is_in_itself(profile, page) {
            profile.pages[at].parent = None;
        }
    }
    let (mut items, mut shows) = (HashSet::new(), HashSet::new());
    let name = format!("{}-item", profile.id);
    for page in profile.all_pages_mut() {
        for item in page.items_mut() {
            make_unique(&mut item.id, &mut items, &name);
            for part in item.parts_mut() {
                make_unique(&mut part.id, &mut items, &name);
            }
        }
        for show in &mut page.shows {
            make_unique(&mut show.id, &mut shows, "slideshow");
        }
        for block in &mut page.blocks {
            make_unique(&mut block.id, &mut shows, "block");
            for test in block.tests_mut() {
                make_unique(&mut test.id, &mut items, &name);
            }
            let mut branches = HashSet::new();
            for branch in &mut block.branches {
                make_unique(&mut branch.id, &mut branches, "branch");
            }
        }
    }
}

fn make_unique(id: &mut String, used: &mut HashSet<String>, usual: &str) {
    if id.is_empty() {
        usual.clone_into(id);
    }
    let start = id.clone();
    let mut number = 2;
    while !used.insert(id.clone()) {
        *id = format!("{start}-{number}");
        number += 1;
    }
}

#[cfg(test)]
mod tests {
    use usrdeck_core::model::{Look, Widget};

    use super::*;
    use crate::testing::Folder;

    fn item(id: &str) -> Item {
        Item {
            id: id.into(),
            action: "test/a".into(),
            settings: serde_json::Value::Null,
            look: Look::default(),
            extras: Vec::new(),
            menu: None,
            links: Vec::new(),
            size: usrdeck_core::span::KeySize::default(),
        }
    }

    fn profile(id: &str) -> Profile {
        Profile {
            format: FORMAT,
            id: id.into(),
            name: id.into(),
            pages: vec![first_page()],
            pinned: Page::default(),
            soundboards: Vec::new(),
        }
    }

    #[test]
    fn starts_with_a_default_profile_and_keeps_it() {
        let folder = Folder::new();
        let store = Store::open(folder.0.join("profiles")).unwrap();
        assert_eq!(store.all()[0].name, "Default");
        let again = Store::open(folder.0.join("profiles")).unwrap();
        assert_eq!(again.all(), store.all());
    }

    #[test]
    fn keeps_a_broken_file_aside() {
        let folder = Folder::new();
        fs::write(folder.0.join("default.json"), "{ not json").unwrap();
        let store = Store::open(folder.0.clone()).unwrap();
        assert_eq!(store.all().len(), 1);
        let aside = fs::read_dir(&folder.0)
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .find(|path| path.to_string_lossy().contains("json.broken-"))
            .unwrap();
        assert_eq!(fs::read_to_string(aside).unwrap(), "{ not json");
    }

    #[test]
    fn leaves_files_of_a_newer_version_alone() {
        let folder = Folder::new();
        let mut newer = profile("default");
        newer.format = FORMAT + 1;
        let text = serde_json::to_string(&newer).unwrap();
        fs::write(folder.0.join("default.json"), &text).unwrap();
        let mut store = Store::open(folder.0.clone()).unwrap();
        assert!(store.get("default").is_none());
        assert!(store.save(profile("default")).is_err());
        assert_eq!(
            fs::read_to_string(folder.0.join("default.json")).unwrap(),
            text
        );
    }

    #[test]
    fn refuses_what_would_not_work() {
        let folder = Folder::new();
        let mut store = Store::open(folder.0.clone()).unwrap();
        for id in ["", "../x", "a/b", ".hidden"] {
            assert!(store.save(profile(id)).is_err(), "{id}");
        }
        let mut twice = profile("twice");
        twice.pages[0].keys = [(0, item("a")), (1, item("a"))].into();
        assert!(store.save(twice).is_err());
        let mut overlap = profile("overlap");
        overlap.pages[0].strip = [("a", 0), ("b", 100)]
            .map(|(id, x)| Widget {
                x,
                width: 200,
                dials: vec![],
                item: item(id),
            })
            .into();
        assert!(store.save(overlap).is_err());
        let mut empty = profile("empty");
        empty.pages.clear();
        assert!(store.save(empty).is_err());
    }

    #[test]
    fn a_file_is_replaced_as_a_whole() {
        let folder = Folder::new();
        let mut store = Store::open(folder.0.clone()).unwrap();
        let path = folder.0.join("default.json");
        // Who opened the old file still reads all of it. Wine cannot replace a file that is open.
        let is_wine = cfg!(windows) && std::env::var_os("WINEPREFIX").is_some();
        let mut old = (!is_wine).then(|| fs::File::open(&path).unwrap());
        let mut renamed = store.get("default").unwrap().clone();
        renamed.name = "Renamed".into();
        store.save(renamed.clone()).unwrap();
        if let Some(old) = &mut old {
            let mut text = String::new();
            io::Read::read_to_string(old, &mut text).unwrap();
            assert!(text.contains("\"Default\""));
        }
        drop(old);

        // A new file that cannot be written leaves the old one.
        fs::create_dir(folder.0.join(".default.json.new")).unwrap();
        renamed.name = "Lost".into();
        assert!(store.save(renamed).is_err());
        assert!(fs::read_to_string(&path).unwrap().contains("Renamed"));
        assert_eq!(store.get("default").unwrap().name, "Renamed");
    }

    #[test]
    fn repairs_files_written_by_hand() {
        let folder = Folder::new();
        let mut twice = profile("old-name");
        twice.pages[0].keys = [(0, item("a")), (1, item("a")), (2, item(""))].into();
        let text = serde_json::to_string(&twice).unwrap();
        fs::write(folder.0.join("copy.json"), text).unwrap();
        let store = Store::open(folder.0.clone()).unwrap();
        let profile = store.get("copy").unwrap();
        assert_eq!(profile.id, "copy");
        assert!(check(profile).is_ok());
    }

    /// What saving says about a profile with this change.
    fn problem(change: impl FnOnce(&mut Profile)) -> Option<String> {
        let mut profile = profile("a");
        change(&mut profile);
        check(&profile).err()
    }

    fn folder(id: &str, parent: &str) -> Page {
        Page {
            id: id.into(),
            name: id.into(),
            parent: Some(parent.into()),
            ..Page::default()
        }
    }

    #[test]
    fn folders_have_a_way_out() {
        assert_eq!(
            problem(|profile| profile.pages.push(folder("a", "page-1"))),
            None
        );
        let lost = problem(|profile| profile.pages.push(folder("a", "gone")));
        assert_eq!(lost.unwrap(), "the folder a is on a page that is not there");
        let pages = || [folder("a", "b"), folder("b", "a"), folder("c", "a")];
        let round = problem(|profile| profile.pages.extend(pages()));
        assert_eq!(round.unwrap(), "the folder a is inside of itself");

        let mut broken = profile("a");
        broken.pages.extend(pages());
        broken.pages.push(folder("d", "gone"));
        repair(&mut broken);
        assert_eq!(check(&broken), Ok(()));
        let parents: Vec<_> = broken
            .pages
            .iter()
            .map(|page| page.parent.as_deref())
            .collect();
        assert_eq!(parents, [None, None, Some("a"), Some("a"), None]);
    }

    #[test]
    fn slideshows_have_their_places_alone() {
        let widget = |id: &str, x, width| Widget {
            x,
            width,
            dials: vec![],
            item: item(id),
        };
        let show = || Show {
            id: "show".into(),
            name: "Pictures".into(),
            keys: vec![1, 2],
            strip: Some(Stretch { x: 200, width: 200 }),
            slides: vec![usrdeck_core::show::Slide {
                keys: [(1, item("a"))].into(),
                strip: vec![widget("b", 200, 100), widget("c", 300, 100)],
                picture: None,
                stay: None,
            }],
            ..Show::default()
        };
        type Change = fn(&mut Page);
        let cases: [(&str, Change); 7] = [
            ("needs key 2, but something else is there", |page| {
                page.keys.insert(1, item("x"));
            }),
            ("has something on key 1, which is", |page| {
                page.shows[0].slides[0].keys.insert(0, item("x"));
            }),
            ("a widget outside of its part", |page| {
                page.shows[0].slides[0].strip[1].width = 101;
            }),
            ("has widgets that overlap", |page| {
                page.shows[0].slides[0].strip[1].x = 299;
            }),
            ("shares key 2 with another", |page| {
                page.shows.push(Show {
                    id: "other".into(),
                    keys: vec![1],
                    ..Show::default()
                });
            }),
            (
                "a widget on the page Page 1 is in the way of the slideshow Pictures",
                |page| {
                    page.strip.push(Widget {
                        x: 399,
                        width: 100,
                        dials: vec![],
                        item: item("x"),
                    });
                },
            ),
            ("test/a on the page Page 1 has no id of its own", |page| {
                page.keys.insert(0, item("b"));
            }),
        ];
        assert_eq!(problem(|profile| profile.pages[0].shows.push(show())), None);
        for (words, change) in cases {
            let problem = problem(|profile| {
                profile.pages[0].shows.push(show());
                change(&mut profile.pages[0]);
            });
            let problem = problem.unwrap_or_default();
            assert!(problem.contains(words), "{problem:?} is not {words:?}");
        }
        // The same places among the pinned items are fine, but not the same ids.
        let problem = problem(|profile| {
            profile.pages[0].shows.push(show());
            profile.pinned.shows.push(show());
        });
        assert!(problem.unwrap().contains("among the pinned items"));
    }

    #[test]
    fn the_last_profile_makes_room_for_a_new_one() {
        let folder = Folder::new();
        let mut store = Store::open(folder.0.clone()).unwrap();
        store.save(profile("other")).unwrap();
        store.delete("default").unwrap();
        assert_eq!(store.all().len(), 1);
        store.delete("other").unwrap();
        assert_eq!(store.all()[0].id, "default");
        assert!(store.delete("other").is_err());
    }

    #[test]
    fn blocks_have_to_fit() {
        use serde_json::{Value, json};
        let one = |id: &str| json!({"id": id, "kind": "when/program"});
        let problem = |change: &dyn Fn(&mut Value)| {
            let key = |id: &str| json!({"3": {"id": id, "action": "builtin/clock"}});
            let mut block = json!({
                "id": "b", "name": "B", "keys": [3], "dial": 2,
                "branches": [
                    {"id": "1", "when": one("t1"), "keys": key("k1")},
                    {"id": "2", "keys": key("k2")}
                ]
            });
            change(&mut block);
            let mut profile = profile("p");
            let page = &mut profile.pages[0];
            page.keys.remove(&3);
            page.blocks = vec![serde_json::from_value(block).unwrap()];
            check(&profile).err()
        };
        assert_eq!(problem(&|_| {}), None);
        let has = |change: &dyn Fn(&mut Value), wanted: &str| {
            let text = problem(change).unwrap_or_default();
            assert!(text.contains(wanted), "{text}");
        };
        has(&|b| b["keys"] = json!([4]), "not a part of it");
        has(
            &|b| b["branches"][0]["when"] = Value::Null,
            "never gets past",
        );
        has(
            &|b| b["branches"][1]["when"] = one("t1"),
            "no id of its own",
        );
        has(&|b| b["branches"][1]["id"] = "1".into(), "no id of its own");
        let deep = json!({"not": {"not": {"not": {"not": one("t")}}}});
        has(
            &|b| b["branches"][0]["when"] = deep.clone(),
            "groups inside",
        );
        let tests: Vec<Value> = (0..17).map(|at| one(&format!("x{at}"))).collect();
        let many = json!({"any": tests});
        has(
            &|b| b["branches"][0]["when"] = many.clone(),
            "conditions in branch 1",
        );
        let branch = |at: usize| json!({"id": at.to_string(), "when": one(&format!("y{at}"))});
        let many: Vec<Value> = (0..9).map(branch).collect();
        has(
            &|b| b["branches"] = many.clone().into(),
            "more than 8 branches",
        );
    }
}
