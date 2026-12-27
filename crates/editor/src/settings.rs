// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Settings of the editor. The daemon keeps its own, so both never write the same file.

use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::{Deserialize, Serialize};
use usrdeck_core::file::kinds::EDITOR;
use usrdeck_core::file::{Problem, write};

use crate::keymap::Keymap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

/// What stands at the top left of the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Logo {
    #[default]
    Full,
    Short,
    None,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Settings {
    pub theme: ThemeChoice,
    /// `#rrggbb`. Without it the green of usrdeck.
    pub accent: Option<String>,
    /// The daemon knows the accent color. It has the last word from then on.
    pub accent_shared: bool,
    pub logo: Logo,
    /// A press on the real deck selects what was pressed.
    pub select_on_press: bool,
    /// Changed shortcuts.
    #[serde(skip_serializing_if = "Keymap::is_empty")]
    pub keys: Keymap,
}

pub fn file() -> PathBuf {
    usrdeck_core::paths::config().join("editor.toml")
}

/// A missing file is the same as an empty one.
pub fn load(file: &Path) -> Result<Settings, String> {
    match fs::read_to_string(file) {
        Ok(text) => open(&text).map_err(|problem| problem.to_string()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(error) => Err(error.to_string()),
    }
}

fn open(text: &str) -> Result<Settings, Problem> {
    let value = toml_edit::de::from_str(text);
    EDITOR.open(value.map_err(|error| Problem::Broken(error.to_string()))?)
}

/// Replaces a broken file, but not one from a newer usrdeck.
pub fn save(file: &Path, settings: &Settings) -> io::Result<()> {
    match fs::read(file) {
        Ok(bytes) => {
            if let Err(problem @ Problem::Newer(_)) = open(&String::from_utf8_lossy(&bytes)) {
                return Err(io::Error::other(problem));
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let text = toml_edit::ser::to_string(&EDITOR.stamp(settings)).map_err(io::Error::other)?;
    write(file, text.as_bytes(), false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_without_a_format() {
        let old = include_str!("../../core/tests/files/editor-0.toml");
        let settings = open(old).unwrap();
        assert_eq!(settings.theme, ThemeChoice::Dark);
        assert_eq!(settings.accent.as_deref(), Some("#8b61e3"));
        assert!(settings.select_on_press);
    }

    #[test]
    fn settings_survive_saving() {
        let dir = std::env::temp_dir().join(format!("usrdeck-settings-{}", std::process::id()));
        let file = dir.join("editor.toml");
        assert_eq!(load(&file).unwrap(), Settings::default());
        let settings = Settings {
            theme: ThemeChoice::Dark,
            accent: Some("#8b61e3".into()),
            logo: Logo::Short,
            accent_shared: true,
            select_on_press: true,
            keys: toml_edit::de::from_str("undo = [\"ctrl-u\", \"g u\"]\ncopy = []\nnew = 3")
                .unwrap(),
        };
        save(&file, &settings).unwrap();
        assert_eq!(load(&file).unwrap(), settings);
        fs::write(&file, "theme = 3").unwrap();
        assert!(load(&file).is_err());
        save(&file, &settings).unwrap();

        let newer = "format = 99\napp = \"99-rwx\"\ntheme = [\"dark\"]\n";
        fs::write(&file, newer).unwrap();
        assert!(load(&file).unwrap_err().contains("99-rwx"));
        assert!(save(&file, &settings).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), newer);
        fs::remove_dir_all(dir).unwrap();
    }
}
