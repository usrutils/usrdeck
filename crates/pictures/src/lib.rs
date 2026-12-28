// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What the user brings along: single pictures for keys and slides, and icon packs.
//!
//! A picture is copied into the data folder in the size that decks need and gets a name such as
//! `image:0123456789abcdef0123456789abcdef`, which is made from its pixels. So it does not matter
//! what happens to the original, and the same picture is there only once.

mod index;
pub mod packs;
mod prepare;
mod store;

use std::collections::BTreeSet;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use usrdeck_core::model::Profile;

pub use prepare::{shrink, small, to_png};
pub use store::{Picture, Removed, Store};

/// The endings of files that `Store::add_file` understands.
pub const ENDINGS: [&str; 7] = ["png", "jpg", "jpeg", "webp", "gif", "bmp", "svg"];

const PREFIX: &[u8] = b"image:";
const HASH: usize = 32;

/// A picture of somebody else as PNG, with the same limits as one that the user adds. It is not kept.
/// An SVG cannot load anything.
pub fn preview(bytes: &[u8]) -> Result<Vec<u8>, String> {
    to_png(&prepare::prepare(bytes)?.bytes)
}

/// The names of all pictures in a profile, wherever they are.
pub fn names_in(profile: &Profile) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    if let Ok(text) = serde_json::to_vec(profile) {
        find_names(&text, &mut names);
    }
    names
}

/// Looks at the plain text, so it also finds names in the settings of plugins and in files that
/// are damaged.
fn find_names(text: &[u8], names: &mut BTreeSet<String>) {
    for (at, _) in text
        .windows(PREFIX.len())
        .enumerate()
        .filter(|(_, part)| *part == PREFIX)
    {
        let end = at + PREFIX.len() + HASH;
        let name = text
            .get(at..end)
            .and_then(|it| std::str::from_utf8(it).ok());
        if let Some(name) = name.filter(|name| usrdeck_core::paths::picture(name).is_some()) {
            names.insert(name.into());
        }
    }
}

/// Reads a plain file. The error is for people, without the path.
pub fn read_file(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    // Opening a pipe could wait forever.
    let info = std::fs::metadata(path).map_err(|error| error.to_string())?;
    if !info.is_file() {
        return Err("it is not a file".into());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(limit + 1).read_to_end(&mut bytes))
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > limit {
        return Err(format!("it is larger than {} MB", limit / 1024 / 1024));
    }
    Ok(bytes)
}
