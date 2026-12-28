// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Names for the choices in the settings, such as apps that played sound before. They are kept
//! in a file, so the editor can offer them while nothing is connected.

use std::path::PathBuf;

use usrdeck_core::file::kinds::{List, NAMES};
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
        Self {
            list: NAMES.load(&file).unwrap_or_else(|_| List::default()).list,
            file: Some(file),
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

    /// The label of a value.
    pub fn label(&self, value: &str) -> Option<&str> {
        let mut list = self.list.iter();
        let (_, label) = list.find(|(known, _)| known == value)?;
        Some(label)
    }

    /// For lists that are always complete, as OpenXLR has them. True when something changed.
    #[cfg(target_os = "linux")]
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
        let list = List {
            list: self.list.clone(),
        };
        // Without the file the choices are only shorter the next time.
        let _ = NAMES.save(file, &list);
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
        assert_eq!((known.label("b"), known.label("c")), (Some("Better"), None));
        let labels: Vec<&str> = known.list.iter().map(|(_, label)| label.as_str()).collect();
        assert_eq!(labels, ["alpha", "Better"]);
    }

    #[test]
    fn a_newer_list_is_left_alone() {
        let name = format!("usrdeck-known-{}.json", std::process::id());
        let file = std::env::temp_dir().join(name);
        let newer = r#"{"format":99,"list":{}}"#;
        std::fs::write(&file, newer).unwrap();
        let mut known = Known {
            file: Some(file.clone()),
            list: Vec::new(),
        };
        assert!(known.add("a", "Alpha"));
        let after = std::fs::read_to_string(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert_eq!(after, newer);
    }
}
