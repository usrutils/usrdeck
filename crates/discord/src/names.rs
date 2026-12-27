// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The names of the channels and people that the user chose for an item, so the item still has a
//! name when Discord is closed. The profile has only their ids. No other names are saved.

use std::path::PathBuf;

use usrdeck_core::file::kinds::{List, PRIVATE_NAMES};

use crate::actions::Choices;

const MOST: usize = 100;

pub struct Names {
    file: PathBuf,
    /// The newest last.
    list: Choices,
}

impl Names {
    pub fn load(file: PathBuf) -> Self {
        let read: List = PRIVATE_NAMES.load(&file).unwrap_or_default();
        Self {
            file,
            list: read.list,
        }
    }

    pub fn keep(&mut self, id: &str, name: &str) {
        let new = (id.to_string(), name.to_string());
        if self.list.contains(&new) {
            return;
        }
        self.list.retain(|(known, _)| known != id);
        self.list.push(new);
        let old = self.list.len().saturating_sub(MOST);
        self.list.drain(..old);
        // Without the file only the names are missing the next time.
        let list = List {
            list: self.list.clone(),
        };
        let _ = PRIVATE_NAMES.save(&self.file, &list);
    }

    pub fn clear(&mut self) {
        self.list.clear();
        let _ = PRIVATE_NAMES.remove(&self.file);
    }

    /// Those that Discord has now, and the saved one for `chosen` if it is not among them.
    pub fn with(&self, now: &Choices, chosen: &[String]) -> Choices {
        let is_new = |id: &String| chosen.contains(id) && !now.iter().any(|(known, _)| known == id);
        let saved = self.list.iter().filter(|(id, _)| is_new(id));
        let mut all: Choices = now.iter().chain(saved).cloned().collect();
        all.sort_by_key(|(_, name)| name.to_lowercase());
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_chosen_names_are_offered_again() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("names.json");
        let mut names = Names::load(file.clone());
        names.keep("2", "Mia");
        names.keep("3", "Ben");
        names.keep("2", "Mia B");
        let names = Names::load(file.clone());
        let now = vec![("1".to_string(), "Zoe".to_string())];
        let labels = |chosen: &[String]| -> Vec<String> {
            let all = names.with(&now, chosen);
            all.into_iter().map(|(_, name)| name).collect()
        };
        assert_eq!(labels(&["2".into()]), ["Mia B", "Zoe"]);
        assert_eq!(labels(&["1".into()]), ["Zoe"]);
        let mut names = names;
        names.clear();
        assert!(!file.exists());
    }
}
