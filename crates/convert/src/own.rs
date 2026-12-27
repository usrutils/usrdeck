// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! usrdeck's own file: the profile as it is saved, with its pictures as `data:` addresses.

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use usrdeck_core::model::{FORMAT, Item, Profile};

use crate::pictures::{self, Pictures};
use crate::{Imported, Report, new_id, write_file};

const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct File {
    /// Goes up when old files need a conversion.
    usrdeck: u32,
    profile: Profile,
}

fn items(profile: &mut Profile) -> impl Iterator<Item = &mut Item> {
    profile.pages.iter_mut().flat_map(|page| {
        let widgets = page.strip.iter_mut().map(|widget| &mut widget.item);
        page.keys
            .values_mut()
            .chain(page.dials.values_mut())
            .chain(widgets)
    })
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
    for page in &mut profile.pages {
        let mut end = 0;
        page.strip.sort_by_key(|widget| widget.x);
        page.strip.retain(|widget| {
            let fits = widget.width > 0 && widget.x >= end;
            if fits {
                end = widget.x.saturating_add(widget.width);
            } else {
                pictures.note("Left out a widget that lies on top of another one.");
            }
            fits
        });
    }
    profile.id = new_id();
    for item in items(&mut profile) {
        item.id = new_id();
        let Some(icon) = item.look.icon.take() else {
            continue;
        };
        item.look.icon = if icon.starts_with("data:") {
            pictures.add_address(&icon)
        } else if Path::new(&icon).is_absolute() {
            // It was missing during the export, and must not show another file here.
            pictures.note("Left out a picture that is not in the file.");
            None
        } else {
            Some(icon)
        };
    }
    Ok(Imported {
        profiles: vec![profile],
        notes: Vec::new(),
    })
}

pub fn write(profile: &Profile, path: &Path) -> Result<Report, String> {
    let mut profile = profile.clone();
    let mut notes = Vec::new();
    for item in items(&mut profile) {
        let picture = item.look.icon.as_deref().and_then(pictures::load);
        match picture {
            None => {}
            Some(Ok(bytes)) => item.look.icon = pictures::to_address(&bytes),
            Some(Err(error)) => {
                notes.push(format!("Left out a picture: {error}"));
                item.look.icon = None;
            }
        }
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
