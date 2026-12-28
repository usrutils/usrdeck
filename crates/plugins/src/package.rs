// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Plugins that are not installed yet: from a ZIP file, from a folder, or file by file.
//!
//! The files go into a folder of their own outside of the plugin folder, and nothing in them runs.
//! Only `Host::install` moves them into their place. That is one step, so a plugin is either the
//! old version or the new one.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use usrdeck_core::api::Api;
use usrdeck_core::grant::Permission;
use usrdeck_core::ipc::PluginKind;
use zip::ZipArchive;

use crate::folder::{KINDS, TAKEN, check_id, kind_of};
use crate::manifest;
use crate::system;

/// Of files with a plugin for the app of Elgato. They are ZIP files.
pub const ENDING: &str = "streamDeckPlugin";

/// What the folder of a draft has in it: the new version, a folder with the old one while they
/// change places, and what only waits to be deleted.
const NEW: &str = "new";
const OLD: &str = "old";
const GONE: &str = "gone";
/// What was left behind for this long belongs to nobody.
const FORGOTTEN: Duration = Duration::from_secs(24 * 60 * 60);
/// Windows needs a moment until the files of a program that ended are free.
const TRIES: u32 = 40;
const PAUSE: Duration = Duration::from_millis(50);
/// Folders in folders.
const DEEPEST: usize = 16;
/// Bytes in the path of a file.
const LONGEST: usize = 240;

#[derive(Clone, Copy)]
struct Limits {
    files: usize,
    bytes: u64,
}

impl Limits {
    fn of(kind: PluginKind) -> Self {
        match kind {
            // Those that bring a whole browser along have some hundred megabytes.
            PluginKind::Elgato => Self {
                files: 50_000,
                bytes: 2 * 1024 * 1024 * 1024,
            },
            // More cannot ask for permissions, see `grant::hash_files`.
            _ => Self {
                files: 5000,
                bytes: 64 * 1024 * 1024,
            },
        }
    }
}

/// What is installed now under the same name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Installed {
    pub version: String,
    pub author: String,
    pub wants: Vec<Permission>,
}

/// A plugin that is not installed yet. Its files go when nobody installs it.
#[derive(Debug)]
pub struct Package {
    pub kind: PluginKind,
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub wants: Vec<Permission>,
    pub apis: Vec<Api>,
    pub files: usize,
    pub bytes: u64,
    /// Why it would not run on this computer as it is.
    pub problem: Option<String>,
    pub installed: Option<Installed>,
    draft: Draft,
}

/// The files of a plugin, one after another. They go when it is dropped.
#[derive(Debug)]
pub struct Draft {
    /// The one with the folder of all plugins.
    data: PathBuf,
    folder: PathBuf,
    files: usize,
    bytes: u64,
    /// The paths of files and folders as they are written, by how they are compared on Windows.
    names: HashMap<String, String>,
}

impl Draft {
    /// `data` is the folder with the one of all plugins.
    pub fn in_data(data: &Path) -> Result<Self, String> {
        let drafts = data.join("drafts");
        let create = || -> io::Result<PathBuf> {
            fs::create_dir_all(&drafts)?;
            clean(data);
            let folder = drafts.join(random()?);
            fs::create_dir(&folder)?;
            fs::create_dir(folder.join(NEW))?;
            Ok(folder)
        };
        Ok(Self {
            data: data.into(),
            folder: create().map_err(wrong)?,
            files: 0,
            bytes: 0,
            names: HashMap::new(),
        })
    }

    /// `path` is in the folder of the plugin, with `/`.
    pub fn add(&mut self, path: &str, bytes: &[u8], is_executable: bool) -> Result<(), String> {
        let mode = is_executable.then_some(0o755);
        self.add_from(path, bytes, mode, Limits::of(PluginKind::Elgato))
    }

    fn add_from(
        &mut self,
        path: &str,
        from: impl Read,
        mode: Option<u32>,
        limits: Limits,
    ) -> Result<(), String> {
        if self.files >= limits.files {
            return Err("There are too many files in it for a plugin".into());
        }
        let place = self.place(path)?;
        fs::create_dir_all(place.parent().unwrap_or(&place)).map_err(wrong)?;
        let left = limits.bytes.saturating_sub(self.bytes);
        // The size that a file claims is not trusted.
        let written = write(&place, from.take(left + 1)).map_err(wrong)?;
        if written > left {
            return Err("It is too large for a plugin".into());
        }
        system::keep_executable(&place, mode).map_err(wrong)?;
        self.files += 1;
        self.bytes += written;
        Ok(())
    }

    /// Where a file goes. The same names are good or bad on every system.
    fn place(&mut self, path: &str) -> Result<PathBuf, String> {
        let parts: Vec<&str> = path.split('/').collect();
        let is_good = path.len() <= LONGEST && parts.len() <= DEEPEST;
        if !is_good || !parts.iter().all(|part| is_good_name(part)) {
            return Err("There are files in it that do not belong into a plugin".into());
        }
        let mut inside = String::new();
        for part in &parts {
            if !inside.is_empty() {
                inside.push('/');
            }
            inside += part;
            let known = self.names.entry(inside.to_lowercase());
            if *known.or_insert_with(|| inside.clone()) != inside {
                return Err(format!(
                    "Two files or folders in it have the same name on Windows: {inside}"
                ));
            }
        }
        Ok(self
            .folder
            .join(NEW)
            .join(parts.iter().collect::<PathBuf>()))
    }

    /// `name` is the one of its folder, such as `moon.usrdeckweb`. Reads what the plugin says about
    /// itself, and what is installed now.
    pub fn finish(self, name: &str) -> Result<Package, String> {
        let (id, kind) = kind_of(name).ok_or("This is not the folder of a plugin")?;
        check_id(id)?;
        if TAKEN.contains(&id) {
            return Err(format!("The name {id} is taken"));
        }
        let limits = Limits::of(kind);
        if self.files > limits.files || self.bytes > limits.bytes {
            return Err("It is too large for a plugin".into());
        }
        let about = manifest::about(kind, &self.folder.join(NEW), id)?;
        Ok(Package {
            installed: installed(&self.data, id, kind)?,
            kind,
            id: id.into(),
            name: about.name,
            version: about.version,
            author: about.author,
            description: about.description,
            wants: about.wants,
            apis: about.apis,
            files: self.files,
            bytes: self.bytes,
            problem: about.problem,
            draft: self,
        })
    }
}

impl Drop for Draft {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl Package {
    /// The files before the installation.
    pub fn folder(&self) -> PathBuf {
        self.draft.folder.join(NEW)
    }

    /// The name that its folder gets in the plugin folder.
    pub fn folder_name(&self) -> String {
        folder_name(&self.id, self.kind)
    }

    /// Whether it still replaces what the user knows about.
    pub(crate) fn check(&self) -> Result<(), String> {
        if installed(&self.draft.data, &self.id, self.kind)? != self.installed {
            return Err("Something else was installed meanwhile. Start again".into());
        }
        Ok(())
    }

    /// The old version does not run any more, and comes back if the new one cannot be moved.
    pub(crate) fn put_in_place(self) -> Result<(), String> {
        let name = self.folder_name();
        let wrong = |error: io::Error| format!("Cannot install {name}: {error}");
        let plugins = self.draft.data.join("plugins");
        fs::create_dir_all(&plugins).map_err(wrong)?;
        let place = plugins.join(&name);
        let old = self.draft.folder.join(OLD);
        fs::create_dir(&old).map_err(wrong)?;
        let old = old.join(&name);
        let has_old = fs::symlink_metadata(&place).is_ok();
        if has_old {
            rename(&place, &old).map_err(wrong)?;
        }
        if let Err(error) = rename(&self.folder(), &place) {
            if has_old && rename(&old, &place).is_err() {
                // The old version must not go with the draft. `recover` brings it back.
                std::mem::forget(self);
                return Err(format!(
                    "Cannot install {name}: {error}. The old version comes back with the next start"
                ));
            }
            return Err(wrong(error));
        }
        discard(&old);
        Ok(())
    }
}

/// By the name of a file or folder. Other files can still be plugins, see `read`.
pub fn is_package(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let is_file = Path::new(&*name).extension().is_some_and(|ending| {
        ending.eq_ignore_ascii_case(ENDING) || ending.eq_ignore_ascii_case("zip")
    });
    is_file || kind_of(&name).is_some()
}

/// Copies the folder of a plugin or unpacks a ZIP file with one, without installing it. `data` is
/// the folder with the one of all plugins.
pub fn read(data: &Path, path: &Path) -> Result<Package, String> {
    let info = fs::metadata(path).map_err(|error| format!("Cannot read the file: {error}"))?;
    if info.is_dir() {
        copy(data, path)
    } else {
        unpack(data, path, Limits::of)
    }
}

fn copy(data: &Path, from: &Path) -> Result<Package, String> {
    // Also for `.` and links.
    let from = from.canonicalize().map_err(wrong)?;
    let name = from.file_name().unwrap_or_default().to_string_lossy();
    let (_, kind) = kind_of(&name).ok_or_else(no_plugin)?;
    let mut draft = Draft::in_data(data)?;
    let mut open = vec![(from.clone(), String::new())];
    while let Some((folder, inside)) = open.pop() {
        for item in fs::read_dir(folder).map_err(wrong)? {
            let item = item.map_err(wrong)?;
            let name = item.file_name();
            let name = name
                .to_str()
                .ok_or("There is a file name in it that is no text")?;
            if is_left_out(name) {
                continue;
            }
            let inside = format!("{inside}{name}");
            let kind_of_file = item.file_type().map_err(wrong)?;
            if kind_of_file.is_dir() {
                draft.place(&inside)?;
                open.push((item.path(), inside + "/"));
            } else if kind_of_file.is_file() {
                let file = File::open(item.path()).map_err(wrong)?;
                let mode = system::mode(&file);
                draft.add_from(&inside, file, mode, Limits::of(kind))?;
            } else {
                return Err(links());
            }
        }
    }
    draft.finish(&name)
}

/// What programs and people leave in folders, and no plugin needs.
fn is_left_out(name: &str) -> bool {
    matches!(name, ".git" | ".DS_Store" | "__MACOSX" | "Thumbs.db")
}

fn unpack(data: &Path, file: &Path, limits: fn(PluginKind) -> Limits) -> Result<Package, String> {
    let open = File::open(file).map_err(|error| format!("Cannot read the file: {error}"))?;
    let mut archive = ZipArchive::new(BufReader::new(open))
        .map_err(|_| "This is not a plugin file, or it is damaged".to_string())?;
    let damaged = |error: &dyn std::fmt::Display| format!("The file is damaged: {error}");
    if archive.len() > limits(PluginKind::Elgato).files {
        return Err("There are too many files in it for a plugin".into());
    }

    // All names first, because the folder says what it is.
    let mut names = Vec::new();
    let mut folder: Option<String> = None;
    for number in 0..archive.len() {
        let item = archive.by_index(number).map_err(|error| damaged(&error))?;
        let name = item.name().map_err(|error| damaged(&error))?;
        let name = name.replace('\\', "/");
        let path = name.trim_end_matches('/');
        if path.split('/').any(is_left_out) {
            names.push(None);
            continue;
        }
        let (first, inside) = path.split_once('/').unwrap_or((path, ""));
        let is_same = folder.get_or_insert_with(|| first.into()) == first;
        if !is_same || kind_of(first).is_none() || (inside.is_empty() && item.is_file()) {
            return Err(no_plugin());
        }
        names.push(Some(inside.to_owned()));
    }
    let folder = folder.ok_or("The file is empty")?;
    let (_, kind) = kind_of(&folder).ok_or_else(no_plugin)?;
    let limits = limits(kind);

    let mut draft = Draft::in_data(data)?;
    for (number, name) in names.iter().enumerate() {
        let Some(name) = name.as_ref().filter(|name| !name.is_empty()) else {
            continue;
        };
        let item = archive.by_index(number).map_err(|error| damaged(&error))?;
        if item.is_symlink() {
            return Err(links());
        }
        if item.is_file() {
            let mode = item.unix_mode();
            draft.add_from(name, item, mode, limits)?;
        } else {
            let place = draft.place(name)?;
            fs::create_dir_all(place).map_err(wrong)?;
        }
    }
    draft.finish(&folder)
}

fn no_plugin() -> String {
    let endings = KINDS.map(|(ending, _)| ending).join(", ");
    format!("A plugin is one folder that ends with one of {endings}, or a ZIP file with it")
}

fn links() -> String {
    "There are links in it, which a plugin cannot have".into()
}

fn wrong(error: io::Error) -> String {
    format!("Cannot read the plugin: {error}")
}

fn folder_name(id: &str, kind: PluginKind) -> String {
    let mut kinds = KINDS.into_iter();
    let ending = kinds.find_map(|(ending, own)| (own == kind).then_some(ending));
    format!("{id}{}", ending.unwrap_or_default())
}

/// One of another kind has to go first, because both would have the same name.
fn installed(data: &Path, id: &str, kind: PluginKind) -> Result<Option<Installed>, String> {
    let mut found = None;
    for (_, own) in KINDS {
        let folder = data.join("plugins").join(folder_name(id, own));
        if fs::symlink_metadata(&folder).is_err() {
            continue;
        }
        if own != kind {
            return Err(format!(
                "There is another plugin with the name {id}. Remove it first"
            ));
        }
        // A broken one can be replaced too.
        let about = manifest::about(kind, &folder, id).unwrap_or_default();
        found = Some(Installed {
            version: about.version,
            author: about.author,
            wants: about.wants,
        });
    }
    Ok(found)
}

/// Not only for this system: the same file is good or bad everywhere.
fn is_good_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let stem = stem.to_lowercase();
    let mut ports = ["com", "lpt"]
        .iter()
        .filter_map(|port| stem.strip_prefix(port));
    // Windows takes the small digits ¹, ² and ³ too.
    let is_number = |rest: &str| {
        let mut letters = rest.chars();
        let is_digit = |c: char| c.is_ascii_digit() || matches!(c, '¹' | '²' | '³');
        letters.next().is_some_and(is_digit) && letters.next().is_none()
    };
    let is_device = ["con", "prn", "aux", "nul", "conin$", "conout$"].contains(&stem.as_str())
        || ports.any(is_number);
    // This is also about `.`, `..` and empty names.
    !is_device
        && !name.is_empty()
        && !name.ends_with(['.', ' '])
        && !name.starts_with(' ')
        && !name.chars().any(|c| {
            c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
}

/// Never over another file.
fn write(path: &Path, mut from: impl Read) -> io::Result<u64> {
    let mut to = OpenOptions::new().write(true).create_new(true).open(path)?;
    let count = io::copy(&mut from, &mut to)?;
    to.flush()?;
    Ok(count)
}

fn random() -> io::Result<String> {
    let mut bytes = [0; 8];
    system::fill_random(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Old versions that never came back because usrdeckd was stopped at the wrong moment: where they
/// are, and where they belong.
fn lost(data: &Path, draft: &Path) -> Vec<(PathBuf, PathBuf)> {
    let items = fs::read_dir(draft.join(OLD))
        .into_iter()
        .flatten()
        .flatten();
    let places = items.map(|item| {
        let place = data.join("plugins").join(item.file_name());
        (item.path(), place)
    });
    places
        .filter(|(_, place)| fs::symlink_metadata(place).is_err())
        .collect()
}

/// To be called before any plugin runs.
pub(crate) fn recover(data: &Path) {
    let drafts = fs::read_dir(data.join("drafts"));
    for draft in drafts.into_iter().flatten().flatten() {
        for (from, to) in lost(data, &draft.path()) {
            if let Err(error) = rename(&from, &to) {
                eprintln!("usrdeckd: cannot bring back {}: {error}", to.display());
            }
        }
    }
}

/// Removes what a program that was stopped left behind.
fn clean(data: &Path) {
    let drafts = fs::read_dir(data.join("drafts"));
    for item in drafts.into_iter().flatten().flatten() {
        if !lost(data, &item.path()).is_empty() {
            continue;
        }
        let age = item.metadata().and_then(|info| info.modified());
        let age = age.map(|time| SystemTime::now().duration_since(time).unwrap_or_default());
        if age.is_ok_and(|age| age > FORGOTTEN) {
            let _ = fs::remove_dir_all(item.path());
        }
    }
}

/// Deletes the folder of a plugin. Of a link only the link goes.
pub(crate) fn remove(data: &Path, id: &str, kind: PluginKind) -> Result<(), String> {
    let folder = data.join("plugins").join(folder_name(id, kind));
    // First out of the way at once, because deleting many files takes a while.
    let draft = Draft::in_data(data)?;
    let old = draft.folder.join(GONE);
    rename(&folder, &old)
        .map_err(|error| format!("Cannot remove {}: {error}", folder.display()))?;
    discard(&old);
    Ok(())
}

/// `clean` takes what stays.
fn discard(old: &Path) {
    let is_folder = fs::symlink_metadata(old).is_ok_and(|info| info.is_dir());
    let _ = if is_folder {
        fs::remove_dir_all(old)
    } else {
        fs::remove_file(old)
    };
}

fn rename(from: &Path, to: &Path) -> io::Result<()> {
    for _ in 1..TRIES {
        match fs::rename(from, to) {
            Err(error) if cfg!(windows) && error.kind() == io::ErrorKind::PermissionDenied => {
                std::thread::sleep(PAUSE);
            }
            other => return other,
        }
    }
    fs::rename(from, to)
}

#[cfg(test)]
#[path = "package_tests.rs"]
mod tests;
