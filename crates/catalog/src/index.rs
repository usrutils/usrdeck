// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Reads the list of a collection. Everything in it can be hostile. docs/index.md in the
//! repository of the collection describes the format.

use std::collections::{BTreeMap, HashSet};

use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use usrdeck_core::catalog::{
    Category, Entry, EntryKind, Reason, Removed, Reviewed, SOURCE, Work, clean, is_newer,
};

use crate::net::host;

/// The newest format that this usrdeck knows.
const FORMAT: u64 = 1;
const MOST_ENTRIES: usize = 5000;
const MOST_NOTES: usize = 20;
const MOST_CATEGORIES: usize = 50;
/// Tags, platforms, permissions and so on.
const MOST_WORDS: usize = 50;
const MOST_WORKS: usize = 200;
const LARGEST_FILE: u64 = 1024 * 1024;
const LARGEST_PREVIEW: u64 = 512 * 1024;
const DEEPEST: usize = 16;

const NAME: usize = 60;
const SHORT: usize = 40;
const TEXT: usize = 300;
const LONG: usize = 500;

pub const HTML: &str = "index.html";
pub const CSS: &str = "style.css";
pub const JS: &str = "main.js";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    /// In the collection.
    pub path: String,
    /// In the folder of the plugin. Empty for a preview.
    pub name: String,
    pub size: u64,
    /// In small letters.
    pub sha256: String,
    pub is_executable: bool,
}

#[derive(Clone, Debug)]
pub struct Listed {
    pub entry: Entry,
    pub preview: Option<File>,
    /// Such as `moon.usrdeckweb`.
    pub folder: String,
    pub files: Vec<File>,
    /// Of all files.
    pub digest: String,
}

#[derive(Clone, Debug, Default)]
pub struct Index {
    pub homepage: Option<String>,
    pub commit: String,
    pub date: String,
    /// In front of every path.
    pub files: String,
    pub categories: Vec<Category>,
    pub entries: Vec<Listed>,
    pub removed: Vec<Removed>,
    pub notes: Vec<String>,
}

#[derive(Deserialize)]
struct RawIndex {
    commit: String,
    files: String,
    #[serde(default)]
    date: String,
    homepage: Option<String>,
    #[serde(default)]
    categories: Vec<Value>,
    plugins: Vec<Value>,
    #[serde(default)]
    removed: Vec<Value>,
}

#[derive(Deserialize)]
struct RawCategory {
    id: String,
    name: String,
}

#[derive(Deserialize)]
struct RawEntry {
    id: String,
    name: String,
    kind: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    category: String,
    #[serde(default)]
    usrdeck: String,
    license: Option<String>,
    #[serde(default)]
    artwork: Vec<RawWork>,
    #[serde(default)]
    parts: Vec<RawWork>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    platforms: Vec<String>,
    #[serde(default)]
    tested: Vec<String>,
    #[serde(default)]
    needs: Vec<String>,
    account: Option<String>,
    #[serde(default)]
    permissions: Vec<Reason>,
    #[serde(default)]
    hosts: Vec<Reason>,
    page: Option<String>,
    homepage: Option<String>,
    source: Option<String>,
    preview: Option<RawFile>,
    reviewed: Option<Reviewed>,
    problem: Option<RawProblem>,
    folder: Option<String>,
    base: Option<String>,
    #[serde(default)]
    files: Vec<RawFile>,
}

#[derive(Deserialize)]
struct RawWork {
    #[serde(default)]
    license: String,
    #[serde(default)]
    author: String,
    source: Option<String>,
    license_url: Option<String>,
    #[serde(default)]
    changed: bool,
    changes: Option<String>,
    #[serde(default)]
    noncommercial: bool,
    #[serde(default)]
    no_changes: bool,
    #[serde(default)]
    share_alike: bool,
}

#[derive(Deserialize)]
struct RawFile {
    path: String,
    size: u64,
    sha256: String,
    #[serde(default)]
    executable: bool,
}

#[derive(Deserialize)]
struct RawProblem {
    #[serde(default)]
    text: String,
}

fn link(address: Option<String>) -> Option<String> {
    let address = address?;
    let is_plain = address.bytes().all(|byte| byte.is_ascii_graphic());
    let has_host = address.strip_prefix("https://").is_some_and(|rest| {
        rest.starts_with(|first: char| first.is_ascii_alphanumeric())
            && !rest.split('/').next().unwrap_or_default().contains('@')
    });
    (is_plain && has_host && address.len() <= 1000).then_some(address)
}

fn words(words: Vec<String>, most: usize) -> Vec<String> {
    let mut words: Vec<String> = words
        .into_iter()
        .take(MOST_WORDS)
        .map(|word| clean(&word, most))
        .collect();
    words.retain(|word| !word.is_empty());
    words
}

fn works(works: Vec<RawWork>) -> Vec<Work> {
    let work = |work: RawWork| Work {
        license: clean(&work.license, NAME),
        author: clean(&work.author, NAME),
        source: link(work.source),
        license_url: link(work.license_url),
        changes: match work.changes.map(|changes| clean(&changes, TEXT)) {
            Some(changes) if !changes.is_empty() => Some(changes),
            _ => work.changed.then(|| "changed".into()),
        },
        noncommercial: work.noncommercial,
        no_changes: work.no_changes,
        share_alike: work.share_alike,
    };
    works.into_iter().take(MOST_WORKS).map(work).collect()
}

fn reasons(reasons: Vec<Reason>) -> Vec<Reason> {
    let reason = |reason: Reason| Reason {
        name: clean(&reason.name, TEXT),
        why: clean(&reason.why, TEXT),
    };
    reasons.into_iter().take(MOST_WORDS).map(reason).collect()
}

/// The user or what is played names the server.
fn hosts(all: Vec<Reason>) -> Vec<Reason> {
    let mut all = reasons(all);
    for host in all.iter_mut().filter(|host| host.name == "*") {
        host.name = "any server".into();
    }
    all
}

fn is_id(id: &str) -> bool {
    let is_fine = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
    (1..=64).contains(&id.len()) && id.bytes().all(is_fine) && !id.starts_with('-')
}

/// A path that means the same everywhere and never leaves its folder.
fn is_safe(path: &str) -> bool {
    let is_name = |name: &str| {
        let is_fine = |letter: char| letter.is_alphanumeric() || " _+@().,-".contains(letter);
        let stem = name.split('.').next().unwrap_or_default().trim();
        let stem = stem.to_ascii_lowercase();
        let is_device = ["con", "prn", "aux", "nul"].contains(&stem.as_str())
            || (stem.len() == 4
                && (stem.starts_with("com") || stem.starts_with("lpt"))
                && stem.ends_with(|last: char| last.is_ascii_digit()));
        !name.is_empty()
            && name.chars().all(is_fine)
            && !name.starts_with(' ')
            && !name.ends_with([' ', '.'])
            && !is_device
    };
    path.len() <= 400 && path.split('/').count() <= DEEPEST && path.split('/').all(is_name)
}

fn is_hash(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn file(raw: RawFile, base: &str, largest: u64) -> Result<File, String> {
    if !is_safe(&raw.path) {
        return Err("a file has a path that is not safe".into());
    }
    let name = raw.path.strip_prefix(base);
    let name = name.ok_or("a file is not in its folder")?.to_owned();
    if raw.size > largest {
        return Err("a file is too large".into());
    }
    if !is_hash(&raw.sha256) {
        return Err("a file has no checksum".into());
    }
    Ok(File {
        name,
        path: raw.path,
        size: raw.size,
        sha256: raw.sha256.to_ascii_lowercase(),
        is_executable: raw.executable,
    })
}

/// The most files and bytes.
fn limits(kind: EntryKind) -> (usize, u64) {
    match kind {
        EntryKind::Icons => (5000, 20 * 1024 * 1024),
        EntryKind::Custom => (300, 512 * 1024),
        _ => (300, 5 * 1024 * 1024),
    }
}

fn folder(raw: &mut RawEntry, kind: EntryKind) -> Result<(String, Vec<File>), String> {
    let (Some(folder), Some(base)) = (raw.folder.take(), raw.base.take()) else {
        return Err("it has no folder".into());
    };
    let expected = match kind {
        EntryKind::Native => format!("{}.usrdeck", raw.id),
        EntryKind::Html => format!("{}.usrdeckweb", raw.id),
        _ => folder.clone(),
    };
    let path = base.strip_suffix('/').unwrap_or_default();
    let last = path.rsplit('/').next().unwrap_or_default();
    if folder != expected || last != folder || !is_safe(path) {
        return Err("its folder has the wrong name".into());
    }
    let (most, mut left) = limits(kind);
    if raw.files.is_empty() || raw.files.len() > most {
        return Err("it has no files or too many".into());
    }
    let mut files = Vec::new();
    let mut names = HashSet::new();
    for one in std::mem::take(&mut raw.files) {
        let one = file(one, &base, LARGEST_FILE)?;
        left = left.checked_sub(one.size).ok_or("it is too large")?;
        // Some systems do not tell large letters from small ones.
        if !names.insert(one.name.to_lowercase()) {
            return Err("two of its files have the same name".into());
        }
        files.push(one);
    }
    if kind == EntryKind::Custom {
        let is_known = |file: &File| [HTML, CSS, JS].contains(&file.name.as_str());
        if !files.iter().any(is_known) {
            return Err("it has no code for Custom".into());
        }
    }
    Ok((folder, files))
}

fn digest(files: &[File]) -> String {
    let lines: BTreeMap<&str, (&str, bool)> = files
        .iter()
        .map(|file| (&*file.name, (&*file.sha256, file.is_executable)))
        .collect();
    let mut hash = Sha256::new();
    for (name, (sha256, is_executable)) in lines {
        hash.update(format!("{name}\n{sha256} {is_executable}\n"));
    }
    hex(&hash.finalize())
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Letters say how well a version was tested, not what is in it.
fn number(version: &str) -> &str {
    version.split('-').next().unwrap_or_default()
}

fn blocked(entry: &Entry) -> Option<String> {
    let own = usrdeck_core::version::version(env!("CARGO_PKG_VERSION"));
    let system = std::env::consts::OS;
    if let Some(problem) = &entry.problem {
        Some(format!("There is a problem with it: {problem}"))
    } else if entry.kind == EntryKind::Included {
        Some("It comes with usrdeck".into())
    } else if entry.kind.is_link() {
        Some("usrdeck does not load this. Its page says where to get it".into())
    } else if !entry.platforms.is_empty() && !entry.platforms.iter().any(|one| one == system) {
        Some("It does not work on this system".into())
    } else if is_newer(number(&entry.usrdeck), number(&own)) {
        Some(format!("It needs usrdeck {} or newer", entry.usrdeck))
    } else {
        None
    }
}

fn entry(value: Value) -> Result<Listed, String> {
    let mut raw: RawEntry =
        serde_json::from_value(value).map_err(|_| "something in it is missing or wrong")?;
    if !is_id(&raw.id) {
        return Err("its id is not a good one".into());
    }
    let mut kinds = EntryKind::ALL.into_iter();
    let kind = kinds.find(|kind| kind.id() == raw.kind);
    let kind = kind.ok_or("this usrdeck does not know its kind")?;
    let (folder, files) = match kind.is_link() || kind == EntryKind::Included {
        true => (String::new(), Vec::new()),
        false => folder(&mut raw, kind)?,
    };
    // A broken picture is no reason to hide the entry.
    let preview = raw.preview.and_then(|preview| {
        let mut preview = file(preview, "", LARGEST_PREVIEW).ok()?;
        preview.name.clear();
        Some(preview)
    });
    let name = clean(&raw.name, NAME);
    let mut entry = Entry {
        name: if name.is_empty() {
            raw.id.clone()
        } else {
            name
        },
        id: raw.id,
        kind,
        author: clean(&raw.author, NAME),
        version: clean(&raw.version, SHORT),
        description: clean(&raw.description, TEXT),
        category: clean(&raw.category, SHORT),
        license: raw.license.map(|license| clean(&license, NAME)),
        artwork: works(raw.artwork),
        parts: works(raw.parts),
        tags: words(raw.tags, SHORT),
        platforms: words(raw.platforms, SHORT),
        tested: words(raw.tested, SHORT),
        usrdeck: clean(&raw.usrdeck, SHORT),
        needs: words(raw.needs, NAME),
        account: raw.account.map(|account| clean(&account, TEXT)),
        permissions: reasons(raw.permissions),
        hosts: hosts(raw.hosts),
        page: link(raw.page),
        homepage: link(raw.homepage),
        source: link(raw.source),
        has_preview: preview.is_some(),
        files: files.len(),
        bytes: files.iter().map(|file| file.size).sum(),
        reviewed: raw.reviewed.map(|reviewed| Reviewed {
            version: clean(&reviewed.version, SHORT),
            date: clean(&reviewed.date, SHORT),
        }),
        problem: raw.problem.map(|problem| {
            let text = clean(&problem.text, TEXT);
            match text.as_str() {
                "" => "the collection does not say what it is".into(),
                _ => text,
            }
        }),
        blocked: None,
        installed: None,
    };
    entry.blocked = blocked(&entry);
    Ok(Listed {
        entry,
        preview,
        folder,
        digest: digest(&files),
        files,
    })
}

fn removed(value: Value) -> Option<Removed> {
    let raw: Removed = serde_json::from_value(value).ok()?;
    is_id(&raw.id).then(|| Removed {
        name: clean(&raw.name, NAME),
        versions: clean(&raw.versions, NAME),
        date: clean(&raw.date, SHORT),
        why: clean(&raw.why, SHORT),
        what: clean(&raw.what, LONG),
        todo: clean(&raw.todo, LONG),
        id: raw.id,
    })
}

/// `source` is the address that it came from.
pub fn read(value: Value, source: &str) -> Result<Index, String> {
    match value.get("format").and_then(Value::as_u64) {
        Some(FORMAT) => {}
        Some(format) if format > FORMAT => {
            return Err("the list needs a newer usrdeck".into());
        }
        _ => return Err("this is no list of plugins".into()),
    }
    let raw: RawIndex =
        serde_json::from_value(value).map_err(|_| "the list of plugins is damaged")?;
    let is_commit = matches!(raw.commit.len(), 40 | 64)
        && raw.commit.bytes().all(|byte| byte.is_ascii_hexdigit());
    // Without the commit in the address, the files could change after the list was made.
    let is_pinned = raw.files.ends_with('/')
        && raw.files.contains(&raw.commit)
        && host(&raw.files).is_some()
        && host(&raw.files) == host(source);
    if !is_commit || !is_pinned {
        return Err("the list of plugins does not say well where its files are".into());
    }
    if raw.plugins.len() > MOST_ENTRIES || raw.removed.len() > MOST_ENTRIES {
        return Err("the list of plugins is too long".into());
    }
    let mut index = Index {
        homepage: link(raw.homepage),
        commit: raw.commit,
        date: clean(&raw.date, SHORT),
        files: raw.files,
        removed: raw.removed.into_iter().filter_map(removed).collect(),
        ..Index::default()
    };
    for category in raw.categories.into_iter().take(MOST_CATEGORIES) {
        if let Ok(RawCategory { id, name }) = serde_json::from_value(category) {
            index.categories.push(Category {
                id: clean(&id, SHORT),
                name: clean(&name, NAME),
            });
        }
    }
    let is_custom = source != SOURCE;
    let mut ids = HashSet::new();
    let mut unread = 0;
    for value in raw.plugins {
        let name = value["name"].as_str().or(value["id"].as_str());
        let name = clean(name.unwrap_or("something"), NAME);
        let result = entry(value).and_then(|listed| {
            if is_custom && listed.entry.kind == EntryKind::Included {
                return Err("only the list of usrutils can say that it comes with usrdeck".into());
            }
            let is_first = ids.insert(listed.entry.id.clone());
            is_first
                .then_some(listed)
                .ok_or_else(|| "another one has its id".into())
        });
        match result {
            Ok(listed) => index.entries.push(listed),
            Err(problem) if index.notes.len() < MOST_NOTES => {
                index.notes.push(format!("{name} is left out: {problem}"));
            }
            Err(_) => unread += 1,
        }
    }
    if unread > 0 {
        index.notes.push(format!("{unread} more are left out"));
    }
    Ok(index)
}

#[cfg(test)]
#[path = "index_tests.rs"]
mod tests;
