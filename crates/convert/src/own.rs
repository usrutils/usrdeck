// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! usrdeck's own file: the profile as it is saved, with its pictures as `data:` addresses.

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use usrdeck_core::model::{FORMAT, Profile, Widget};
use usrdeck_pictures::Store;

use crate::pictures::{self, Pictures};
use crate::{Imported, Report, each_item, new_id, write_file};

const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct File {
    /// Goes up when old files need a conversion.
    usrdeck: u32,
    profile: Profile,
}

pub fn read(value: Value, pictures: &mut Pictures) -> Result<Imported, String> {
    let newer = |key: &Value, known: u32| key.as_u64().is_some_and(|it| it > known.into());
    if newer(&value["usrdeck"], VERSION) || newer(&value["profile"]["format"], FORMAT) {
        return Err("this profile was made with a newer usrdeck".into());
    }
    let File { mut profile, .. } = serde_json::from_value(value)
        .map_err(|error| format!("this profile is damaged: {error}"))?;
    if profile.pages.is_empty() {
        return Err("this profile has no pages".into());
    }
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
    check_folders(&mut profile, pictures);
    profile.id = new_id();
    each_item(&mut profile, |item| {
        item.id = new_id();
        item.look.icon = item.look.icon.take().and_then(|it| picture(it, pictures));
        // Only one level of these is ever used.
        for part in item.parts_mut() {
            part.extras.clear();
            part.menu = None;
        }
    });
    Ok(Imported {
        profiles: vec![profile],
        notes: Vec::new(),
    })
}

/// The picture in the file, or the name of an icon.
fn picture(icon: String, pictures: &mut Pictures) -> Option<String> {
    if icon.starts_with("data:") {
        pictures.add_address(&icon)
    } else if pictures.store.path(&icon).is_some() {
        // The same picture is here already.
        Some(icon)
    } else if Path::new(&icon).is_absolute() || usrdeck_core::paths::picture(&icon).is_some() {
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

pub fn write(profile: &Profile, path: &Path, store: &Store) -> Result<Report, String> {
    let mut profile = profile.clone();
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
    each_item(&mut profile, |item| embed(&mut item.look.icon));
    let shows = profile.all_pages_mut().flat_map(|page| &mut page.shows);
    for slide in shows.flat_map(|show| &mut show.slides) {
        embed(&mut slide.picture);
    }
    let file = File {
        usrdeck: VERSION,
        profile,
    };
    let mut text = serde_json::to_string_pretty(&file).map_err(|error| error.to_string())?;
    text.push('\n');
    write_file(path, text.as_bytes())?;
    Ok(Report {
        files: vec![path.to_path_buf()],
        notes,
    })
}
