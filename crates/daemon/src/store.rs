// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Profiles on disk, one JSON file for each.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use usrdeck_core::model::{FORMAT, Item, Page, Profile};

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
        let text = match fs::read(path) {
            Ok(text) => text,
            Err(error) => {
                eprintln!("usrdeckd: cannot read {}: {error}", path.display());
                self.taken.insert(id);
                return;
            }
        };
        match serde_json::from_slice::<Profile>(&text) {
            Ok(profile) if profile.format > FORMAT => {
                eprintln!(
                    "usrdeckd: {} is from a newer version of usrdeck, so it is left alone",
                    path.display()
                );
                self.taken.insert(id);
            }
            Ok(mut profile) => {
                // Copied by hand, a file still has the old name inside.
                profile.id.clone_from(&id);
                repair(&mut profile);
                self.profiles.insert(id, profile);
            }
            Err(error) => {
                let time = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default();
                let aside = path.with_extension(format!("json.broken-{}", time.as_secs()));
                eprintln!("usrdeckd: {} is broken: {error}", path.display());
                match fs::rename(path, &aside) {
                    Ok(()) => eprintln!("usrdeckd: it is now called {}", aside.display()),
                    Err(error) => {
                        eprintln!("usrdeckd: cannot rename it: {error}");
                        self.taken.insert(id);
                    }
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
        self.profiles.values().find_map(|profile| {
            let mut items = profile.pages.iter().flat_map(Page::items);
            items.find(|item| item.id == id).map(|item| (profile, item))
        })
    }

    /// The place for the settings of an item, for a change that is written with `write_again`.
    pub fn item_mut(&mut self, id: &str) -> Option<(&str, &mut Item)> {
        self.profiles.iter_mut().find_map(|(profile, content)| {
            let mut items = content.pages.iter_mut().flat_map(|page| {
                let widgets = page.strip.iter_mut().map(|widget| &mut widget.item);
                page.keys
                    .values_mut()
                    .chain(page.dials.values_mut())
                    .chain(widgets)
            });
            items
                .find(|item| item.id == id)
                .map(|item| (profile.as_str(), item))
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

    fn write(&self, profile: &Profile) -> Result<(), String> {
        let mut text = serde_json::to_vec_pretty(profile).map_err(|error| error.to_string())?;
        text.push(b'\n');
        let path = self.path(&profile.id);
        write(&path, &text).map_err(|error| format!("cannot save {}: {error}", path.display()))
    }
}

/// Replaces a file as a whole, so that a crash or a full disk leaves the old one.
pub fn write(path: &Path, content: &[u8]) -> io::Result<()> {
    // Some people keep their settings elsewhere and have a link here.
    let path = path.canonicalize().unwrap_or_else(|_| path.into());
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let new = path.with_file_name(format!(".{name}.new"));
    let result = File::create(&new)
        .and_then(|mut file| {
            file.write_all(content)?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&new, &path));
    if result.is_err() {
        let _ = fs::remove_file(&new);
    }
    result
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
    let mut pages = HashSet::new();
    let mut items = HashSet::new();
    for page in &profile.pages {
        if page.id.is_empty() || !pages.insert(&page.id) {
            return Err(format!("the page {} has no id of its own", page.name));
        }
        if let Some(item) = page
            .items()
            .find(|item| item.id.is_empty() || !items.insert(&item.id))
        {
            return Err(format!(
                "{} on the page {} has no id of its own",
                item.action, page.name
            ));
        }
        for widget in &page.strip {
            if !page.is_free(widget.x, widget.width, Some(&widget.item.id)) {
                return Err(format!("widgets overlap on the page {}", page.name));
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
    let mut items = HashSet::new();
    for page in &mut profile.pages {
        make_unique(&mut page.id, &mut pages, "page");
        let widgets = page.strip.iter_mut().map(|widget| &mut widget.item);
        let all = page
            .keys
            .values_mut()
            .chain(page.dials.values_mut())
            .chain(widgets);
        for item in all {
            make_unique(&mut item.id, &mut items, &format!("{}-item", profile.id));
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
        }
    }

    fn profile(id: &str) -> Profile {
        Profile {
            format: FORMAT,
            id: id.into(),
            name: id.into(),
            pages: vec![first_page()],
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
        use std::os::unix::fs::MetadataExt;
        let folder = Folder::new();
        let mut store = Store::open(folder.0.clone()).unwrap();
        let path = folder.0.join("default.json");
        // Who opened the old file still reads all of it.
        let mut old = File::open(&path).unwrap();
        let mut renamed = store.get("default").unwrap().clone();
        renamed.name = "Renamed".into();
        store.save(renamed.clone()).unwrap();
        let mut text = String::new();
        io::Read::read_to_string(&mut old, &mut text).unwrap();
        assert!(text.contains("\"Default\""));
        assert_ne!(
            old.metadata().unwrap().ino(),
            path.metadata().unwrap().ino()
        );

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
}
