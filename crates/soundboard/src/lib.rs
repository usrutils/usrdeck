// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Soundboards: reads sound files, and makes pages of keys that play them.

mod collect;
mod plan;
pub mod stream;

pub use collect::{Collected, boost, collect, copy, keep};
pub use plan::{Place, Report, add, change, create, new_profile, title, usual_paging};

use std::path::Path;

/// Of the files that can be on a soundboard.
pub const ENDINGS: [&str; 5] = ["ogg", "oga", "mp3", "flac", "wav"];

/// Whether the name is one of a sound file. It does not look at the disk.
pub fn is_sound(path: &Path) -> bool {
    let ending = path.extension().and_then(|ending| ending.to_str());
    ending.is_some_and(|ending| ENDINGS.iter().any(|one| ending.eq_ignore_ascii_case(one)))
}

/// A name for people, from the one of the file: `03 - air_horn (final).mp3` is `air horn (final)`.
pub fn name_of(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    clean(&stem)
}

/// Without numbers in front that are only there for the order, and with spaces between the words.
pub fn clean(name: &str) -> String {
    let mut name = name.replace('_', " ");
    if !name.contains(' ') {
        name = name.replace('-', " ");
    }
    let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let whole = words(&name);
    let digits = whole.chars().take_while(char::is_ascii_digit).count();
    let rest = &whole[digits..];
    // `3 Musketeers` and `808 bass` keep their number.
    let is_order = digits > 0
        && (rest.starts_with([')', '.', ']']) || rest.starts_with(" - ") || whole.starts_with('0'));
    let cleaned = rest.trim_start_matches([' ', '-', '.', ')', ']']);
    match is_order && !cleaned.is_empty() {
        true => cleaned.into(),
        false => whole,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_for_people() {
        for (file, name) in [
            ("03 - air_horn (final).mp3", "air horn (final)"),
            ("sad-trombone.wav", "sad trombone"),
            ("01.intro.ogg", "intro"),
            ("808 bass.wav", "808 bass"),
            ("42.mp3", "42"),
            ("007.mp3", "007"),
            ("Mc-Test one.mp3", "Mc-Test one"),
        ] {
            assert_eq!(name_of(Path::new(file)), name);
        }
        assert!(is_sound(Path::new("a/B.MP3")) && !is_sound(Path::new("mp3")));
    }
}
