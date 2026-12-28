// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Remembers where plugins came from, and compares them with the list.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};
use usrdeck_core::catalog::{EntryKind, Reason, Update, is_newer};
use usrdeck_core::file::Problem;
use usrdeck_core::file::kinds::ORIGINS;

use crate::index::Index;

/// One in `plugin-origins.json`, by the id of the entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origin {
    pub kind: EntryKind,
    /// The id of the plugin or the family of the icon pack.
    pub local: String,
    pub name: String,
    pub version: String,
    pub author: String,
    #[serde(default)]
    pub license: Option<String>,
    /// The address of the list.
    pub source: String,
    pub commit: String,
    /// Of the files as the list had them.
    pub digest: String,
    pub permissions: Vec<String>,
    pub hosts: Vec<String>,
    /// Of the folder after the installation, see `grant::hash_files`. Empty for icon packs.
    #[serde(default)]
    pub hash: String,
}

/// What is installed now.
#[derive(Clone, Debug, Default)]
pub struct Here {
    pub plugins: BTreeSet<String>,
    /// The families of the icon packs.
    pub packs: BTreeSet<String>,
}

impl Here {
    pub fn has(&self, origin: &Origin) -> bool {
        match origin.kind {
            EntryKind::Icons => self.packs.contains(&origin.local),
            _ => self.plugins.contains(&origin.local),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Origins {
    origins: BTreeMap<String, Origin>,
}

impl Origins {
    pub(crate) fn load(path: &Path) -> Self {
        ORIGINS.load(path).unwrap_or_else(|problem| {
            if problem != Problem::Missing {
                eprintln!("usrdeckd: {}: {problem}", path.display());
            }
            Self::default()
        })
    }

    pub(crate) fn save(&self, path: &Path) -> Result<(), String> {
        ORIGINS
            .save(path, self)
            .map_err(|error| format!("cannot save {}: {error}", path.display()))
    }

    pub(crate) fn get(&self, id: &str) -> Option<&Origin> {
        self.origins.get(id)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&String, &Origin)> {
        self.origins.iter()
    }

    pub(crate) fn add(&mut self, id: &str, origin: Origin) {
        self.origins.insert(id.into(), origin);
    }

    pub(crate) fn remove(&mut self, id: &str) -> bool {
        self.origins.remove(id).is_some()
    }

    pub(crate) fn updates(&self, source: &str, index: &Index, here: &Here) -> Vec<Update> {
        let there = self.iter().filter(|(_, origin)| here.has(origin));
        there
            .map(|(id, origin)| update(id, origin, source, index))
            .collect()
    }
}

fn update(id: &str, origin: &Origin, source: &str, index: &Index) -> Update {
    let mut update = Update {
        id: id.into(),
        name: origin.name.clone(),
        kind: origin.kind,
        version: origin.version.clone(),
        source: origin.source.clone(),
        commit: origin.commit.clone(),
        is_from_elsewhere: origin.source != source,
        newer: None,
        new_permissions: Vec::new(),
        new_hosts: Vec::new(),
        new_author: None,
        problem: None,
        is_gone: false,
        removed: None,
    };
    if update.is_from_elsewhere {
        return update;
    }
    let mut entries = index.entries.iter();
    let listed = entries.find(|listed| listed.entry.id == id);
    let mut removed = index.removed.iter();
    let removed = removed.find(|removed| removed.id == id);
    let Some(listed) = listed else {
        update.is_gone = true;
        update.removed = removed.cloned();
        return update;
    };
    let entry = &listed.entry;
    if listed.digest == origin.digest {
        update.problem.clone_from(&entry.problem);
        return update;
    }
    // Something was wrong with a version from before the one in the list.
    update.removed = removed.cloned();
    if is_newer(&origin.version, &entry.version) {
        return update;
    }
    let new = |reasons: &[Reason], old: &[String]| -> Vec<Reason> {
        let reasons = reasons.iter();
        let reasons = reasons.filter(|reason| !old.contains(&reason.name));
        reasons.cloned().collect()
    };
    update.newer = Some(entry.version.clone());
    update.new_permissions = new(&entry.permissions, &origin.permissions);
    update.new_hosts = new(&entry.hosts, &origin.hosts);
    if entry.author != origin.author {
        update.new_author = Some(entry.author.clone());
    }
    update
}
