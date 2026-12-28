// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What the user allowed code of others to do, in a file of its own in the state folder. It never
//! gets into a profile, a setting or an export.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use usrdeck_core::file::kinds::{GRANTS, ROUTINE_GRANTS};
use usrdeck_core::file::{self, Kind, Problem};
use usrdeck_core::grant::{Permission, SubjectKind};

/// Nobody has that many. More would only be left over from things that are gone.
const MOST: usize = 5000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Grant {
    hash: String,
    /// Permissions that this version does not know make the whole file unreadable, so an older
    /// usrdeck asks again.
    permissions: BTreeSet<Permission>,
}

#[derive(Default, Serialize, Deserialize)]
struct Content {
    items: BTreeMap<String, Grant>,
    plugins: BTreeMap<String, Grant>,
}

/// A file of its own, because an older usrdeck would lose everything with a new kind in the other.
#[derive(Default, Serialize, Deserialize)]
struct Scripts {
    routines: BTreeMap<String, Grant>,
}

pub struct Grants {
    path: PathBuf,
    content: Content,
    scripts: Scripts,
}

impl Grants {
    /// A file that is broken, or that others could have written, means that nothing is allowed.
    pub fn load(path: PathBuf) -> Self {
        Self {
            content: load(&GRANTS, &path),
            scripts: load(&ROUTINE_GRANTS, &of_routines(&path)),
            path,
        }
    }

    /// None: the user has not allowed the code with this hash.
    pub fn get(&self, kind: SubjectKind, subject: &str, hash: &str) -> Option<Vec<Permission>> {
        let grant = self.of(kind).get(subject)?;
        let is_same = !hash.is_empty() && grant.hash == hash;
        is_same.then(|| grant.permissions.iter().cloned().collect())
    }

    /// Nothing changes when it cannot be saved.
    pub fn set(
        &mut self,
        kind: SubjectKind,
        subject: &str,
        hash: &str,
        permissions: impl IntoIterator<Item = Permission>,
    ) -> Result<(), String> {
        let grant = Grant {
            hash: hash.into(),
            permissions: permissions.into_iter().collect(),
        };
        let grants = self.of_mut(kind);
        if grants.len() >= MOST && !grants.contains_key(subject) {
            return Err("too much is allowed already".into());
        }
        let old = grants.insert(subject.into(), grant);
        self.save(kind).inspect_err(|_| {
            match old {
                Some(old) => self.of_mut(kind).insert(subject.into(), old),
                None => self.of_mut(kind).remove(subject),
            };
        })
    }

    /// It is gone at once, also when the file cannot be saved.
    pub fn remove(&mut self, kind: SubjectKind, subject: &str) -> Result<(), String> {
        match self.of_mut(kind).remove(subject) {
            Some(_) => self.save(kind),
            None => Ok(()),
        }
    }

    fn of(&self, kind: SubjectKind) -> &BTreeMap<String, Grant> {
        match kind {
            SubjectKind::Item => &self.content.items,
            SubjectKind::Plugin => &self.content.plugins,
            SubjectKind::Routine => &self.scripts.routines,
        }
    }

    fn of_mut(&mut self, kind: SubjectKind) -> &mut BTreeMap<String, Grant> {
        match kind {
            SubjectKind::Item => &mut self.content.items,
            SubjectKind::Plugin => &mut self.content.plugins,
            SubjectKind::Routine => &mut self.scripts.routines,
        }
    }

    fn save(&self, kind: SubjectKind) -> Result<(), String> {
        let result = match kind {
            SubjectKind::Routine => ROUTINE_GRANTS.save(&of_routines(&self.path), &self.scripts),
            SubjectKind::Item | SubjectKind::Plugin => GRANTS.save(&self.path, &self.content),
        };
        result.map_err(|error| format!("cannot save what is allowed: {error}"))
    }
}

fn of_routines(path: &Path) -> PathBuf {
    path.with_file_name("routine-grants.json")
}

fn load<T: Default + DeserializeOwned>(kind: &Kind, path: &Path) -> T {
    match read(kind, path) {
        Ok(content) => content,
        Err(Problem::Missing) => T::default(),
        Err(problem) => {
            eprintln!(
                "usrdeckd: {}: {problem}. Nothing in it is allowed",
                path.display()
            );
            T::default()
        }
    }
}

fn read<T: DeserializeOwned>(kind: &Kind, path: &Path) -> Result<T, Problem> {
    let is_only_ours = file::is_only_ours(path).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => Problem::Missing,
        _ => Problem::Unreadable(error.to_string()),
    })?;
    if !is_only_ours {
        return Err(Problem::Unreadable("others can change it".into()));
    }
    kind.load(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;
    use std::fs;

    const ITEM: SubjectKind = SubjectKind::Item;

    #[test]
    fn a_grant_is_for_one_hash_and_survives_a_start() {
        let folder = Folder::new();
        let path = folder.0.join("state/grants.json");
        let mut grants = Grants::load(path.clone());
        grants.set(ITEM, "a", "1", [Permission::System]).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        assert!(file::is_only_ours(&path).unwrap());

        let mut again = Grants::load(path.clone());
        assert_eq!(again.get(ITEM, "a", "1"), Some(vec![Permission::System]));
        assert_eq!(again.get(ITEM, "a", "2"), None);
        assert_eq!(again.get(ITEM, "a", ""), None);
        assert_eq!(again.get(SubjectKind::Plugin, "a", "1"), None);
        again.remove(ITEM, "a").unwrap();
        assert_eq!(Grants::load(path).get(ITEM, "a", "1"), None);
    }

    #[test]
    fn routines_have_a_file_of_their_own() {
        let folder = Folder::new();
        let path = folder.0.join("grants.json");
        let mut grants = Grants::load(path.clone());
        grants.set(ITEM, "a", "1", []).unwrap();
        let before = fs::read_to_string(&path).unwrap();
        let script = SubjectKind::Routine;
        grants.set(script, "a", "2", [Permission::Deck]).unwrap();
        // An older usrdeck still reads everything that it knows.
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        let again = Grants::load(path);
        assert_eq!(again.get(script, "a", "2"), Some(vec![Permission::Deck]));
        assert_eq!(again.get(script, "a", "1"), None);
        assert_eq!(again.get(ITEM, "a", "2"), None);
    }

    #[test]
    fn a_broken_or_open_file_allows_nothing() {
        let folder = Folder::new();
        let path = folder.0.join("grants.json");
        let mut grants = Grants::load(path.clone());
        grants.set(ITEM, "a", "1", []).unwrap();
        let good = fs::read_to_string(&path).unwrap();
        let get = || Grants::load(path.clone()).get(ITEM, "a", "1");
        assert_eq!(get(), Some(Vec::new()));

        #[cfg(unix)]
        {
            use std::fs::Permissions;
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, Permissions::from_mode(0o620)).unwrap();
            assert_eq!(get(), None);
            fs::set_permissions(&path, Permissions::from_mode(0o600)).unwrap();
        }
        for text in ["", "{", &good.replace("[]", r#"["everything"]"#)] {
            fs::write(&path, text).unwrap();
            assert_eq!(get(), None, "{text}");
        }
        fs::write(&path, good).unwrap();
        assert_eq!(get(), Some(Vec::new()));
    }

    #[test]
    fn a_newer_file_allows_nothing_and_stays() {
        let folder = Folder::new();
        let path = folder.0.join("grants.json");
        Grants::load(path.clone()).set(ITEM, "a", "1", []).unwrap();
        let good = fs::read_to_string(&path).unwrap();
        let newer = good.replace("\"format\": 1", "\"format\": 2");
        assert_ne!(good, newer);
        fs::write(&path, &newer).unwrap();
        let mut grants = Grants::load(path.clone());
        assert_eq!(grants.get(ITEM, "a", "1"), None);
        assert!(grants.set(ITEM, "a", "1", []).is_err());
        assert_eq!(grants.get(ITEM, "a", "1"), None);
        assert_eq!(fs::read_to_string(&path).unwrap(), newer);
    }

    #[test]
    fn what_cannot_be_saved_is_not_allowed() {
        let folder = Folder::new();
        fs::write(folder.0.join("file"), "").unwrap();
        let mut grants = Grants::load(folder.0.join("file/grants.json"));
        assert!(grants.set(ITEM, "a", "1", []).is_err());
        assert_eq!(grants.get(ITEM, "a", "1"), None);
    }
}
