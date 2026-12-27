// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Names for the choices in the settings, such as apps that played sound before. They are kept
//! in a file, so the editor can offer them while nothing is connected.

use std::path::PathBuf;

use serde_json::Value;
use usrdeck_core::paths;

const MOST: usize = 100;

#[derive(Default)]
pub struct Known {
    /// None in tests.
    file: Option<PathBuf>,
    /// Values and labels.
    pub list: Vec<(String, String)>,
}

impl Known {
    pub fn load(name: &str) -> Self {
        let file = paths::state().join(format!("{name}.json"));
        let read = std::fs::read(&file).unwrap_or_default();
        let list: Vec<(String, String)> = serde_json::from_slice(&read).unwrap_or_default();
        Self {
            file: Some(file),
            list,
        }
    }

    /// True when it is new.
    pub fn add(&mut self, value: &str, label: &str) -> bool {
        let new = (value.to_string(), label.to_string());
        if value.is_empty() || self.list.contains(&new) {
            return false;
        }
        self.list.retain(|(known, _)| known != value);
        self.list.push(new);
        self.list.sort_by_key(|(_, label)| label.to_lowercase());
        self.list.truncate(MOST);
        self.save();
        true
    }

    /// For lists that are always complete. True when something changed.
    pub fn replace(&mut self, list: Vec<(String, String)>) -> bool {
        if list == self.list {
            return false;
        }
        self.list = list;
        self.save();
        true
    }

    fn save(&self) {
        let Some(file) = &self.file else {
            return;
        };
        let list: Value = self
            .list
            .iter()
            .map(|(a, b)| vec![a.clone(), b.clone()])
            .collect();
        if let Some(folder) = file.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        // Without the file the choices are only shorter the next time.
        let _ = std::fs::write(file, list.to_string());
    }

    /// With something in front, such as "the app that plays".
    pub fn options(&self, first: &[(&str, &str)]) -> Vec<(String, String)> {
        let first = first.iter().map(|(a, b)| (a.to_string(), b.to_string()));
        first.chain(self.list.iter().cloned()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_new_once() {
        let mut known = Known::default();
        assert!(known.add("b", "Beta"));
        assert!(known.add("a", "alpha"));
        assert!(!known.add("b", "Beta"));
        assert!(!known.add("", ""));
        assert!(known.add("b", "Better"));
        let labels: Vec<&str> = known.list.iter().map(|(_, label)| label.as_str()).collect();
        assert_eq!(labels, ["alpha", "Better"]);
    }
}
