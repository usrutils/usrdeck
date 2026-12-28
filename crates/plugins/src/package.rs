// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Installs plugins from `.streamDeckPlugin` files, which are ZIP files with one folder.
//!
//! The editor and usrdeckctl unpack the file next to the other plugins, under a name that nobody
//! takes for a plugin. That can take a while. usrdeckd then only has to stop the old version and
//! to rename the folder.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use usrdeck_core::ipc::PluginKind;
use zip::ZipArchive;

use crate::elgato::manifest;
use crate::folder::{TAKEN, check_id, kind_of};
use crate::system;

pub const ENDING: &str = "streamDeckPlugin";

const FOLDER: &str = ".sdPlugin";
const DRAFT: &str = ".new-";
const OLD: &str = ".old-";
/// What was left behind for this long belongs to nobody.
const FORGOTTEN: Duration = Duration::from_secs(24 * 60 * 60);
/// Windows needs a moment until the files of a program that ended are free.
const TRIES: u32 = 40;
const PAUSE: Duration = Duration::from_millis(50);

struct Limits {
    files: usize,
    bytes: u64,
}

/// Plugins that bring a whole browser along have some hundred megabytes.
const LIMITS: Limits = Limits {
    files: 50_000,
    bytes: 2 * 1024 * 1024 * 1024,
};

/// An unpacked plugin that is not installed yet. Its files go when nobody installs it.
#[derive(Debug)]
pub struct Package {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    /// The version that is installed now.
    pub installed: Option<String>,
    /// Why it would not run on this computer as it is.
    pub problem: Option<String>,
    draft: PathBuf,
    is_taken: bool,
}

impl Package {
    pub fn question(&self) -> String {
        let by = match self.author.as_str() {
            "" => String::new(),
            author => format!(" by {author}"),
        };
        match &self.installed {
            Some(old) if *old == self.version => {
                format!("Install {} {}{by} again?", self.name, self.version)
            }
            Some(old) => format!("Replace {} {old} with {}{by}?", self.name, self.version),
            None => format!("Install {} {}{by}?", self.name, self.version),
        }
    }

    /// For people, before they say yes.
    pub fn warning(&self) -> String {
        let mut text = "A plugin is a program, and can do on this computer what you can do. \
            Install only what you trust."
            .to_string();
        if let Some(problem) = &self.problem {
            text += &format!(" It would not run now: {problem}.");
        }
        text
    }

    /// The name for `Call::InstallPlugin`. From here on usrdeckd owns the files.
    pub fn hand_over(mut self) -> String {
        self.is_taken = true;
        let name = self.draft.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }
}

impl Drop for Package {
    fn drop(&mut self) {
        if !self.is_taken {
            let _ = fs::remove_dir_all(&self.draft);
        }
    }
}

pub fn is_package(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ending| ending.eq_ignore_ascii_case(ENDING))
}

/// Unpacks a file into the plugin folder, without installing it.
pub fn unpack(file: &Path) -> Result<Package, String> {
    unpack_into(&usrdeck_core::paths::data().join("plugins"), file)
}

/// `folder` is the one with all plugins.
pub fn unpack_into(folder: &Path, file: &Path) -> Result<Package, String> {
    unpack_to(folder, file, &LIMITS)
}

fn unpack_to(root: &Path, file: &Path, limits: &Limits) -> Result<Package, String> {
    let wrong = |error: io::Error| format!("Cannot unpack the plugin: {error}");
    let open = File::open(file).map_err(|error| format!("Cannot read the file: {error}"))?;
    let mut archive = ZipArchive::new(BufReader::new(open))
        .map_err(|_| "This is not a plugin file, or it is damaged".to_string())?;
    if archive.len() > limits.files {
        return Err("There are too many files in it for a plugin".into());
    }
    fs::create_dir_all(root).map_err(wrong)?;
    clean(root);
    let mut package = Package {
        id: String::new(),
        name: String::new(),
        version: String::new(),
        author: String::new(),
        installed: None,
        problem: None,
        draft: root.join(format!("{DRAFT}{}", random().map_err(wrong)?)),
        is_taken: false,
    };
    fs::create_dir(&package.draft).map_err(wrong)?;

    let mut folder: Option<String> = None;
    let mut left = limits.bytes;
    for number in 0..archive.len() {
        let damaged = |error: &dyn std::fmt::Display| format!("The file is damaged: {error}");
        let item = archive.by_index(number).map_err(|error| damaged(&error))?;
        let name = item.name().map_err(|error| damaged(&error))?;
        let name = name.replace('\\', "/");
        // Some programs for the Mac add these.
        if name.starts_with("__MACOSX/") || name.ends_with(".DS_Store") {
            continue;
        }
        let parts: Vec<&str> = name.split('/').filter(|part| !part.is_empty()).collect();
        if name.starts_with('/') || !parts.iter().all(|part| is_good_name(part)) {
            return Err("There are files in it that do not belong into a plugin".into());
        }
        let Some(first) = parts.first() else { continue };
        let is_same = folder.get_or_insert_with(|| (*first).into()) == first;
        if !is_same || !first.ends_with(FOLDER) || (item.is_file() && parts.len() < 2) {
            return Err(format!(
                "A plugin file has one folder that ends with {FOLDER}"
            ));
        }
        if item.is_symlink() {
            return Err("There are links in it, which a plugin cannot have".into());
        }
        let mode = item.unix_mode();
        let path = package.draft.join(parts.iter().collect::<PathBuf>());
        if !item.is_file() {
            fs::create_dir_all(&path).map_err(wrong)?;
            continue;
        }
        fs::create_dir_all(path.parent().unwrap_or(root)).map_err(wrong)?;
        // The size that the file claims is not trusted.
        let written = write(&path, item.take(left + 1)).map_err(wrong)?;
        left = left
            .checked_sub(written)
            .ok_or("It is too large for a plugin")?;
        system::keep_executable(&path, mode).map_err(wrong)?;
    }

    let folder = folder.ok_or("The file is empty")?;
    package.id = folder.trim_end_matches(FOLDER).into();
    check_id(&package.id)?;
    let inside = package.draft.join(&folder);
    let manifest = manifest::read(&inside)?;
    match manifest::runner(&manifest, &inside) {
        Err(problem) if problem == manifest::PROTECTED => return Err(problem),
        other => package.problem = other.err(),
    }
    let old = root.join(&folder);
    package.installed = old.is_dir().then(|| {
        let old = manifest::read(&old).ok();
        old.map(|old| old.version).unwrap_or_default()
    });
    package.name = Some(manifest.name)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| package.id.clone());
    package.version = manifest.version;
    package.author = manifest.author;
    Ok(package)
}

/// Not only for this system: the same file is good or bad everywhere.
fn is_good_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let is_device = ["con", "prn", "aux", "nul"]
        .iter()
        .any(|device| stem.eq_ignore_ascii_case(device))
        || (stem.len() == 4
            && stem.is_char_boundary(3)
            && ["com", "lpt"]
                .iter()
                .any(|device| stem[..3].eq_ignore_ascii_case(device))
            && stem.ends_with(|c: char| c.is_ascii_digit()));
    !is_device
        && !name.ends_with(['.', ' '])
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
}

/// Never over another file: two names can be the same one on Windows.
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

/// Removes what a program that was stopped left behind.
fn clean(root: &Path) {
    for item in fs::read_dir(root).into_iter().flatten().flatten() {
        let name = item.file_name();
        let name = name.to_string_lossy();
        let is_ours = name.starts_with(DRAFT) || name.starts_with(OLD);
        let age = item.metadata().and_then(|info| info.modified());
        let age = age.map(|time| SystemTime::now().duration_since(time).unwrap_or_default());
        if is_ours && age.is_ok_and(|age| age > FORGOTTEN) {
            let _ = fs::remove_dir_all(item.path());
        }
    }
}

/// The folder in a draft, for example `com.example.a.sdPlugin`. `is_own` has the names of plugins
/// that come with usrdeck.
pub(crate) fn check(
    root: &Path,
    draft: &str,
    is_own: impl Fn(&str) -> bool,
) -> Result<String, String> {
    let wrong = || format!("there is no unpacked plugin {draft:?}");
    let number = draft.strip_prefix(DRAFT).ok_or_else(wrong)?;
    if number.is_empty() || !number.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(wrong());
    }
    let mut items = fs::read_dir(root.join(draft)).map_err(|_| wrong())?;
    let (Some(Ok(item)), None) = (items.next(), items.next()) else {
        return Err(wrong());
    };
    let name = item.file_name().to_string_lossy().into_owned();
    let is_folder = item.file_type().is_ok_and(|kind| kind.is_dir());
    match kind_of(&name) {
        Some((id, PluginKind::Elgato)) if is_folder => {
            check_id(id)?;
            if TAKEN.contains(&id) || is_own(id) {
                return Err(format!("The name {id} is taken"));
            }
            Ok(name)
        }
        _ => Err(wrong()),
    }
}

/// Puts the plugin in its place. The old version does not run any more, and comes back if the new
/// one cannot be moved.
pub(crate) fn swap(root: &Path, draft: &str, folder: &str) -> Result<(), String> {
    let (draft, place) = (root.join(draft), root.join(folder));
    let wrong = |error: io::Error| format!("cannot install {folder}: {error}");
    let old = root.join(format!("{OLD}{}", random().map_err(wrong)?));
    let has_old = fs::symlink_metadata(&place).is_ok();
    if has_old {
        rename(&place, &old).map_err(wrong)?;
    }
    if let Err(error) = rename(&draft.join(folder), &place) {
        if has_old {
            let _ = rename(&old, &place);
        }
        return Err(wrong(error));
    }
    let _ = fs::remove_dir(draft);
    discard(&old);
    Ok(())
}

/// Deletes the folder of a plugin. Of a link only the link goes.
pub(crate) fn remove(root: &Path, id: &str) -> Result<(), String> {
    let folder = root.join(format!("{id}{FOLDER}"));
    let wrong = |error: io::Error| format!("cannot remove {}: {error}", folder.display());
    let old = root.join(format!("{OLD}{}", random().map_err(wrong)?));
    rename(&folder, &old).map_err(wrong)?;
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
