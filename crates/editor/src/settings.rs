// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Settings of the editor. The daemon keeps its own, so both never write the same file.

use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::{Deserialize, Serialize};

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
}

pub fn file() -> PathBuf {
    usrdeck_core::paths::config().join("editor.toml")
}

/// A missing file is the same as an empty one.
pub fn load(file: &Path) -> Result<Settings, String> {
    match fs::read_to_string(file) {
        Ok(text) => toml_edit::de::from_str(&text).map_err(|error| error.to_string()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(error) => Err(error.to_string()),
    }
}

pub fn save(file: &Path, settings: &Settings) -> io::Result<()> {
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    let text = toml_edit::ser::to_string(settings).map_err(io::Error::other)?;
    // In one step, so a crash never leaves half a file.
    let new = file.with_extension("toml.new");
    fs::write(&new, text)?;
    fs::rename(new, file)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        };
        save(&file, &settings).unwrap();
        assert_eq!(load(&file).unwrap(), settings);
        fs::write(&file, "theme = 3").unwrap();
        assert!(load(&file).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
