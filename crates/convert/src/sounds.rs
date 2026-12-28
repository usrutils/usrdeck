// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Sound files inside of an exported profile, for those who want that.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use serde_json::json;
use usrdeck_core::model::{Item, Profile};

use crate::{each_item, read_file};

/// Of all files together. In the export they need a third more, and an import still has to take it.
const MOST: u64 = 150 * 1024 * 1024;
const INSIDE: &str = "sound:";

#[derive(Serialize, Deserialize)]
pub struct File {
    name: String,
    /// Base64.
    data: String,
}

pub type Files = BTreeMap<String, File>;

/// The sound files that the keys of a profile play.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Used {
    /// Each file once, with its size in bytes.
    pub files: Vec<(PathBuf, u64)>,
    pub missing: Vec<PathBuf>,
}

impl Used {
    pub fn size(&self) -> u64 {
        self.files.iter().map(|(_, size)| size).sum()
    }

    pub fn fits(&self) -> bool {
        self.size() <= MOST
    }
}

fn path_of(item: &Item) -> Option<&str> {
    let path = item.settings.get("file")?.as_str()?;
    (item.action == "soundboard/play" && !path.is_empty()).then_some(path)
}

/// Which sound files an export could take along, and how large they are.
pub fn used(profile: &Profile) -> Used {
    let mut paths = Vec::new();
    // It only looks, but there is just one way to all items.
    each_item(&mut profile.clone(), |item| {
        paths.extend(path_of(item).map(PathBuf::from));
    });
    paths.sort();
    paths.dedup();
    let mut used = Used::default();
    for path in paths {
        match std::fs::metadata(&path) {
            Ok(about) if about.is_file() => used.files.push((path, about.len())),
            _ => used.missing.push(path),
        }
    }
    used
}

/// Puts the files into the export, and their names there in place of the paths.
pub fn embed(profile: &mut Profile, notes: &mut Vec<String>) -> Result<Files, String> {
    let used = used(profile);
    if !used.fits() {
        return Err(format!(
            "the sound files have {} MB together, and an export can take {} MB",
            used.size().div_ceil(1024 * 1024),
            MOST / 1024 / 1024
        ));
    }
    for path in &used.missing {
        notes.push(format!("Left out a sound: {} is not there", path.display()));
    }
    let (mut files, mut names) = (Files::new(), BTreeMap::new());
    for (number, (path, _)) in used.files.into_iter().enumerate() {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let file = File {
            name: name.into_owned(),
            data: STANDARD.encode(read_file(&path, MOST)?),
        };
        files.insert(number.to_string(), file);
        names.insert(
            path.to_string_lossy().into_owned(),
            format!("{INSIDE}{number}"),
        );
    }
    rename(profile, &names);
    Ok(files)
}

/// Saves the files in `folder` and lets the keys play them. They come from other people, so only
/// real sounds are kept, and none of them gets out of the folder or replaces a file.
pub fn unpack(profile: &mut Profile, files: Files, folder: &Path, notes: &mut Vec<String>) {
    let mut names = BTreeMap::new();
    for (number, file) in files {
        let bytes = STANDARD
            .decode(&file.data)
            .map_err(|error| error.to_string());
        let kept = bytes.and_then(|bytes| usrdeck_soundboard::keep(&bytes, &file.name, folder));
        match kept {
            Ok(path) => {
                let path = path.to_string_lossy().into_owned();
                names.insert(format!("{INSIDE}{number}"), path);
            }
            Err(problem) => notes.push(format!("Left out a sound: {problem}")),
        }
    }
    rename(profile, &names);
}

fn rename(profile: &mut Profile, names: &BTreeMap<String, String>) {
    each_item(profile, |item| {
        if let Some(new) = path_of(item).and_then(|path| names.get(path)) {
            item.settings["file"] = json!(new);
        }
    });
    let made = profile.soundboards.iter_mut();
    for placed in made.flat_map(|made| &mut made.sounds) {
        if let Some(new) = names.get(&placed.sound.source)
            && placed.sound.board.is_empty()
        {
            placed.sound.source.clone_from(new);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::own;
    use crate::pictures::Pictures;
    use usrdeck_core::soundboard::{Made, Placed, Sound};
    use usrdeck_pictures::Store;

    /// A WAV file with a few samples.
    fn wave() -> Vec<u8> {
        let mut bytes = b"RIFF".to_vec();
        bytes.extend(836u32.to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend([16, 0, 0, 0, 1, 0, 1, 0]);
        bytes.extend(8000u32.to_le_bytes());
        bytes.extend(16_000u32.to_le_bytes());
        bytes.extend([2, 0, 16, 0]);
        bytes.extend(b"data");
        bytes.extend(800u32.to_le_bytes());
        bytes.resize(844, 0);
        bytes
    }

    fn profile(path: &Path) -> Profile {
        let item = json!({"id": "a", "action": "soundboard/play", "settings": {"file": path}});
        let profile = json!({"format": 1, "id": "p", "name": "P", "pages": [
            {"id": "1", "name": "", "keys": {"0": item}}]});
        let mut profile: Profile = serde_json::from_value(profile).unwrap();
        profile.soundboards.push(Made {
            sounds: vec![Placed {
                item: "a".into(),
                sound: Sound {
                    source: path.to_string_lossy().into(),
                    ..Sound::default()
                },
            }],
            ..Made::default()
        });
        profile
    }

    #[test]
    fn sounds_travel_only_when_somebody_wants_that() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        std::fs::write(at("horn.wav"), wave()).unwrap();
        let profile = profile(&at("horn.wav"));
        assert_eq!(used(&profile).size(), 844);
        let store = Store::at(at("pictures"), at("config"));
        own::write(&profile, &at("plain"), &store, false).unwrap();
        assert!(
            !std::fs::read_to_string(at("plain"))
                .unwrap()
                .contains("UklGR")
        );

        own::write(&profile, &at("whole"), &store, true).unwrap();
        let text = std::fs::read(at("whole")).unwrap();
        let mut pictures = Pictures::new(&store);
        pictures.sounds = at("sounds");
        let value = serde_json::from_slice(&text).unwrap();
        let read = own::read(value, &mut pictures).unwrap().profiles.remove(0);
        let kept = at("sounds").join("horn.wav");
        assert_eq!(std::fs::read(&kept).unwrap(), wave());
        let key = &read.pages[0].keys[&0];
        assert_eq!(path_of(key), kept.to_str());
        let placed = &read.soundboards[0].sounds[0];
        assert_eq!(
            (&placed.item, placed.sound.source.as_str()),
            (&key.id, kept.to_str().unwrap())
        );
    }

    #[test]
    fn files_of_others_stay_in_the_folder() {
        let folder = tempfile::tempdir().unwrap();
        let sounds = folder.path().join("sounds");
        let file = |name: &str, bytes: &[u8]| File {
            name: name.into(),
            data: STANDARD.encode(bytes),
        };
        let files = Files::from([
            ("0".into(), file("../../out.wav", &wave())),
            ("1".into(), file("run.sh", &wave())),
            ("2".into(), file("fake.mp3", b"#!/bin/sh")),
        ]);
        let mut notes = Vec::new();
        unpack(
            &mut profile(Path::new("sound:0")),
            files,
            &sounds,
            &mut notes,
        );
        let there = std::fs::read_dir(&sounds).unwrap().flatten();
        let there: Vec<_> = there.map(|entry| entry.file_name()).collect();
        assert_eq!((there, notes.len()), (vec!["out.wav".into()], 2));
        assert!(!folder.path().join("out.wav").exists());
    }
}
