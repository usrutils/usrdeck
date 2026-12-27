// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The file with the settings of the daemon.

use std::fs;
use std::io;
use std::path::Path;

use usrdeck_core::ipc::Settings;

use crate::store::{keep_aside, write};

pub fn load(path: &Path) -> Settings {
    let text = match fs::read(path) {
        Ok(text) => text,
        Err(error) => {
            if error.kind() != io::ErrorKind::NotFound {
                eprintln!("usrdeckd: cannot read {}: {error}", path.display());
            }
            return Settings::default();
        }
    };
    match serde_json::from_slice::<Settings>(&text) {
        Ok(mut settings) => {
            if let Err(problem) = check(&settings) {
                eprintln!("usrdeckd: {}: {problem}", path.display());
                settings.accent = None;
            }
            settings
        }
        Err(error) => {
            eprintln!("usrdeckd: {} is broken: {error}", path.display());
            keep_aside(path);
            Settings::default()
        }
    }
}

pub fn save(path: &Path, settings: &Settings) -> Result<(), String> {
    let mut text = serde_json::to_vec_pretty(settings).map_err(|error| error.to_string())?;
    text.push(b'\n');
    path.parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| write(path, &text))
        .map_err(|error| format!("cannot save {}: {error}", path.display()))
}

pub fn check(settings: &Settings) -> Result<(), String> {
    match &settings.accent {
        Some(color) if !is_color(color) => Err(format!(
            "{color} is not a color such as #4a9c6d for the accent"
        )),
        _ => Ok(()),
    }
}

fn is_color(text: &str) -> bool {
    text.strip_prefix('#').is_some_and(|digits| {
        digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    #[test]
    fn a_broken_file_is_kept_aside() {
        let folder = Folder::new();
        let path = folder.0.join("daemon.json");
        assert_eq!(load(&path), Settings::default());
        let settings = Settings {
            accent: Some("#Ff8800".into()),
            tray: false,
            ..Settings::default()
        };
        save(&path, &settings).unwrap();
        assert_eq!(load(&path), settings);

        fs::write(&path, "nothing").unwrap();
        assert_eq!(load(&path), Settings::default());
        assert!(!path.exists());
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
    }

    #[test]
    fn an_accent_is_a_color() {
        for (text, is_good) in [
            ("#4a9c6d", true),
            ("red", false),
            ("#fff", false),
            ("", false),
        ] {
            let settings = Settings {
                accent: Some(text.into()),
                ..Settings::default()
            };
            assert_eq!(check(&settings).is_ok(), is_good, "{text}");
        }
    }
}
