// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Finds the plugins in the plugin folder.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use usrdeck_core::ipc::PluginKind;

use crate::own::Own;

const MAX_ID: usize = 100;
/// Names of the providers that belong to usrdeck, besides the plugins that come with it.
pub const TAKEN: [&str; 4] = ["builtin", "soundboard", "usrdeck", "web"];

pub struct Found {
    pub id: String,
    pub folder: PathBuf,
    pub kind: PluginKind,
    /// Why it cannot be used, whatever is in it.
    pub problem: Option<String>,
}

pub fn check_id(id: &str) -> Result<(), String> {
    let is_good = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    if id.is_empty() || id.len() > MAX_ID || !id.chars().all(is_good) || id.starts_with('.') {
        return Err(format!(
            "{id:?} is not a good id. Use letters, digits, -, _ and ."
        ));
    }
    Ok(())
}

/// All endings, with what they mean.
pub const KINDS: [(&str, PluginKind); 3] = [
    (".usrdeckweb", PluginKind::Web),
    (".usrdeck", PluginKind::Native),
    (".sdPlugin", PluginKind::Elgato),
];

pub fn kind_of(name: &str) -> Option<(&str, PluginKind)> {
    KINDS
        .into_iter()
        .find_map(|(ending, kind)| Some((name.strip_suffix(ending)?, kind)))
}

/// All plugins by name. A missing folder has none. The folders of `own` are left out, and nobody
/// else can have their names.
pub fn find(folder: &Path, own: &[Own]) -> Vec<Found> {
    let Ok(items) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found: Vec<Found> = items
        .flatten()
        .filter(|item| item.path().is_dir())
        .filter_map(|item| {
            let name = item.file_name();
            let name = name.to_string_lossy();
            let (id, kind) = kind_of(&name)?;
            if own.iter().any(|own| own.folder_name() == name) {
                return None;
            }
            Some(Found {
                id: id.into(),
                folder: item.path(),
                kind,
                problem: None,
            })
        })
        .collect();
    found.sort_by(|a, b| a.folder.cmp(&b.folder));
    let mut seen = HashSet::new();
    for plugin in &mut found {
        plugin.problem = check_id(&plugin.id).err().or_else(|| {
            let is_taken = |id: &str| TAKEN.contains(&id) || own.iter().any(|own| own.id == id);
            let is_free = !is_taken(&plugin.id) && seen.insert(plugin.id.clone());
            (!is_free).then(|| format!("The name {} is taken", plugin.id))
        });
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_simple() {
        assert!(check_id("com.example.a-b_c").is_ok());
        for bad in ["", "a/b", "../a", ".a", "a b", "ä"] {
            assert!(check_id(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn folders_tell_the_kind() {
        assert_eq!(kind_of("a.usrdeck"), Some(("a", PluginKind::Native)));
        assert_eq!(kind_of("a.usrdeckweb"), Some(("a", PluginKind::Web)));
        assert_eq!(kind_of("a.b.sdPlugin"), Some(("a.b", PluginKind::Elgato)));
        assert_eq!(kind_of("a"), None);
    }
}
