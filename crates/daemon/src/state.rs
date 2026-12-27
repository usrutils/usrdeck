// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What was open last, for the next start.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::store::write;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub profile: String,
    /// The open page of each profile.
    pub pages: BTreeMap<String, String>,
    pub brightness: u8,
}

impl Default for State {
    fn default() -> Self {
        Self {
            profile: String::new(),
            pages: BTreeMap::new(),
            brightness: 70,
        }
    }
}

impl State {
    /// Losing this file costs nothing, so a broken one is simply replaced.
    pub fn load(path: &Path) -> Self {
        let text = fs::read(path).unwrap_or_default();
        let mut state: Self = serde_json::from_slice(&text).unwrap_or_default();
        state.brightness = state.brightness.min(100);
        state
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
