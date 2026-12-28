// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Import and export of profiles: usrdeck's own file, the profiles of OpenDeck and mandoDeck, and
//! `.streamDeckProfile` files.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};

use usrdeck_core::model::{Item, Profile};
use usrdeck_pictures::Store;

mod elgato;
mod foreign;
mod known;
mod opendeck;
mod own;
mod pictures;
pub mod share;
mod sounds;

use pictures::Pictures;
pub use sounds::{Used as UsedSounds, used as used_sounds};

/// A profile with its pictures has a few MB. This is the limit for a file that is read at once.
const LARGEST_FILE: u64 = 256 * 1024 * 1024;
const MOST_PROFILES: usize = 1000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Imported {
    /// With new ids, so they never replace a profile that is there already.
    pub profiles: Vec<Profile>,
    /// What could not be taken over, for people.
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// More than one when the format has no pages and the profile has several.
    pub files: Vec<PathBuf>,
    /// What the format cannot hold, for people.
    pub notes: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Usrdeck,
    OpenDeck,
    MandoDeck,
    Elgato,
}

impl Format {
    pub const ALL: [Self; 4] = [Self::Usrdeck, Self::OpenDeck, Self::MandoDeck, Self::Elgato];

    /// The name on a command line.
    pub fn id(self) -> &'static str {
        match self {
            Self::Usrdeck => "usrdeck",
            Self::OpenDeck => "opendeck",
            Self::MandoDeck => "mandodeck",
            Self::Elgato => "elgato",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|format| format.id() == id)
    }

    /// The name for people.
    pub fn name(self) -> &'static str {
        match self {
            Self::Usrdeck => "usrdeck",
            Self::OpenDeck => "OpenDeck",
            Self::MandoDeck => "mandoDeck",
            Self::Elgato => "Elgato Stream Deck",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Usrdeck => "usrdeckprofile",
            Self::OpenDeck | Self::MandoDeck => "json",
            Self::Elgato => "streamDeckProfile",
        }
    }
}

/// Reads a file of any known format, or every profile in a folder. Pictures go into the store of
/// `usrdeck-pictures`. The profiles are not saved.
pub fn import(path: &Path) -> Result<Imported, String> {
    import_into(path, &Store::default())
}

fn import_into(path: &Path, store: &Store) -> Result<Imported, String> {
    let mut pictures = Pictures::new(store);
    let mut imported = Imported::default();
    if path.is_dir() {
        let mut files = Vec::new();
        find_profiles(path, 3, &mut files);
        files.sort();
        if files.is_empty() {
            return Err(format!("{} has no profiles", path.display()));
        }
        for file in files {
            match read(&file, &mut pictures) {
                Ok(mut one) => {
                    imported.profiles.append(&mut one.profiles);
                    imported.notes.append(&mut one.notes);
                }
                Err(error) => imported.notes.push(format!("{}: {error}", file.display())),
            }
        }
        if imported.profiles.is_empty() {
            return Err(imported.notes.join("\n"));
        }
    } else {
        imported = read(path, &mut pictures)?;
    }
    imported.profiles.iter_mut().for_each(known::link_pages);
    known::link_profiles(&mut imported.profiles);
    imported.notes.append(&mut pictures.notes);
    imported.notes = without_repeats(imported.notes);
    Ok(imported)
}

fn read(path: &Path, pictures: &mut Pictures) -> Result<Imported, String> {
    let bytes = read_file(path, LARGEST_FILE)?;
    if bytes.starts_with(b"PK") {
        return elgato::read(bytes, pictures);
    }
    let value: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|error| format!("this is not a profile that usrdeck knows: {error}"))?;
    if share::is_item(&value) {
        Err("this is a part of a page and no profile, so it needs a place on a page".into())
    } else if value.get("usrdeck").is_some() {
        own::read(value, pictures)
    } else if value.get("keys").is_some() || value.get("sliders").is_some() {
        opendeck::read(&value, path, pictures)
    } else {
        Err("this is not a profile that usrdeck knows".into())
    }
}

/// Writes one profile. Existing files are only replaced at `path` itself.
pub fn export(profile: &Profile, format: Format, path: &Path) -> Result<Report, String> {
    export_from(profile, format, path, &Store::default())
}

/// Like `export` for `Format::Usrdeck`, with the sound files inside, see `used_sounds`.
pub fn export_with_sounds(profile: &Profile, path: &Path) -> Result<Report, String> {
    let mut report = own::write(profile, path, &Store::default(), true)?;
    report.notes = without_repeats(report.notes);
    Ok(report)
}

fn export_from(
    profile: &Profile,
    format: Format,
    path: &Path,
    store: &Store,
) -> Result<Report, String> {
    let mut report = match format {
        Format::Usrdeck => own::write(profile, path, store, false),
        // Both read the same files.
        Format::OpenDeck | Format::MandoDeck => opendeck::write(profile, path, store),
        Format::Elgato => elgato::write(profile, path, store),
    }?;
    report.notes = without_repeats(report.notes);
    Ok(report)
}

fn without_repeats(notes: Vec<String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    notes
        .into_iter()
        .filter(|note| seen.insert(note.clone()))
        .collect()
}

fn find_profiles(folder: &Path, depth: u8, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        // Links are not followed, so this always ends.
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() && depth > 0 {
            find_profiles(&path, depth - 1, found);
        } else if kind.is_file() && is_profile(&path) && found.len() < MOST_PROFILES {
            found.push(path);
        }
    }
}

/// OpenDeck keeps `<device>.json` beside the folders of the devices, and that one is no profile.
fn is_profile(path: &Path) -> bool {
    match path.extension().and_then(|extension| extension.to_str()) {
        Some("json") => !path.with_extension("").is_dir(),
        Some("usrdeckprofile" | "streamDeckProfile") => true,
        _ => false,
    }
}

fn read_file(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let wrong = |error: std::io::Error| format!("cannot read {}: {error}", path.display());
    let file = std::fs::File::open(path).map_err(wrong)?;
    if !file.metadata().map_err(wrong)?.is_file() {
        return Err(format!("{} is not a file", path.display()));
    }
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(wrong)?;
    if bytes.len() as u64 > limit {
        return Err(format!("{} is too large", path.display()));
    }
    Ok(bytes)
}

/// Writes next to the file first, so a full disk does not leave half a profile.
fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".new");
    let new = path.with_file_name(name);
    std::fs::write(&new, bytes)
        .and_then(|()| std::fs::rename(&new, path))
        .map_err(|error| {
            let _ = std::fs::remove_file(&new);
            format!("cannot write {}: {error}", path.display())
        })
}

/// Everything with an action, also what is pinned, in slideshows, extras and menus.
fn each_item(profile: &mut Profile, mut change: impl FnMut(&mut Item)) {
    for item in profile.all_pages_mut().flat_map(|page| page.items_mut()) {
        change(item);
        item.parts_mut().for_each(&mut change);
    }
}

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[cfg(test)]
mod tests;
