// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! usrdeck's own file: the profile as it is saved, with its pictures as `data:` addresses.

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use usrdeck_core::file::Problem;
use usrdeck_core::file::kinds::{EXPORT, PROFILE};
use usrdeck_core::model::{Profile, Widget};
use usrdeck_pictures::Store;

use crate::pictures::{self, Pictures};
use crate::sounds::{self, Files};
use crate::{Imported, Report, each_item, new_id, write_file};

const NEWER: &str = "this profile was made with a newer usrdeck";

#[derive(Serialize)]
struct File {
    /// Says what this is. The same as `format`, for versions that do not know that yet.
    usrdeck: u32,
    profile: Profile,
    #[serde(skip_serializing_if = "Files::is_empty")]
    sounds: Files,
}

pub fn read(value: Value, pictures: &mut Pictures) -> Result<Imported, String> {
    // It has had both numbers since before there was `format`.
    let is_newer = value["usrdeck"].as_u64() > Some(EXPORT.format.into());
    let words = |problem| match problem {
        Problem::Newer(_) => NEWER.into(),
        problem => format!("this profile is damaged: {problem}"),
    };
    if is_newer {
        return Err(NEWER.into());
    }
    let file: Value = EXPORT.open(value).map_err(words)?;
    let content = file.get("profile").cloned().unwrap_or_default();
    let mut profile: Profile = PROFILE.open(content).map_err(words)?;
    if profile.pages.is_empty() {
        return Err("this profile has no pages".into());
    }
    check(&mut profile, pictures);
    if let Some(sounds) = file.get("sounds") {
        let words = |error| format!("this profile is damaged: {error}");
        let sounds = Files::deserialize(sounds).map_err(words)?;
        let folder = pictures.sounds.clone();
        sounds::unpack(&mut profile, sounds, &folder, &mut pictures.notes);
    }
    Ok(Imported {
        profiles: vec![profile],
        notes: Vec::new(),
    })
}

/// Takes away what would lie on top of something else, keeps the pictures, and gives new ids to
/// what the user allows code by.
pub fn check(profile: &mut Profile, pictures: &mut Pictures) {
    for page in profile.all_pages_mut() {
        page.strip = without_overlaps(std::mem::take(&mut page.strip), pictures);
        for show in &mut page.shows {
            for slide in &mut show.slides {
                slide.strip = without_overlaps(std::mem::take(&mut slide.strip), pictures);
                slide.picture = slide.picture.take().and_then(|it| picture(it, pictures));
            }
        }
        // The spaces of a slideshow belong only to it.
        for show in std::mem::take(&mut page.shows) {
            let is_free = show.keys.iter().all(|key| page.show_on_key(*key).is_none())
                && show
                    .strip
                    .is_none_or(|it| page.is_free(it.x, it.width, None));
            if is_free {
                page.keys.retain(|key, _| !show.keys.contains(key));
                page.shows.push(show);
            } else {
                pictures.note("Left out a slideshow that lies on top of something else.");
            }
        }
    }
    for page in profile.all_pages_mut() {
        for mut block in std::mem::take(&mut page.blocks) {
            for branch in &mut block.branches {
                branch.strip = without_overlaps(std::mem::take(&mut branch.strip), pictures);
            }
            // The user allows code by this id.
            block.tests_mut().for_each(|test| test.id = new_id());
            let is_free =
                block.keys.iter().all(|key| {
                    page.show_on_key(*key).is_none() && page.block_on_key(*key).is_none()
                }) && block
                    .strip
                    .is_none_or(|it| page.is_free(it.x, it.width, None))
                    && block
                        .dial
                        .is_none_or(|dial| page.block_on_dial(dial).is_none())
                    && !(block.background && page.block_behind().is_some());
            if !is_free {
                pictures.note("Left out an if block that lies on top of something else.");
                continue;
            }
            page.keys.retain(|key, _| !block.keys.contains(key));
            page.dials.retain(|dial, _| block.dial != Some(*dial));
            if block.background {
                page.strip_background = None;
            }
            page.blocks.push(block);
        }
    }
    check_folders(profile, pictures);
    profile.id = new_id();
    let before = profile.ids();
    each_item(profile, |item| {
        item.id = new_id();
        item.look.icon = item.look.icon.take().and_then(|it| picture(it, pictures));
        // Only one level of these is ever used.
        for part in item.parts_mut() {
            part.extras.clear();
            part.menu = None;
        }
    });
    profile.follow_ids(&before);
}

/// The picture in the file, or the name of an icon.
fn picture(icon: String, pictures: &mut Pictures) -> Option<String> {
    if icon.starts_with("data:") {
        pictures.add_address(&icon)
    } else if pictures.store.path(&icon).is_some() {
        // The same picture is here already.
        Some(icon)
    } else if usrdeck_core::paths::is_path(&icon) || usrdeck_core::paths::picture(&icon).is_some() {
        // It was missing during the export, and must not show another file here.
        pictures.note("Left out a picture that is not in the file.");
        None
    } else {
        Some(icon)
    }
}

fn without_overlaps(mut strip: Vec<Widget>, pictures: &mut Pictures) -> Vec<Widget> {
    let mut end = 0;
    strip.sort_by_key(|widget| widget.x);
    strip.retain(|widget| {
        let fits = widget.width > 0 && widget.x >= end;
        if fits {
            end = widget.x.saturating_add(widget.width);
        } else {
            pictures.note("Left out a widget that lies on top of another one.");
        }
        fits
    });
    strip
}

/// Takes pages out of folders that do not exist or that are inside of themselves.
fn check_folders(profile: &mut Profile, pictures: &mut Pictures) {
    for at in 0..profile.pages.len() {
        let page = &profile.pages[at];
        let Some(parent) = &page.parent else {
            continue;
        };
        let outermost = profile.path(&page.id)[0];
        if profile.page(parent).is_none() || outermost.parent.is_some() {
            pictures.note("Took a page out of a folder that does not work.");
            profile.pages[at].parent = None;
        }
    }
}

pub fn write(
    profile: &Profile,
    path: &Path,
    store: &Store,
    with_sounds: bool,
) -> Result<Report, String> {
    let mut profile = profile.clone();
    let mut notes = embed(&mut profile, store);
    let sounds = match with_sounds {
        true => sounds::embed(&mut profile, &mut notes)?,
        false => Files::new(),
    };
    let file = File {
        usrdeck: EXPORT.format,
        profile,
        sounds,
    };
    let text = EXPORT.to_text(&file)?;
    write_file(path, text.as_bytes())?;
    Ok(Report {
        files: vec![path.to_path_buf()],
        notes,
    })
}

/// Puts the pictures themselves in place of their names. Says which ones are missing.
pub fn embed(profile: &mut Profile, store: &Store) -> Vec<String> {
    let mut notes = Vec::new();
    let mut embed = |icon: &mut Option<String>| match icon
        .as_deref()
        .and_then(|it| pictures::load(it, store))
    {
        None => {}
        Some(Ok(bytes)) => *icon = pictures::to_address(&bytes),
        Some(Err(error)) => {
            notes.push(format!("Left out a picture: {error}"));
            *icon = None;
        }
    };
    each_item(profile, |item| embed(&mut item.look.icon));
    let shows = profile.all_pages_mut().flat_map(|page| &mut page.shows);
    for slide in shows.flat_map(|show| &mut show.slides) {
        embed(&mut slide.picture);
    }
    notes
}
