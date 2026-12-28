// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Icon packs of the user. They are copied into `icons/<id>/` in the data folder, one folder for
//! each style, with a `pack.json` that says what it is. `docs/customize/icon-packs.md` describes
//! what can be added.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use usrdeck_core::file::kinds::PACK;
use uuid::Uuid;
use zip::ZipArchive;

use crate::read_file;

/// In one style. `usrdeck-render` has the same limit.
const MOST_ICONS: usize = 20_000;
const MOST_FILES: usize = 60_000;
const MOST_STYLES: usize = 50;
const LARGEST_ICON: u64 = 1024 * 1024;
const LARGEST_SET: u64 = 32 * 1024 * 1024;
const LARGEST_ZIP: u64 = 256 * 1024 * 1024;
/// Of everything in a pack together, unpacked.
const MOST_BYTES: u64 = 256 * 1024 * 1024;
const LARGEST_SIDE: u32 = 1024;
const MOST_NOTES: usize = 20;
const DEPTH: u8 = 6;
const ABOUT: &str = "pack.json";
/// Beside new packs that are not in place yet: the ones that they replace.
const OLD: &str = ".old";

/// A pack that the user added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pack {
    /// For `remove`, and the id of its first style.
    pub family: String,
    pub name: String,
    /// Empty when the pack does not say it, like `license` and `url`.
    pub author: String,
    pub license: String,
    pub url: String,
    /// The ids before the colon in names of icons, and the names of the styles.
    pub styles: Vec<(String, String)>,
    /// In all styles.
    pub icons: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Added {
    pub pack: Pack,
    /// What was left out, for people.
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// There is a pack with this name already. Ask, and then add it with `replace`.
    Exists(String),
    Other(String),
}

impl std::fmt::Display for Problem {
    fn fmt(&self, to: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Exists(name) => write!(to, "There is already an icon pack {name}."),
            Self::Other(text) => to.write_str(text),
        }
    }
}

impl std::error::Error for Problem {}

impl From<String> for Problem {
    fn from(text: String) -> Self {
        Self::Other(text)
    }
}

/// `pack.json`
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct About {
    family: String,
    name: String,
    style: String,
    author: String,
    license: String,
    url: String,
}

fn default_folder() -> PathBuf {
    usrdeck_core::paths::data().join("icons")
}

/// Copies a pack from a folder, a ZIP file or an Iconify set. Can take some seconds. The icon
/// lists of this program are read again, other programs have to call `reload_icon_packs`.
pub fn add(source: &Path, replace: bool) -> Result<Added, Problem> {
    let added = add_to(&default_folder(), source, replace)?;
    usrdeck_render::reload_icon_packs();
    Ok(added)
}

/// Deletes the folders of a pack, also of one that the user made by hand.
pub fn remove(family: &str) -> Result<(), String> {
    remove_from(&default_folder(), family)?;
    usrdeck_render::reload_icon_packs();
    Ok(())
}

/// The packs of the user, by name.
pub fn own() -> Vec<Pack> {
    own_in(&default_folder())
}

fn own_in(folder: &Path) -> Vec<Pack> {
    let mut packs: BTreeMap<String, Pack> = BTreeMap::new();
    for (id, path) in folders(folder) {
        let about = about(&path, &id);
        let icons = fs::read_dir(&path).into_iter().flatten().flatten();
        let icons = icons
            .filter(|file| kind(&file.file_name().to_string_lossy()).is_some())
            .count();
        let pack = packs.entry(about.family.clone()).or_insert_with(|| Pack {
            family: about.family,
            name: about.name,
            author: about.author,
            license: about.license,
            url: about.url,
            styles: Vec::new(),
            icons: 0,
        });
        pack.styles.push((id, about.style));
        pack.icons += icons;
    }
    let mut packs: Vec<Pack> = packs.into_values().collect();
    packs.sort_by_key(|pack| pack.name.to_lowercase());
    packs
}

/// Sorted by id.
fn folders(folder: &Path) -> Vec<(String, PathBuf)> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut folders: Vec<_> = entries
        .filter_map(|entry| Some((entry.file_name().into_string().ok()?, entry.path())))
        .filter(|(id, path)| !id.starts_with('.') && path.is_dir())
        .collect();
    folders.sort();
    folders
}

fn about(folder: &Path, id: &str) -> About {
    let text = read_file(&folder.join(ABOUT), LARGEST_ICON).unwrap_or_default();
    let mut about: About = PACK.parse(&text).unwrap_or_default();
    for text in [&mut about.family, &mut about.name] {
        if text.is_empty() {
            *text = id.into();
        }
    }
    about
}

fn remove_from(folder: &Path, family: &str) -> Result<(), String> {
    let mut found = false;
    for (id, path) in folders(folder) {
        if about(&path, &id).family == family {
            found = true;
            remove_folder(&path)
                .map_err(|error| format!("Cannot remove {}: {error}", path.display()))?;
        }
    }
    found
        .then_some(())
        .ok_or_else(|| format!("There is no icon pack {family} of yours."))
}

/// Of a link only the link itself.
fn remove_folder(path: &Path) -> std::io::Result<()> {
    if path.is_symlink() {
        fs::remove_file(path)
    } else {
        fs::remove_dir_all(path)
    }
}

/// What a pack has inside, by path with `/`. In memory, so nothing in it can reach other files.
type Files = BTreeMap<String, Vec<u8>>;

struct Style {
    name: String,
    /// By file name.
    icons: BTreeMap<String, Vec<u8>>,
}

struct Content {
    about: About,
    styles: Vec<Style>,
}

#[derive(Default)]
struct Notes(Vec<String>);

impl Notes {
    fn add(&mut self, note: String) {
        match self.0.len() {
            count if count < MOST_NOTES => self.0.push(note),
            MOST_NOTES => self.0.push("There is more like this.".into()),
            _ => {}
        }
    }
}

/// A pack that was read and checked, and is not among the others yet.
pub struct Ready {
    content: Content,
    notes: Notes,
}

/// From the files of a pack by their paths with `/`, which are already limited in size. `title` is
/// for one that does not say its name.
pub fn from_memory(files: BTreeMap<String, Vec<u8>>, title: &str) -> Result<Ready, String> {
    let is_hidden = |path: &str| path.split('/').any(|part| part.starts_with('.'));
    let mut files = files;
    files.retain(|path, _| {
        let name = path.rsplit('/').next().unwrap_or_default();
        is_wanted(name) && !is_hidden(path)
    });
    let mut notes = Notes::default();
    let content = from_files(files, line(title), &mut notes)?;
    check_all(content, notes)
}

impl Ready {
    pub fn name(&self) -> &str {
        &self.content.about.name
    }

    /// The id under which it will be.
    pub fn family(&self) -> String {
        family(&self.content.about, &bundled())
    }

    /// The pack that it takes the place of.
    pub fn replaces(&self) -> Option<Pack> {
        let family = self.family();
        own().into_iter().find(|pack| pack.family == family)
    }

    /// Like `packs::add`.
    pub fn keep(self, replace: bool) -> Result<Added, Problem> {
        let added = save(&default_folder(), self.content, replace, self.notes)?;
        usrdeck_render::reload_icon_packs();
        Ok(added)
    }
}

fn add_to(folder: &Path, source: &Path, replace: bool) -> Result<Added, Problem> {
    let mut notes = Notes::default();
    let content = read(source, &mut notes)?;
    let ready = check_all(content, notes)?;
    save(folder, ready.content, replace, ready.notes)
}

/// Leaves out what is no icon.
fn check_all(mut content: Content, mut notes: Notes) -> Result<Ready, String> {
    for style in &mut content.styles {
        style.icons.retain(|name, bytes| match check(name, bytes) {
            Ok(()) => true,
            Err(error) => {
                notes.add(format!("Left out {name}: {error}."));
                false
            }
        });
        if style.icons.len() > MOST_ICONS {
            return Err(format!(
                "The pack has more than {MOST_ICONS} icons in one style."
            ));
        }
    }
    content.styles.retain(|style| !style.icons.is_empty());
    if content.styles.is_empty() {
        let mut error = String::from("There are no SVG or PNG icons in it.");
        if let Some(note) = notes.0.first() {
            error += &format!(" {note}");
        }
        return Err(error);
    }
    Ok(Ready { content, notes })
}

/// The names of the packs that come with usrdeck.
fn bundled() -> BTreeSet<String> {
    let packs = usrdeck_render::icon_packs().iter();
    let packs = packs.filter(|pack| pack.folder.is_none());
    let names = packs.flat_map(|pack| [pack.id.to_string(), pack.family.to_string()]);
    // Names of pictures start with this.
    names.chain(["image".into()]).collect()
}

fn family(about: &About, bundled: &BTreeSet<String>) -> String {
    let mut family = slug(&about.name);
    if bundled.contains(&family) {
        family += "-own";
    }
    family
}

/// Writes everything beside the packs first, so a full disk leaves no half pack.
fn save(folder: &Path, content: Content, replace: bool, notes: Notes) -> Result<Added, Problem> {
    let own = folders(folder);
    let bundled = bundled();
    let family = family(&content.about, &bundled);
    let old: Vec<PathBuf> = own
        .iter()
        .filter(|(id, path)| *id == family || about(path, id).family == family)
        .map(|(_, path)| path.clone())
        .collect();
    if !old.is_empty() && !replace {
        return Err(Problem::Exists(content.about.name));
    }

    let mut taken: BTreeSet<String> = own.into_iter().map(|(id, _)| id).collect();
    taken.extend(bundled);
    for path in &old {
        taken.remove(&*path.file_name().unwrap_or_default().to_string_lossy());
    }
    let work = folder.join(format!(".new-{}", Uuid::new_v4()));
    let mut pack = Pack {
        family: family.clone(),
        name: content.about.name.clone(),
        author: content.about.author.clone(),
        license: content.about.license.clone(),
        url: content.about.url.clone(),
        styles: Vec::new(),
        icons: 0,
    };
    let saved = (|| -> std::io::Result<()> {
        for (number, style) in content.styles.iter().enumerate() {
            let mut id = match number {
                0 => family.clone(),
                _ => format!("{family}-{}", slug(&style.name)),
            };
            while !taken.insert(id.clone()) {
                id += "-2";
            }
            let place = work.join(&id);
            fs::create_dir_all(&place)?;
            for (name, bytes) in &style.icons {
                fs::write(place.join(name), bytes)?;
            }
            let about = About {
                family: family.clone(),
                style: style.name.clone(),
                ..content.about.clone()
            };
            let about = PACK.to_text(&about).map_err(std::io::Error::other)?;
            fs::write(place.join(ABOUT), about)?;
            pack.icons += style.icons.len();
            pack.styles.push((id, style.name.clone()));
        }
        Ok(())
    })();
    let new: Vec<&str> = pack.styles.iter().map(|(id, _)| id.as_str()).collect();
    let moved = match saved {
        Ok(()) => swap(&work, folder, &new, &old, &mut |from, to| {
            fs::rename(from, to)
        }),
        Err(error) => Err((error, true)),
    };
    let lost = matches!(moved, Err((_, false)));
    if !lost {
        let _ = fs::remove_dir_all(&work);
    }
    moved.map_err(|(error, _)| {
        let mut text = format!("The pack cannot be saved: {error}");
        if lost {
            let place = work.join(OLD);
            text += &format!(". What was there before is in {}", place.display());
        }
        text
    })?;
    Ok(Added {
        pack,
        notes: notes.0,
    })
}

/// Moves the old packs into `work` and the new ones from there into `folder`. After an error
/// everything is as before if the second value is true. If not, old packs are still in `work`.
fn swap(
    work: &Path,
    folder: &Path,
    new: &[&str],
    old: &[PathBuf],
    rename: &mut dyn FnMut(&Path, &Path) -> std::io::Result<()>,
) -> Result<(), (std::io::Error, bool)> {
    let aside = work.join(OLD);
    let place = |path: &Path| aside.join(path.file_name().unwrap_or_default());
    fs::create_dir_all(&aside).map_err(|error| (error, true))?;
    let mut away = Vec::new();
    let mut done = Vec::new();
    let mut moved = Ok(());
    for path in old {
        moved = moved.and_then(|()| rename(path, &place(path)));
        if moved.is_ok() {
            away.push(path);
        }
    }
    for id in new {
        let path = folder.join(id);
        moved = moved.and_then(|()| rename(&work.join(id), &path));
        if moved.is_ok() {
            done.push(path);
        }
    }
    moved.map_err(|error| {
        for path in done {
            let _ = fs::remove_dir_all(path);
        }
        let mut is_back = true;
        for path in away {
            is_back &= rename(&place(path), path).is_ok();
        }
        (error, is_back)
    })
}

fn read(source: &Path, notes: &mut Notes) -> Result<Content, String> {
    let is_main = source.file_name().is_some_and(|name| name == "pack.toml");
    let source = source.parent().filter(|_| is_main).unwrap_or(source);
    let title = if source.is_dir() {
        source.file_name()
    } else {
        source.file_stem()
    };
    let title = line(&title.unwrap_or_default().to_string_lossy());
    let shown = source.display();
    if source.is_dir() {
        return from_files(from_folder(source, notes)?, title, notes);
    }
    let cannot = |error: String| format!("Cannot read {shown}: {error}.");
    let bytes = read_file(source, LARGEST_ZIP).map_err(cannot)?;
    if bytes.starts_with(b"PK") {
        return from_files(unpack(bytes)?, title, notes);
    }
    let is_json = source.extension().is_some_and(|ending| ending == "json");
    if is_json && bytes.len() as u64 <= LARGEST_SET {
        let set = serde_json::from_slice(&bytes);
        let set = set.map_err(|error| cannot(error.to_string()))?;
        return from_set(&set, title, notes);
    }
    Err(format!(
        "{shown} is not an icon pack. Choose a folder, a ZIP file or an Iconify JSON file."
    ))
}

fn is_wanted(name: &str) -> bool {
    kind(name).is_some() || matches!(name, "pack.toml" | "icons.json")
}

fn kind(name: &str) -> Option<&'static str> {
    let (stem, ending) = name.rsplit_once('.')?;
    if stem.is_empty() || name.starts_with('.') {
        return None;
    }
    ["svg", "png"]
        .into_iter()
        .find(|kind| ending.eq_ignore_ascii_case(kind))
}

fn limit(name: &str) -> u64 {
    match name {
        "icons.json" => LARGEST_SET,
        _ => LARGEST_ICON,
    }
}

fn from_folder(root: &Path, notes: &mut Notes) -> Result<Files, String> {
    let cannot = |path: &Path, error: &dyn std::fmt::Display| {
        format!("Cannot read {}: {error}.", path.display())
    };
    let root = root.canonicalize().map_err(|error| cannot(root, &error))?;
    let mut files = Files::new();
    let (mut seen, mut total) = (0, 0);
    let mut open = vec![(root.clone(), String::new(), DEPTH)];
    while let Some((folder, inside, depth)) = open.pop() {
        for entry in fs::read_dir(&folder).map_err(|error| cannot(&folder, &error))? {
            let entry = entry.map_err(|error| cannot(&folder, &error))?;
            seen += 1;
            if seen > MOST_FILES {
                return Err("There are too many files in this folder for an icon pack.".into());
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let inside = format!("{inside}{name}");
            let kind = entry.file_type().map_err(|error| cannot(&folder, &error))?;
            if kind.is_dir() {
                if depth > 0 {
                    open.push((entry.path(), inside + "/", depth - 1));
                }
                continue;
            }
            if !is_wanted(&name) {
                continue;
            }
            // Icon themes use links for second names. They may not lead out of the pack.
            let path = entry.path().canonicalize();
            let Some(path) = path.ok().filter(|path| path.starts_with(&root)) else {
                notes.add(format!("Left out {inside}: it is outside of the pack."));
                continue;
            };
            match read_file(&path, limit(&name)) {
                Ok(bytes) => {
                    total += bytes.len() as u64;
                    if total > MOST_BYTES {
                        return Err(too_large());
                    }
                    files.insert(inside, bytes);
                }
                Err(error) => notes.add(format!("Left out {inside}: {error}.")),
            }
        }
    }
    Ok(files)
}

fn too_large() -> String {
    format!("The pack has more than {} MB.", MOST_BYTES / 1024 / 1024)
}

/// The sizes that the file claims are not trusted.
fn unpack(bytes: Vec<u8>) -> Result<Files, String> {
    let damaged = |error: &dyn std::fmt::Display| format!("The ZIP file is damaged: {error}.");
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|error| damaged(&error))?;
    if archive.len() > MOST_FILES {
        return Err("There are too many files in this ZIP file for an icon pack.".into());
    }
    let mut files = Files::new();
    let mut total = 0;
    for number in 0..archive.len() {
        let file = archive.by_index(number).map_err(|error| damaged(&error))?;
        let path = file.name().map_err(|error| damaged(&error))?;
        let path = path.replace('\\', "/");
        if path.starts_with('/') || path.split('/').any(|part| part == "..") {
            return Err(format!("The ZIP file has a forbidden path in it: {path}"));
        }
        let name = path.rsplit('/').next().unwrap_or_default();
        let is_hidden = path
            .split('/')
            .any(|part| part.starts_with('.') || part == "__MACOSX");
        if !file.is_file() || is_hidden || !is_wanted(name) {
            continue;
        }
        let limit = limit(name);
        let mut content = Vec::new();
        file.take(limit + 1)
            .read_to_end(&mut content)
            .map_err(|error| damaged(&error))?;
        total += content.len() as u64;
        if total > MOST_BYTES {
            return Err(too_large());
        }
        // `check` reports icons that are too large.
        files.insert(path, content);
    }
    Ok(files)
}

fn from_files(mut files: Files, title: String, notes: &mut Notes) -> Result<Content, String> {
    // Many ZIP files have one folder with everything in it.
    while let Some(first) = files.keys().next() {
        let Some((folder, _)) = first.split_once('/') else {
            break;
        };
        let folder = format!("{folder}/");
        if !files.keys().all(|path| path.starts_with(&folder)) {
            break;
        }
        files = files
            .into_iter()
            .map(|(path, bytes)| (path[folder.len()..].to_string(), bytes))
            .collect();
    }
    if let Some(text) = files.remove("pack.toml") {
        return from_toml(&text, files, title, notes);
    }
    if let Some(set) = files.get("icons.json") {
        let set: Value = serde_json::from_slice(set)
            .map_err(|error| format!("Cannot read icons.json: {error}."))?;
        if set["icons"].is_object() {
            return from_set(&set, title, notes);
        }
    }
    let style = Style {
        name: String::new(),
        icons: flat(files, notes),
    };
    Ok(Content {
        about: About {
            name: title,
            ..About::default()
        },
        styles: vec![style],
    })
}

/// Icons in folders get the name of the folder when there are two with the same name.
fn flat(files: Files, notes: &mut Notes) -> BTreeMap<String, Vec<u8>> {
    let mut icons = BTreeMap::new();
    // What is further outside keeps its name.
    let mut files: Vec<_> = files.into_iter().collect();
    files.sort_by_key(|(path, _)| path.matches('/').count());
    for (path, bytes) in files {
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", &path));
        if kind(name).is_none() {
            continue;
        }
        let long = format!("{}-{name}", folder.replace('/', "-"));
        let free = [name, &long]
            .into_iter()
            .find(|name| !icons.contains_key(*name));
        match free {
            Some(name) => {
                icons.insert(name.to_string(), bytes);
            }
            None => notes.add(format!("Left out {path}: the name is there twice.")),
        }
    }
    icons
}

/// The same file that usrfm reads. What it says about icons for file types is no use here.
fn from_toml(
    text: &[u8],
    files: Files,
    title: String,
    notes: &mut Notes,
) -> Result<Content, String> {
    let text = std::str::from_utf8(text).map_err(|_| "pack.toml is not UTF-8 text.")?;
    let toml: toml::Table = text
        .parse()
        .map_err(|error| format!("pack.toml has a mistake:\n{error}"))?;
    let word = |key: &str| toml.get(key).and_then(|it| it.as_str()).map(line);
    let about = About {
        name: word("name")
            .filter(|name| !name.is_empty())
            .unwrap_or(title),
        author: word("author").unwrap_or_default(),
        license: word("license").unwrap_or_default(),
        url: word("url").filter(|url| is_web(url)).unwrap_or_default(),
        ..About::default()
    };
    let mut styles: Vec<Style> = Vec::new();
    let mut shared = files.clone();
    let tables = toml.get("styles").and_then(|it| it.as_array());
    for table in tables.into_iter().flatten().take(MOST_STYLES) {
        let word = |key: &str| table.get(key).and_then(|it| it.as_str());
        let (Some(name), Some(folder)) = (word("name").map(line), word("folder")) else {
            notes.add("[[styles]] needs a \"name\" and a \"folder\", both in quotes.".into());
            continue;
        };
        let folder = folder.trim_start_matches("./").trim_end_matches('/');
        let inside = format!("{folder}/");
        let of_style: Files = files
            .range(inside.clone()..)
            .take_while(|(path, _)| path.starts_with(&inside))
            .map(|(path, bytes)| (path[inside.len()..].to_string(), bytes.clone()))
            .collect();
        shared.retain(|path, _| !path.starts_with(&inside));
        if of_style.is_empty() {
            notes.add(format!(
                "[[styles]] There are no icons in the folder {folder}."
            ));
        } else if styles.iter().any(|style| style.name == name) {
            notes.add(format!("[[styles]] {name} is there twice."));
        } else {
            styles.push(Style {
                name,
                icons: flat(of_style, notes),
            });
        }
    }
    let shared = flat(shared, notes);
    if styles.is_empty() {
        styles.push(Style {
            name: String::new(),
            icons: shared,
        });
    } else {
        // Icons beside pack.toml belong to every style that has no own one.
        for style in &mut styles {
            for (name, bytes) in &shared {
                let icons = &mut style.icons;
                icons.entry(name.clone()).or_insert_with(|| bytes.clone());
            }
        }
    }
    Ok(Content { about, styles })
}

/// An Iconify set, as in the npm packages `@iconify-json/*`.
fn from_set(set: &Value, title: String, notes: &mut Notes) -> Result<Content, String> {
    let Some(icons) = set["icons"].as_object() else {
        return Err("This JSON file is not an Iconify set.".into());
    };
    let word = |value: &Value| value.as_str().map(line).unwrap_or_default();
    let info = &set["info"];
    let license = &info["license"];
    let name = [&info["name"], &set["prefix"]].map(word);
    let about = About {
        name: name
            .into_iter()
            .find(|name| !name.is_empty())
            .unwrap_or(title),
        author: word(&info["author"]["name"]),
        license: [&license["spdx"], &license["title"]]
            .map(word)
            .into_iter()
            .find(|name| !name.is_empty())
            .unwrap_or_default(),
        url: Some(word(&info["author"]["url"]))
            .filter(|url| is_web(url))
            .unwrap_or_default(),
        ..About::default()
    };
    let draw = |icon: &Value| {
        let side = |key: &str, usual: f64| {
            let own = icon[key].as_f64().or(set[key].as_f64());
            own.unwrap_or(usual)
        };
        let (left, top) = (side("left", 0.), side("top", 0.));
        let (width, height) = (side("width", 16.), side("height", 16.));
        let body = icon["body"].as_str()?;
        Some(format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="{left} {top} {width} {height}">{body}</svg>"#
        ))
    };
    let mut found = BTreeMap::new();
    let mut total = 0;
    let aliases = set["aliases"].as_object();
    let aliases = aliases.into_iter().flatten().filter_map(|(name, alias)| {
        // Turned icons would need another drawing, and few sets have them.
        let is_plain = alias.as_object()?.keys().all(|key| key == "parent");
        let icon = icons.get(alias["parent"].as_str()?)?;
        is_plain.then_some((name, icon))
    });
    for (name, icon) in icons.iter().chain(aliases) {
        let Some(svg) = draw(icon) else {
            notes.add(format!("Left out {}: it has no drawing.", line(name)));
            continue;
        };
        total += svg.len() as u64;
        if total > MOST_BYTES {
            return Err(too_large());
        }
        found.insert(format!("{name}.svg"), svg.into_bytes());
    }
    let style = Style {
        name: String::new(),
        icons: found,
    };
    Ok(Content {
        about,
        styles: vec![style],
    })
}

/// The name becomes the name of a file, and the icon has to be one.
fn check(name: &str, bytes: &[u8]) -> Result<(), String> {
    let is_plain = name.len() <= 200
        && !name.starts_with('.')
        && !name.contains(['/', '\\'])
        && !name.contains(char::is_control);
    if !is_plain {
        return Err("the name cannot be used".into());
    }
    if bytes.len() as u64 > LARGEST_ICON {
        return Err("it is larger than 1 MB".into());
    }
    if kind(name) == Some("png") {
        let reader = image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Png);
        let (width, height) = reader
            .into_dimensions()
            .map_err(|_| "it is not a PNG file")?;
        if width.max(height) > LARGEST_SIDE {
            return Err(format!("it is larger than {LARGEST_SIDE} pixels"));
        }
    } else if !std::str::from_utf8(bytes).is_ok_and(|text| text.contains("<svg")) {
        return Err("it is not an SVG file".into());
    }
    Ok(())
}

/// Text from a pack that is shown in one line.
fn line(text: &str) -> String {
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(100)
        .collect();
    text.trim().to_string()
}

fn is_web(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// The part before the colon: small letters, digits and hyphens.
fn slug(name: &str) -> String {
    let mut slug = String::new();
    for letter in name.chars().flat_map(char::to_lowercase) {
        if letter.is_ascii_alphanumeric() {
            slug.push(letter);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        "pack".into()
    } else {
        slug.into()
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use serde_json::json;
    use zip::write::SimpleFileOptions;

    use super::*;
    use crate::prepare::tests::{encoded, halves};

    const SVG: &str = r#"<svg viewBox="0 0 1 1"><path d="M0 0h1"/></svg>"#;

    struct Place(tempfile::TempDir);

    impl Place {
        fn new() -> Self {
            Self(tempfile::tempdir().unwrap())
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.path().join(name)
        }

        fn write(&self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
            let path = self.path(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, content).unwrap();
            path
        }

        fn zip(&self, name: &str, files: &[(&str, &[u8])]) -> PathBuf {
            let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
            for (name, bytes) in files {
                let options = SimpleFileOptions::default();
                archive.start_file(*name, options).unwrap();
                archive.write_all(bytes).unwrap();
            }
            self.write(name, archive.finish().unwrap().into_inner())
        }

        fn add(&self, source: &Path) -> Result<Added, Problem> {
            add_to(&self.path("icons"), source, false)
        }

        fn names(&self, id: &str) -> Vec<String> {
            let files = fs::read_dir(self.path("icons").join(id)).unwrap();
            let mut names: Vec<_> = files
                .map(|file| file.unwrap().file_name().into_string().unwrap())
                .filter(|name| name != ABOUT)
                .collect();
            names.sort();
            names
        }
    }

    #[test]
    fn a_folder_becomes_a_pack() {
        let place = Place::new();
        place.write("My Games/sword.svg", SVG);
        let png = encoded(&halves(8, 8), image::ImageFormat::Png);
        place.write("My Games/shield.PNG", png);
        place.write("My Games/more/sword.svg", SVG);
        place.write("My Games/notes.txt", "x");
        place.write("My Games/broken.svg", "hello");
        place.write("secret.svg", SVG);
        // Windows lets only administrators make links.
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink("../secret.svg", place.path("My Games/link.svg")).unwrap();
            symlink("sword.svg", place.path("My Games/blade.svg")).unwrap();
        }
        #[cfg(windows)]
        place.write("My Games/blade.svg", SVG);
        let added = place.add(&place.path("My Games")).unwrap();
        assert_eq!(added.pack.styles, [("my-games".into(), String::new())]);
        let notes = if cfg!(unix) { 2 } else { 1 };
        assert_eq!(added.notes.len(), notes, "{:?}", added.notes);
        let names = ["blade.svg", "more-sword.svg", "shield.PNG", "sword.svg"];
        assert_eq!(place.names("my-games"), names);
        assert_eq!(added.pack.icons, 4);
        assert_eq!(own_in(&place.path("icons")), [added.pack]);
        // Nothing else is left behind.
        assert_eq!(fs::read_dir(place.path("icons")).unwrap().count(), 1);
    }

    #[test]
    fn packs_are_replaced_and_removed() {
        let place = Place::new();
        let icons = place.path("icons");
        let one = place.zip("Set.zip", &[("a.svg", SVG.as_bytes())]);
        place.add(&one).unwrap();
        assert_eq!(place.add(&one), Err(Problem::Exists("Set".into())));
        let two = place.zip("Set.zip", &[("b.svg", SVG.as_bytes())]);
        add_to(&icons, &two, true).unwrap();
        assert_eq!(place.names("set"), ["b.svg"]);
        // Made by hand.
        place.write("icons/hand/c.svg", SVG);
        assert_eq!(own_in(&icons).len(), 2);
        fs::create_dir_all(place.path("linked")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(place.path("linked"), icons.join("link")).unwrap();
        #[cfg(windows)]
        place.write("icons/link/c.svg", SVG);
        for family in ["set", "hand", "link"] {
            remove_from(&icons, family).unwrap();
        }
        assert!(place.path("linked").exists());
        assert_eq!(own_in(&icons), []);
        for wrong in ["set", "", "..", "ph", "../linked"] {
            assert!(remove_from(&icons, wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn old_packs_survive_every_failed_move() {
        // Two old and two new packs are four moves. After a failed one the rest goes back.
        for (fails, back_works) in (0..4).flat_map(|at| [(at, true), (at, false)]) {
            let place = Place::new();
            place.write("icons/set/old.svg", SVG);
            place.write("icons/set-bold/old.svg", SVG);
            place.write("work/set/new.svg", SVG);
            place.write("work/set-thin/new.svg", SVG);
            let icons = place.path("icons");
            let old = [icons.join("set"), icons.join("set-bold")];
            let mut count = 0;
            let mut rename = |from: &Path, to: &Path| {
                count += 1;
                if count == fails + 1 || (count > fails && !back_works) {
                    return Err(std::io::Error::other("no"));
                }
                fs::rename(from, to)
            };
            let work = place.path("work");
            let new = ["set", "set-thin"];
            let (_, is_back) = swap(&work, &icons, &new, &old, &mut rename).unwrap_err();
            assert_eq!(is_back, back_works || fails == 0, "{fails}");
            assert!(!icons.join("set-thin").exists());
            for path in old {
                let aside = work.join(OLD).join(path.file_name().unwrap());
                let kept = if path.exists() { &path } else { &aside };
                assert!(kept.join("old.svg").exists(), "{fails} {back_works}");
                assert!(!is_back || path.exists());
            }
        }
    }

    #[test]
    fn styles_and_names_from_pack_toml() {
        let place = Place::new();
        let toml = r#"
            name = "Berries"
            author = "Mia"
            license = "CC0-1.0"
            url = "javascript:x"
            colors = "original"
            [[styles]]
            name = "Line"
            folder = "./line/"
            [[styles]]
            name = "Filled in"
            folder = "filled"
            [[styles]]
            name = "Outside"
            folder = "../.."
            [icons]
            home = "bush.svg"
        "#;
        let svg = SVG.as_bytes();
        let zip = place.zip(
            "x.zip",
            &[
                ("berries/pack.toml", toml.as_bytes()),
                ("berries/both.svg", svg),
                ("berries/line/bush.svg", svg),
                ("berries/filled/bush.svg", svg),
                ("__MACOSX/berries/._both.svg", b"x"),
            ],
        );
        let added = place.add(&zip).unwrap();
        let pack = &added.pack;
        assert_eq!(
            (pack.family.as_str(), pack.name.as_str()),
            ("berries", "Berries")
        );
        assert_eq!((pack.author.as_str(), pack.url.as_str()), ("Mia", ""));
        let ids: Vec<_> = pack.styles.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["berries", "berries-filled-in"]);
        assert_eq!(added.notes.len(), 1, "{:?}", added.notes);
        for id in ids {
            assert_eq!(place.names(id), ["both.svg", "bush.svg"]);
        }
        assert_eq!(own_in(&place.path("icons")).len(), 1);
        remove_from(&place.path("icons"), "berries").unwrap();
        assert_eq!(own_in(&place.path("icons")), []);

        let bad = place.zip("y.zip", &[("pack.toml", b"name = "), ("a.svg", svg)]);
        let error = place.add(&bad).unwrap_err().to_string();
        assert!(error.contains("pack.toml has a mistake"), "{error}");
    }

    #[test]
    fn iconify_sets() {
        let place = Place::new();
        let set = json!({
            "prefix": "tabler", "width": 24, "height": 24,
            "icons": {
                "home": {"body": "<path d='M0 0h1'/>"},
                "wide": {"body": "<path d='M0 0h1'/>", "width": 48},
                "../evil": {"body": "<path/>"},
                "empty": {},
            },
            "aliases": {"house": {"parent": "home"}, "turned": {"parent": "home", "rotate": 1}},
        });
        let added = place
            .add(&place.write("icons.json", set.to_string()))
            .unwrap();
        // The bundled pack keeps its name.
        assert_eq!(added.pack.family, "tabler-own");
        assert_eq!(added.notes.len(), 2, "{:?}", added.notes);
        let names = ["home.svg", "house.svg", "wide.svg"];
        assert_eq!(place.names("tabler-own"), names);
        let text = fs::read_to_string(place.path("icons/tabler-own/wide.svg")).unwrap();
        assert!(text.contains(r#"viewBox="0 0 48 24""#), "{text}");
    }

    #[test]
    fn bad_packs_are_refused() {
        let place = Place::new();
        let svg = SVG.as_bytes();
        let large = vec![b' '; 1024 * 1024 + 1];
        let mut huge = halves(1100, 4);
        huge.put_pixel(0, 0, image::Rgba([1; 4]));
        let huge = encoded(&huge, image::ImageFormat::Png);
        let cases = [
            (
                place.zip("a.zip", &[("x/../../a.svg", svg)]),
                "forbidden path",
            ),
            (place.zip("b.zip", &[("/a.svg", svg)]), "forbidden path"),
            (place.zip("c.zip", &[("a.svg", &large)]), "larger than 1 MB"),
            (place.zip("d.zip", &[("a.png", &huge)]), "1024 pixels"),
            (place.zip("e.zip", &[("a.txt", svg)]), "no SVG or PNG"),
            (place.write("f.zip", "PK\x03\x04 cut off"), "damaged"),
            (place.write("g.json", "{}"), "not an Iconify set"),
            (place.write("h.svg", SVG), "not an icon pack"),
            (place.path("gone"), "Cannot read"),
        ];
        for (path, expected) in cases {
            let error = place.add(&path).unwrap_err().to_string();
            assert!(error.contains(expected), "{error}");
        }
        assert!(!place.path("icons").exists());
        assert!(!place.path("a.svg").exists());
    }

    #[test]
    fn slugs() {
        for (name, expected) in [
            ("My Games!", "my-games"),
            ("  ", "pack"),
            ("Ünï 2", "n-2"),
            ("..", "pack"),
        ] {
            assert_eq!(slug(name), expected);
        }
    }
}
