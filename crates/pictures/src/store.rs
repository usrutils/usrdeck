// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use image::RgbaImage;
use usrdeck_core::file::kinds::PROFILE;
use usrdeck_core::model::Profile;
use usrdeck_core::paths;

use crate::index::{Found, Index};
use crate::prepare::{decode, prepare};
use crate::{find_names, read_file};

/// Of an original.
const LARGEST: u64 = 128 * 1024 * 1024;
const LARGEST_PROFILE: u64 = 256 * 1024 * 1024;
/// Seconds. So long nobody removes a new picture, because the profile with it may not be saved.
const NEW: i64 = 60 * 60;
const DEPTH: u8 = 4;

/// A picture that usrdeck keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// For `Look::icon` and everything else that takes a picture.
    pub name: String,
    /// The name of the file that the user chose. Empty if nobody knows it any more.
    pub original: String,
    pub width: u32,
    pub height: u32,
    /// In bytes.
    pub size: u64,
    /// In seconds since 1970, like `used`.
    pub added: i64,
    pub used: i64,
}

impl Picture {
    pub(crate) fn hash(&self) -> &str {
        self.name.strip_prefix("image:").unwrap_or(&self.name)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Removed {
    pub count: usize,
    /// In bytes.
    pub size: u64,
}

/// The folder with the pictures. Several programs can use it at the same time.
#[derive(Clone, Debug)]
pub struct Store {
    folder: PathBuf,
    config: PathBuf,
}

impl Default for Store {
    fn default() -> Self {
        Self::at(paths::data().join("pictures"), paths::config())
    }
}

impl Store {
    /// For tests. Everybody else takes the default. `config` is the folder with `profiles/`.
    pub fn at(folder: PathBuf, config: PathBuf) -> Self {
        Self { folder, config }
    }

    /// Copies a picture from a file and returns its name. Takes a second or two for a large photo,
    /// so not on the thread of a window.
    pub fn add_file(&self, path: &Path) -> Result<String, String> {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        read_file(path, LARGEST)
            .and_then(|bytes| self.add(&bytes, &name))
            .map_err(|error| format!("Cannot use {name}: {error}."))
    }

    /// The same for the content of a file. The error goes on after "Cannot use this picture: ".
    pub fn add(&self, bytes: &[u8], original: &str) -> Result<String, String> {
        let prepared = prepare(bytes)?;
        let path = self.file(&prepared.hash);
        // A damaged file gets well again.
        if fs::read(&path).ok().as_ref() != Some(&prepared.bytes) {
            fs::create_dir_all(&self.folder)
                .and_then(|()| self.write(&path, &prepared.bytes))
                .map_err(|error| format!("it cannot be saved: {error}"))?;
        }
        // The picture works without the list, which is brought in line with the files later.
        if let Ok(index) = self.index() {
            let _ = index.add(&prepared.hash, original, now());
        }
        Ok(format!("image:{}", prepared.hash))
    }

    /// The file behind a name, if it is there.
    pub fn path(&self, name: &str) -> Option<PathBuf> {
        paths::picture(name)?;
        let path = self.file(name.strip_prefix("image:")?);
        path.is_file().then_some(path)
    }

    /// The pixels behind a name.
    pub fn open(&self, name: &str) -> Result<RgbaImage, String> {
        let path = self.path(name).ok_or("the picture is not there any more")?;
        Ok(decode(&read_file(&path, LARGEST)?)?.into_rgba8())
    }

    /// All pictures, the newest ones first.
    pub fn all(&self) -> Result<Vec<Picture>, String> {
        if !self.folder.is_dir() {
            return Ok(Vec::new());
        }
        self.index()?.all().map_err(|error| error.to_string())
    }

    /// Remembers that these pictures are in use, for `Picture::used`.
    pub fn mark_used(&self, names: &BTreeSet<String>) -> Result<(), String> {
        if names.is_empty() || !self.folder.is_dir() {
            return Ok(());
        }
        let hashes = names.iter().filter_map(|name| name.strip_prefix("image:"));
        self.index()?
            .mark_used(hashes, now())
            .map_err(|error| error.to_string())
    }

    /// Pictures that no profile and no setting has, without those of the last hour. `open` are profiles that may
    /// not be saved yet, or that somebody can still bring back.
    ///
    /// Fails when a profile cannot be read, because it may have some of them.
    pub fn unused<'a>(
        &self,
        open: impl IntoIterator<Item = &'a Profile>,
    ) -> Result<Vec<Picture>, String> {
        let mut used = self.names_in_files()?;
        for profile in open {
            used.append(&mut crate::names_in(profile));
        }
        let newest = now() - NEW;
        let mut all = self.all()?;
        all.retain(|picture| {
            !used.contains(&picture.name) && picture.added.max(picture.used) < newest
        });
        Ok(all)
    }

    /// Deletes what `unused` returns.
    pub fn remove_unused<'a>(
        &self,
        open: impl IntoIterator<Item = &'a Profile>,
    ) -> Result<Removed, String> {
        let unused = self.unused(open)?;
        let mut removed = Removed::default();
        if unused.is_empty() {
            return Ok(removed);
        }
        let index = self.index()?;
        for picture in unused {
            match fs::remove_file(self.file(picture.hash())) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    return Err(format!("Cannot remove {}: {error}", picture.name));
                }
                _ => {}
            }
            // Without a file, the next look at the list drops it as well.
            let _ = index.remove(picture.hash());
            removed.count += 1;
            removed.size += picture.size;
        }
        Ok(removed)
    }

    fn names_in_files(&self) -> Result<BTreeSet<String>, String> {
        let profiles = self.config.join("profiles");
        let cannot = |path: &Path, error: &dyn std::fmt::Display| {
            format!(
                "Cannot read {}: {error}. It may use some of the pictures, so none were removed.",
                path.display()
            )
        };
        let mut names = BTreeSet::new();
        let mut count = 0;
        let mut folders = vec![(self.config.clone(), DEPTH)];
        while let Some((folder, depth)) = folders.pop() {
            for entry in fs::read_dir(&folder).map_err(|error| cannot(&folder, &error))? {
                let path = entry.map_err(|error| cannot(&folder, &error))?.path();
                if path.is_dir() {
                    if depth == 0 {
                        return Err(cannot(&path, &"it is too deep inside"));
                    }
                    folders.push((path, depth - 1));
                    continue;
                }
                let bytes =
                    read_file(&path, LARGEST_PROFILE).map_err(|error| cannot(&path, &error))?;
                find_names(&bytes, &mut names);
                if folder != profiles {
                    continue;
                }
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                // The daemon puts damaged profiles aside under this name.
                if name.contains(".json.broken-") {
                    return Err(cannot(&path, &"it is damaged. Repair or delete it first"));
                }
                if name.ends_with(".json") && !name.starts_with('.') {
                    PROFILE
                        .parse::<Profile>(&bytes)
                        .map_err(|problem| cannot(&path, &problem))?;
                    count += 1;
                }
            }
        }
        // There is always one, so this is the wrong folder or a disk that is not there.
        if count == 0 {
            return Err(format!(
                "There are no profiles in {}, so no pictures were removed.",
                profiles.display()
            ));
        }
        Ok(names)
    }

    fn file(&self, hash: &str) -> PathBuf {
        self.folder.join(format!("{hash}.webp"))
    }

    /// Under another name first, so nobody sees half a picture.
    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let new = self.folder.join(format!(".{}", uuid::Uuid::new_v4()));
        let written = fs::write(&new, bytes).and_then(|()| fs::rename(&new, path));
        if written.is_err() {
            let _ = fs::remove_file(&new);
        }
        written
    }

    fn index(&self) -> Result<Index, String> {
        let mut files = BTreeMap::new();
        let entries = fs::read_dir(&self.folder)
            .map_err(|error| format!("cannot read {}: {error}", self.folder.display()))?;
        for entry in entries.flatten() {
            let path = entry.path();
            let hash = path.file_stem().unwrap_or_default().to_string_lossy();
            // Other files here are not ours to remove.
            let is_picture = path.extension().is_some_and(|ending| ending == "webp")
                && paths::picture(&format!("image:{hash}")).is_some();
            if let (true, Ok(info)) = (is_picture, entry.metadata()) {
                let found = Found {
                    size: info.len(),
                    changed: info.modified().map_or(0, seconds),
                    path: path.clone(),
                };
                files.insert(hash.into_owned(), found);
            }
        }
        Index::open(&self.folder, &files)
    }
}

fn now() -> i64 {
    seconds(SystemTime::now())
}

fn seconds(time: SystemTime) -> i64 {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    since.as_secs() as i64
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use image::ImageFormat;
    use serde_json::json;

    use super::*;
    use crate::prepare::tests::{encoded, halves};

    struct Place(tempfile::TempDir);

    impl Place {
        fn new() -> (Self, Store) {
            let place = Self(tempfile::tempdir().unwrap());
            fs::create_dir_all(place.path("config/profiles")).unwrap();
            let store = Store::at(place.path("pictures"), place.path("config"));
            (place, store)
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.path().join(name)
        }

        fn profile(&self, name: &str, icons: &[&str]) -> Profile {
            let keys: serde_json::Map<_, _> = icons
                .iter()
                .enumerate()
                .map(|(at, icon)| {
                    let id = format!("{name}-{at}");
                    let item = json!({"id": id, "action": "a/b", "look": {"icon": icon}});
                    (at.to_string(), item)
                })
                .collect();
            let profile = json!({"format": 1, "id": name, "name": name,
                "pages": [{"id": "p", "keys": keys}]});
            let path = self.path(&format!("config/profiles/{name}.json"));
            fs::write(path, profile.to_string()).unwrap();
            serde_json::from_value(profile).unwrap()
        }
    }

    fn png(width: u32) -> Vec<u8> {
        encoded(&halves(width, 10), ImageFormat::Png)
    }

    /// As if everything happened two hours ago.
    fn age(store: &Store) {
        store.all().unwrap();
        let index = rusqlite::Connection::open(store.folder.join("index.sqlite")).unwrap();
        index
            .execute(
                "UPDATE pictures SET added = added - 7200, used = used - 7200",
                [],
            )
            .unwrap();
    }

    #[test]
    fn a_picture_is_kept_once_and_without_the_original() {
        let (place, store) = Place::new();
        assert_eq!(store.all().unwrap(), []);
        let original = place.path("Cat.png");
        fs::write(&original, png(20)).unwrap();
        let name = store.add_file(&original).unwrap();
        fs::remove_file(&original).unwrap();
        assert_eq!(store.add(&png(20), "other.png").unwrap(), name);
        let all = store.all().unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!((&all[0].name, all[0].original.as_str()), (&name, "Cat.png"));
        assert_eq!((all[0].width, all[0].height), (20, 10));
        assert_eq!(store.open(&name).unwrap().dimensions(), (20, 10));
        let path = store.path(&name).unwrap();
        assert_eq!(all[0].size, path.metadata().unwrap().len());
        // Damage is repaired by adding it again.
        fs::write(&path, "x").unwrap();
        store.add(&png(20), "").unwrap();
        assert!(fs::read(&path).unwrap().len() > 1);
        assert!(store.path("image:../Cat").is_none());
        let error = store.add_file(&original).unwrap_err();
        assert!(error.starts_with("Cannot use Cat.png: "), "{error}");
    }

    #[test]
    fn the_list_comes_back() {
        let (_place, store) = Place::new();
        let name = store.add(&png(20), "a.png").unwrap();
        let index = store.folder.join("index.sqlite");
        for broken in [Some("no database at all, but quite some text"), None] {
            match broken {
                Some(text) => fs::write(&index, text).unwrap(),
                None => fs::remove_file(&index).unwrap(),
            }
            let all = store.all().unwrap();
            assert_eq!((all.len(), &all[0].name, all[0].width), (1, &name, 20));
        }
        fs::remove_file(store.path(&name).unwrap()).unwrap();
        assert_eq!(store.all().unwrap(), []);
    }

    #[test]
    fn a_newer_list_is_left_alone() {
        let (_place, store) = Place::new();
        let name = store.add(&png(20), "a.png").unwrap();
        let index = store.folder.join("index.sqlite");
        let list = rusqlite::Connection::open(&index).unwrap();
        let app: String = list
            .query_row("SELECT app FROM about", [], |row| row.get(0))
            .unwrap();
        assert!(!app.is_empty());
        list.execute_batch("PRAGMA user_version = 99").unwrap();
        drop(list);
        let before = fs::read(&index).unwrap();
        let all = store.all().unwrap();
        assert_eq!((all.len(), &all[0].name), (1, &name));
        store.add(&png(30), "b.png").unwrap();
        assert_eq!(store.all().unwrap().len(), 2);
        assert_eq!(fs::read(&index).unwrap(), before);
    }

    #[test]
    fn only_unused_pictures_are_removed() {
        let (place, store) = Place::new();
        let names: Vec<_> = (1..=5)
            .map(|n| store.add(&png(n * 10), "").unwrap())
            .collect();
        fs::write(store.folder.join("mine.webp"), "x").unwrap();
        place.profile("one", &[&names[0]]);
        fs::write(
            place.path("config/settings.toml"),
            format!("a = '{}'", names[1]),
        )
        .unwrap();
        let open = place.profile("two", &[&names[2]]);
        fs::remove_file(place.path("config/profiles/two.json")).unwrap();
        // New ones stay.
        assert_eq!(store.unused([]).unwrap(), []);
        age(&store);
        store.mark_used(&[names[3].clone()].into()).unwrap();
        let unused = store.unused([&open]).unwrap();
        assert_eq!(
            unused.iter().map(|it| &it.name).collect::<Vec<_>>(),
            [&names[4]]
        );
        let removed = store.remove_unused([&open]).unwrap();
        assert_eq!((removed.count, removed.size), (1, unused[0].size));
        let there: Vec<_> = names.iter().map(|it| store.path(it).is_some()).collect();
        assert_eq!(there, [true, true, true, true, false]);
        assert!(store.folder.join("mine.webp").exists());
        assert_eq!(store.remove_unused([&open]).unwrap(), Removed::default());
    }

    #[test]
    fn nothing_is_removed_while_a_profile_is_unreadable() {
        let (place, store) = Place::new();
        store.add(&png(20), "").unwrap();
        age(&store);
        let error = store.remove_unused([]).unwrap_err();
        assert!(error.contains("no profiles"), "{error}");
        place.profile("one", &[]);
        let bad = [
            ("bad.json", "{"),
            ("bad.json.broken-17", "{"),
            (
                "bad.json",
                r#"{"format": 99, "id": "x", "name": "x", "pages": []}"#,
            ),
        ];
        for (name, text) in bad {
            let path = place.path("config/profiles").join(name);
            fs::write(&path, text).unwrap();
            let error = store.remove_unused([]).unwrap_err();
            assert!(error.contains(name), "{error}");
            fs::remove_file(path).unwrap();
        }
        assert_eq!(store.remove_unused([]).unwrap().count, 1);
    }

    #[test]
    fn several_programs_can_add_at_once() {
        let (_place, store) = Place::new();
        std::thread::scope(|scope| {
            for thread in 0..4 {
                let store = &store;
                scope.spawn(move || {
                    for width in 1..=5 {
                        store.add(&png(width * 10 + thread % 2), "x.png").unwrap();
                    }
                });
            }
        });
        std::thread::sleep(Duration::from_millis(10));
        assert_eq!(store.all().unwrap().len(), 10);
    }
}
