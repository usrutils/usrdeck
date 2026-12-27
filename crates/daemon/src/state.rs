// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What was open last on each deck, for the next start.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::store::write;

/// What is open on one deck.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Open {
    pub profile: String,
    /// The open page of each profile.
    pub pages: BTreeMap<String, String>,
    pub brightness: u8,
}

impl Default for Open {
    fn default() -> Self {
        Self {
            profile: String::new(),
            pages: BTreeMap::new(),
            brightness: 70,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// The deck that was used last, by its serial number.
    pub last: String,
    pub decks: BTreeMap<String, Open>,
}

impl State {
    /// Losing this file costs nothing, so a broken one is simply replaced.
    pub fn load(path: &Path) -> Self {
        let text = fs::read(path).unwrap_or_default();
        let value: Value = serde_json::from_slice(&text).unwrap_or_default();
        let mut state = if value.get("profile").is_some() {
            // From before there could be several. The first deck gets it, see `take`.
            let open = serde_json::from_value(value).unwrap_or_default();
            Self {
                last: String::new(),
                decks: [(String::new(), open)].into(),
            }
        } else {
            serde_json::from_value(value).unwrap_or_default()
        };
        for open in state.decks.values_mut() {
            open.brightness = open.brightness.min(100);
        }
        state
    }

    /// What was open on a deck. A new one starts with the profile of the last one.
    pub fn take(&mut self, deck: &str) -> Open {
        if let Some(open) = self.decks.get(deck) {
            return open.clone();
        }
        if let Some(open) = self.decks.remove("") {
            return open;
        }
        let last = self.decks.get(&self.last);
        Open {
            profile: last.map(|open| open.profile.clone()).unwrap_or_default(),
            ..Open::default()
        }
    }

    pub fn save(&self, path: &Path) {
        let result = path
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| write(path, &serde_json::to_vec_pretty(self)?));
        if let Err(error) = result {
            eprintln!("usrdeckd: cannot save {}: {error}", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    #[test]
    fn the_first_deck_gets_the_old_file() {
        let folder = Folder::new();
        let path = folder.0.join("daemon.json");
        let old = r#"{"profile":"games","pages":{"games":"two"},"brightness":140}"#;
        fs::write(&path, old).unwrap();
        let mut state = State::load(&path);
        let first = state.take("A1");
        assert_eq!((first.profile.as_str(), first.brightness), ("games", 100));
        assert_eq!(first.pages["games"], "two");
        state.decks.insert("A1".into(), first.clone());
        state.last = "A1".into();

        // Another one opens the same profile, but nothing else is taken over.
        let second = state.take("B2");
        assert_eq!((second.profile.as_str(), second.brightness), ("games", 70));
        assert!(second.pages.is_empty());

        state.save(&path);
        let mut again = State::load(&path);
        assert_eq!(again, state);
        assert_eq!(again.take("A1"), first);
        fs::write(&path, "nothing").unwrap();
        assert_eq!(State::load(&path), State::default());
    }
}
