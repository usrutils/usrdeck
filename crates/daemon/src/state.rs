// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What was open last on each deck, for the next start.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use usrdeck_core::file::Problem;
use usrdeck_core::file::kinds::STATE;
use usrdeck_core::model::DeckInfo;

/// What is open on one deck.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Open {
    pub profile: String,
    /// The open page of each profile.
    pub pages: BTreeMap<String, String>,
    pub brightness: u8,
    /// Of slideshows that change only by hand, where it is not the first slide.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub slides: BTreeMap<String, usize>,
}

impl Default for Open {
    fn default() -> Self {
        Self {
            profile: String::new(),
            pages: BTreeMap::new(),
            brightness: 70,
            slides: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// The deck that was used last, by its serial number.
    pub last: String,
    /// The same deck, for the editor while no deck is there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout: Option<DeckInfo>,
    pub decks: BTreeMap<String, Open>,
}

impl State {
    /// Losing this file costs little, so a broken one is simply replaced.
    pub fn load(path: &Path) -> Self {
        let mut state: Self = STATE.load(path).unwrap_or_else(|problem| {
            if problem != Problem::Missing {
                eprintln!("usrdeckd: {}: {problem}", path.display());
            }
            Self::default()
        });
        for open in state.decks.values_mut() {
            open.brightness = open.brightness.min(100);
        }
        state.layout.take_if(|deck| !is_possible(deck));
        state
    }

    /// What was open on a deck. The first one gets what is from before there could be several,
    /// which has no name. A new one starts with the profile of the last one.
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
        if let Err(error) = STATE.save(path, self) {
            eprintln!("usrdeckd: cannot save {}: {error}", path.display());
        }
    }
}

/// Somebody can have changed the file, and pictures get these sizes.
fn is_possible(deck: &DeckInfo) -> bool {
    let is_strip_fine =
        |(width, height)| (1..=4000).contains(&width) && (1..=1000).contains(&height);
    (1..=16).contains(&deck.columns)
        && (1..=12).contains(&deck.rows)
        && (16..=512).contains(&deck.key_size)
        && deck.dials <= 16
        && deck.touch_keys <= 16
        && deck.strip.is_none_or(is_strip_fine)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;
    use std::fs;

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

        let newer = r#"{"format":99,"decks":[]}"#;
        fs::write(&path, newer).unwrap();
        assert_eq!(State::load(&path), State::default());
        state.save(&path);
        assert_eq!(fs::read_to_string(&path).unwrap(), newer);
    }
}
