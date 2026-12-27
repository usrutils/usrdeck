// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The plugins that come with usrdeck. Each has a folder like every other plugin, and who deletes
//! the folder removes the plugin.
//!
//! Such a folder is only a sign that the plugin is there. What runs, and what the lists say, never
//! comes from it but from usrdeck itself. A folder gets nothing for its name: with other files
//! than those that usrdeck wrote, the plugin is off.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::{Deserialize, Serialize};
use usrdeck_core::api::Api;
use usrdeck_core::file::kinds::FOLDERS;
use usrdeck_core::grant::hash_files;

/// About a changed folder, for people.
pub const CHANGED: &str =
    "Its files were changed, so it is off. Restore it, or rename its folder to keep yours.";

/// A plugin that is a part of a program of usrdeck.
#[derive(Clone, Debug)]
pub struct Own {
    pub id: String,
    pub name: String,
    pub version: String,
    /// One line for people.
    pub description: String,
    /// The text of an SVG file.
    pub icon: String,
    pub apis: Vec<Api>,
    pub program: PathBuf,
    pub arguments: Vec<OsString>,
    /// It starts programs of the user, which need the whole environment.
    pub starts_programs: bool,
    /// Files with what it found out by itself. They go with the plugin.
    pub leftovers: Vec<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Here,
    /// The user deleted it.
    Removed,
    /// Its folder has something else than usrdeck wrote.
    Changed,
}

impl Own {
    /// The files of its folder, by name.
    fn files(&self) -> [(&'static str, String); 2] {
        let text = |text: &str| toml::Value::from(text).to_string();
        let mut about = format!(
            "# This plugin comes with usrdeck. Its program is a part of usrdeckd, so there is no\n\
             # program here. Delete this folder to remove the plugin. If you change a file in it,\n\
             # the plugin is off until you restore it.\n\n\
             name = {}\nversion = {}\nauthor = \"usrdeck\"\ndescription = {}\n\
             homepage = \"https://deck.usrutils.org\"\ncommand = [\"usrdeckd\", \"--plugin\", {}]\n",
            text(&self.name),
            text(&self.version),
            text(&self.description),
            text(&self.id),
        );
        for api in &self.apis {
            let (name, note) = (text(&api.name), text(&api.note));
            about.push_str(&format!("\n[[api]]\nname = {name}\nnote = {note}\n"));
        }
        [("icon.svg", self.icon.clone()), ("plugin.toml", about)]
    }

    pub fn folder_name(&self) -> String {
        format!("{}.usrdeck", self.id)
    }

    /// Whether the folder has exactly what this version writes.
    fn is_in(&self, folder: &Path) -> bool {
        let files = self.files();
        let has = |(name, text): &(&str, String)| {
            let path = folder.join(name);
            // The size first, because somebody may have put anything there.
            let info = fs::symlink_metadata(&path);
            info.is_ok_and(|info| info.is_file() && info.len() == text.len() as u64)
                && fs::read(&path).is_ok_and(|bytes| bytes == text.as_bytes())
        };
        let count = || fs::read_dir(folder).map_or(0, Iterator::count);
        is_folder(folder) && count() == files.len() && files.iter().all(has)
    }
}

/// Not a link to one.
fn is_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|info| info.is_dir())
}

fn is_there(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// The hash of what usrdeck wrote last, by id. A plugin that is not in here is a new one.
    written: BTreeMap<String, String>,
}

/// The folders in the plugin folder that belong to usrdeck.
pub struct Folders {
    root: PathBuf,
    file: PathBuf,
    kept: Kept,
}

impl Folders {
    pub fn new(root: PathBuf, file: PathBuf) -> Self {
        // Without the file, folders of this version are still known by what is in them.
        let kept = FOLDERS.load(&file).unwrap_or_default();
        Self { root, file, kept }
    }

    fn path(&self, own: &Own) -> PathBuf {
        self.root.join(own.folder_name())
    }

    /// Next to the folder while it is written. It is hidden, so nobody takes it for a plugin.
    fn draft(&self, own: &Own) -> PathBuf {
        self.root.join(format!(".{}.new", own.folder_name()))
    }

    /// Looks at the folder. Writes one that is new, and renews one that is as usrdeck left it.
    /// `is_removed`: the list of removed plugins has it.
    pub fn settle(&mut self, own: &Own, is_removed: bool) -> State {
        let path = self.path(own);
        let known = self.kept.written.get(&own.id).cloned();
        if !is_there(&path) {
            // A draft means that usrdeck stopped between the old folder and the new one.
            let is_cut_off = known.is_some() && own.is_in(&self.draft(own));
            if !is_cut_off && (is_removed || known.is_some()) {
                return State::Removed;
            }
            self.try_to_write(own);
            return State::Here;
        }
        if own.is_in(&path) {
            self.remember(own);
            return State::Here;
        }
        let is_left_alone = known.is_some_and(|known| {
            is_folder(&path) && hash_files(&own.id, &path).is_ok_and(|hash| hash == known)
        });
        if is_left_alone {
            self.try_to_write(own);
            return State::Here;
        }
        State::Changed
    }

    /// The plugin works without its folder, so a full disk does not take it away.
    fn try_to_write(&mut self, own: &Own) {
        if let Err(error) = self.write(own) {
            let path = self.path(own);
            eprintln!("usrdeckd: cannot write {}: {error}", path.display());
        }
    }

    fn write(&mut self, own: &Own) -> io::Result<()> {
        let (path, draft) = (self.path(own), self.draft(own));
        clear(&draft)?;
        fs::create_dir_all(&draft)?;
        for (name, text) in own.files() {
            fs::write(draft.join(name), text)?;
        }
        clear(&path)?;
        fs::rename(&draft, &path)?;
        self.remember(own);
        Ok(())
    }

    fn remember(&mut self, own: &Own) {
        let hash = match hash_files(&own.id, &self.path(own)) {
            Ok(hash) => hash,
            Err(error) => return eprintln!("usrdeckd: {}: {error}", own.id),
        };
        let old = self.kept.written.insert(own.id.clone(), hash.clone());
        if old.as_ref() == Some(&hash) {
            return;
        }
        if let Err(error) = FOLDERS.save(&self.file, &self.kept) {
            eprintln!("usrdeckd: cannot save {}: {error}", self.file.display());
        }
    }

    /// Deletes the folder. A changed one is kept under another name.
    pub fn remove(&mut self, own: &Own) -> Result<(), String> {
        let path = self.path(own);
        let result = if own.is_in(&path) {
            clear(&path)
        } else {
            self.put_aside(own)
        };
        result.map_err(|error| format!("cannot remove {}: {error}", path.display()))
    }

    /// Writes the folder again. A changed one is kept under another name.
    pub fn restore(&mut self, own: &Own) -> Result<(), String> {
        let path = self.path(own);
        if own.is_in(&path) {
            return Ok(());
        }
        self.put_aside(own)
            .and_then(|()| self.write(own))
            .map_err(|error| format!("cannot write {}: {error}", path.display()))
    }

    /// Never over an older one.
    fn put_aside(&self, own: &Own) -> io::Result<()> {
        let path = self.path(own);
        if !is_there(&path) {
            return Ok(());
        }
        let name = own.folder_name();
        let mut old = self.root.join(format!("{name}.old"));
        let mut number = 2;
        while is_there(&old) {
            old = self.root.join(format!("{name}.old-{number}"));
            number += 1;
        }
        fs::rename(path, old)
    }
}

/// Of a link only the link goes.
fn clear(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(info) if info.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
#[path = "own_tests.rs"]
mod tests;
