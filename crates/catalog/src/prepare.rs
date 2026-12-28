// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The first step of an installation: everything is loaded and checked, and lies where usrdeck does
//! not look for plugins. The user gets a question about exactly these files.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use usrdeck_core::catalog::{
    Asked, AskedHost, Entry, EntryKind, InstallFrom, Installed, Question, Replaced, Warning, clean,
    is_newer,
};
use usrdeck_core::grant::{Permission, WANTS, hash_files};
use usrdeck_core::ipc::PluginKind;
use usrdeck_pictures::packs;
use usrdeck_plugins::package::{self, Draft, Package};

use crate::index::hex;
use crate::{CSS, Fetched, HTML, JS, Origin, Shop};

/// Longer texts of a file are cut.
const TEXT: usize = 300;
const NAME: usize = 60;

/// Something that waits for the answer of the user. Dropping it deletes its files.
pub struct Prepared {
    pub question: Question,
    what: What,
    origin: Option<Origin>,
}

enum What {
    /// With the hash of its folder.
    Plugin(Box<Package>, String),
    Icons(Box<packs::Ready>),
    /// The settings of the new item.
    Code(Value),
}

/// What the user said yes to, for the one who installs it.
pub enum Approved {
    /// For the plugin host. Call `Shop::installed` after that.
    Plugin(Box<Package>, Order),
    /// The rest can take some seconds.
    Icons(Box<packs::Ready>, Order),
    Code(Installed),
}

/// What to say and to remember after an installation.
pub struct Order {
    pub installed: Installed,
    origin: Option<Origin>,
}

fn kind_of(kind: PluginKind) -> EntryKind {
    match kind {
        PluginKind::Web => EntryKind::Html,
        PluginKind::Elgato => EntryKind::OtherApp,
        PluginKind::Native | PluginKind::BuiltIn => EntryKind::Native,
    }
}

/// Such as `python3`, if it is a plain name that is nowhere to be found.
fn missing<'a>(needs: impl IntoIterator<Item = &'a String>) -> Option<String> {
    let is_program = |name: &&String| {
        let is_fine = |letter: char| letter.is_ascii_alphanumeric() || "-_.+".contains(letter);
        name.chars().all(is_fine)
    };
    let places = std::env::var_os("PATH").unwrap_or_default();
    let is_here = |name: &String| {
        let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        std::env::split_paths(&places).any(|place| place.join(&file).is_file())
    };
    let missing: Vec<&str> = needs
        .into_iter()
        .filter(is_program)
        .filter(|name| !is_here(name))
        .map(String::as_str)
        .collect();
    (!missing.is_empty()).then(|| format!("It needs {}, which was not found", missing.join(", ")))
}

/// What the author says about each of them, and what the version that is here did not ask for.
fn asked(wants: &[Permission], entry: Option<&Entry>, old: Option<&[String]>) -> Vec<Asked> {
    let ask = |permission: &Permission| {
        let name = permission.to_string();
        let mut reasons = entry.into_iter().flat_map(|entry| &entry.permissions);
        let reason = reasons.find(|reason| reason.name == name);
        Asked {
            permission: permission.clone(),
            why: reason.map(|reason| reason.why.clone()).unwrap_or_default(),
            is_new: old.is_some_and(|old| !old.contains(&name)),
        }
    };
    wants.iter().map(ask).collect()
}

/// A version of the same author from the same list that wants nothing more or less.
fn is_plain_update(old: &Origin, new: &Origin) -> bool {
    let all = |names: &[String]| names.iter().cloned().collect::<BTreeSet<_>>();
    old.kind == new.kind
        && old.source == new.source
        && old.author == new.author
        && old.license == new.license
        && all(&old.permissions) == all(&new.permissions)
        && all(&old.hosts) == all(&new.hosts)
}

/// Whether an update can do without `trust`. A program can do everything, and the account of its author
/// can be taken over, so a person has to have read exactly this version. Another source can write into
/// its list what it wants.
fn is_trusted(question: &Question, old: &Origin, new: &Origin) -> bool {
    let is_custom = |warning: &Warning| matches!(warning, Warning::OtherSource { .. });
    let is_read = || {
        let version = question.reviewed.as_ref().map(|reviewed| &reviewed.version);
        version == Some(&question.version) && !question.warnings.iter().any(is_custom)
    };
    is_plain_update(old, new)
        && !question.warnings.contains(&Warning::Changed)
        && (!question.kind.is_program() || is_read())
}

/// Settings of `web/custom` from the files of an entry.
fn code(fetched: &Fetched, wants: &[Permission]) -> Result<Value, String> {
    let text = |name: &str| {
        let mut files = fetched.files.iter();
        let file = files.find(|file| file.name == name);
        let bytes = file.map(|file| file.bytes.clone()).unwrap_or_default();
        String::from_utf8(bytes).map_err(|_| format!("{name} is no text"))
    };
    let mut code = json!({ "html": text(HTML)?, "css": text(CSS)?, "js": text(JS)? });
    code[WANTS] = json!(wants);
    Ok(code)
}

/// Of all files with their paths. Some plugins have hundreds of megabytes, so nothing is kept in
/// memory.
fn hash_of(package: &Package) -> Result<String, String> {
    let mut files = Vec::new();
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    let result = list(&package.folder(), &mut files).and_then(|()| {
        files.sort();
        for path in &files {
            let name = path.as_os_str().as_encoded_bytes();
            let mut file = File::open(path)?;
            hash.update((name.len() as u64).to_le_bytes());
            hash.update(name);
            hash.update(file.metadata()?.len().to_le_bytes());
            loop {
                let count = file.read(&mut buffer)?;
                if count == 0 {
                    break;
                }
                hash.update(&buffer[..count]);
            }
        }
        Ok(())
    });
    result.map_err(|error| format!("cannot read the files of the plugin: {error}"))?;
    Ok(hex(&hash.finalize()))
}

fn list(folder: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in folder.read_dir()? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            list(&entry.path(), files)?;
        } else if kind.is_file() {
            files.push(entry.path());
        } else {
            return Err(std::io::Error::other("there is a link in it"));
        }
    }
    Ok(())
}

impl Shop {
    /// Makes requests if it is not from a file. See `Shop::fetch` for `progress`.
    pub fn prepare(
        &self,
        from: &InstallFrom,
        progress: &dyn Fn(u64, u64) -> bool,
    ) -> Result<Prepared, String> {
        match from {
            InstallFrom::Catalog(id) => self.prepare_entry(self.fetch(id, progress)?),
            InstallFrom::File(path) => self.prepare_file(Path::new(path)),
        }
    }

    fn prepare_file(&self, path: &Path) -> Result<Prepared, String> {
        if !path.is_absolute() {
            return Err("it has to be the whole path of the file".into());
        }
        let package = package::read(&self.paths.data, path)?;
        let mut warnings = vec![Warning::File];
        let kind = kind_of(package.kind);
        if kind.is_program() {
            warnings.insert(0, Warning::Program);
        }
        let old = package.installed.as_ref();
        let old_wants: Option<Vec<String>> =
            old.map(|old| old.wants.iter().map(ToString::to_string).collect());
        let question = Question {
            ticket: String::new(),
            id: package.id.clone(),
            name: clean(&package.name, NAME),
            kind,
            author: clean(&package.author, NAME),
            version: clean(&package.version, NAME),
            description: clean(&package.description, TEXT),
            license: None,
            artwork: Vec::new(),
            parts: Vec::new(),
            permissions: asked(&package.wants, None, old_wants.as_deref()),
            hosts: Vec::new(),
            needs: Vec::new(),
            account: None,
            page: None,
            reviewed: None,
            files: package.files,
            bytes: package.bytes,
            source: path.display().to_string(),
            commit: None,
            replaces: None,
            warnings,
            needs_trust: kind.is_program(),
            problem: package.problem.clone(),
        };
        let hash = hash_of(&package)?;
        let mut prepared = Prepared {
            question,
            what: What::Plugin(Box::new(package), hash),
            origin: None,
        };
        self.compare(&mut prepared);
        Ok(prepared)
    }

    fn prepare_entry(&self, mut fetched: Fetched) -> Result<Prepared, String> {
        let entry = fetched.entry.clone();
        let named = entry.permissions.iter();
        let mut wants: Vec<Permission> = named.filter_map(|one| one.name.parse().ok()).collect();
        let mut problem = missing(&entry.needs);
        let mut local = entry.id.clone();
        let what = match entry.kind {
            EntryKind::Custom => What::Code(code(&fetched, &wants)?),
            EntryKind::Icons => {
                let files = std::mem::take(&mut fetched.files).into_iter();
                let files: BTreeMap<_, _> = files.map(|file| (file.name, file.bytes)).collect();
                let ready = packs::from_memory(files, &entry.name)?;
                local = ready.family();
                What::Icons(Box::new(ready))
            }
            EntryKind::Native | EntryKind::Html => {
                let mut draft = Draft::in_data(&self.paths.data)?;
                for file in &fetched.files {
                    draft.add(&file.name, &file.bytes, file.is_executable)?;
                }
                let package = draft.finish(&fetched.folder)?;
                if package.id != entry.id || kind_of(package.kind) != entry.kind {
                    return Err("the files are not what the list says".into());
                }
                // What the files say counts, because the daemon goes by them.
                wants.clone_from(&package.wants);
                problem = package.problem.clone().or(problem);
                let hash = hash_of(&package)?;
                What::Plugin(Box::new(package), hash)
            }
            EntryKind::Compiled | EntryKind::OtherApp | EntryKind::Included => {
                return Err("there is nothing to install".into());
            }
        };
        let origin = Origin {
            kind: entry.kind,
            local,
            name: entry.name.clone(),
            version: entry.version.clone(),
            author: entry.author.clone(),
            license: entry.license.clone(),
            source: fetched.source.clone(),
            commit: fetched.commit.clone(),
            digest: fetched.digest.clone(),
            permissions: wants.iter().map(ToString::to_string).collect(),
            hosts: entry.hosts.iter().map(|host| host.name.clone()).collect(),
            hash: String::new(),
        };
        let old = self.origin(&entry.id);
        let old_names = |list: fn(&Origin) -> &Vec<String>| old.as_ref().map(list);
        let old_wants = old_names(|old| &old.permissions);
        let old_hosts = old_names(|old| &old.hosts);
        let hosts = entry.hosts.iter().map(|host| AskedHost {
            name: host.name.clone(),
            why: host.why.clone(),
            is_new: old_hosts.is_some_and(|old| !old.contains(&host.name)),
        });

        let mut warnings = Vec::new();
        if entry.kind.is_program() {
            warnings.push(Warning::Program);
        }
        if fetched.is_custom {
            let source = fetched.source.clone();
            warnings.push(Warning::OtherSource { source });
        } else if entry.reviewed.as_ref().map(|one| &one.version) != Some(&entry.version) {
            warnings.push(Warning::NotReviewed);
        }
        let system = std::env::consts::OS;
        if !entry.platforms.is_empty() && !entry.tested.iter().any(|one| one == system) {
            warnings.push(Warning::NotTested);
        }
        let question = Question {
            ticket: String::new(),
            permissions: asked(&wants, Some(&entry), old_wants.map(Vec::as_slice)),
            hosts: hosts.collect(),
            id: entry.id,
            name: entry.name,
            kind: entry.kind,
            author: entry.author,
            version: entry.version,
            description: entry.description,
            license: entry.license,
            artwork: entry.artwork,
            parts: entry.parts,
            needs: entry.needs,
            account: entry.account,
            page: entry.page,
            reviewed: entry.reviewed,
            files: entry.files,
            bytes: entry.bytes,
            source: fetched.source,
            commit: Some(fetched.commit),
            replaces: None,
            warnings,
            needs_trust: entry.kind.is_program() || fetched.is_custom,
            problem,
        };
        let mut prepared = Prepared {
            question,
            what,
            origin: Some(origin),
        };
        self.compare(&mut prepared);
        Ok(prepared)
    }

    /// With what is installed now.
    fn compare(&self, prepared: &mut Prepared) {
        let question = &mut prepared.question;
        let there = match &prepared.what {
            What::Plugin(package, _) => {
                let old = package.installed.as_ref();
                old.map(|old| (old.version.clone(), old.author.clone()))
            }
            // A pack does not say its version.
            What::Icons(ready) => ready.replaces().map(|pack| (String::new(), pack.author)),
            What::Code(_) => None,
        };
        let new = prepared.origin.as_ref();
        let old = self.origin(&question.id).filter(|old| {
            let local = new.map_or(&question.id, |new| &new.local);
            old.local == *local
                && (old.kind == EntryKind::Icons) == (question.kind == EntryKind::Icons)
        });
        let Some((version, author)) = there else {
            // What was asked for before is gone, so everything is new.
            for permission in &mut question.permissions {
                permission.is_new = false;
            }
            for host in &mut question.hosts {
                host.is_new = false;
            }
            return;
        };
        let version = match (&old, version.as_str()) {
            (Some(old), "") => old.version.clone(),
            _ => clean(&version, NAME),
        };
        // The list has the name of an account, and the files can have another one.
        let author = old
            .as_ref()
            .map_or_else(|| clean(&author, NAME), |old| old.author.clone());
        let is_same_list = old
            .as_ref()
            .zip(new)
            .is_some_and(|(old, new)| old.source == new.source);
        if !is_same_list && new.is_some() {
            question.warnings.push(Warning::OtherOrigin);
        }
        if !author.is_empty() && author != question.author {
            let old = author.clone();
            question.warnings.push(Warning::OtherAuthor { old });
        }
        if let (Some(old), What::Plugin(package, _)) = (&old, &prepared.what) {
            let place = self.paths.data.join("plugins").join(package.folder_name());
            let hash = hash_files(&package.id, &place).ok();
            if !old.hash.is_empty() && hash.as_ref() != Some(&old.hash) {
                question.warnings.push(Warning::Changed);
            }
        }
        if is_newer(&version, &question.version) {
            let installed = version.clone();
            question.warnings.push(Warning::Older { installed });
        }
        if let (Some(old), Some(new)) = (&old, new)
            && is_trusted(question, old, new)
        {
            question.needs_trust = false;
        }
        question.replaces = Some(Replaced {
            version,
            author,
            license: old.and_then(|old| old.license),
        });
    }

    /// After an installation: remembers where it came from. Notes say what did not work.
    pub fn installed(&self, mut order: Order) -> Installed {
        let id = order.installed.id.clone();
        let result = match order.origin {
            Some(mut origin) => {
                let ending = match origin.kind {
                    EntryKind::Native => ".usrdeck",
                    EntryKind::Html => ".usrdeckweb",
                    _ => "",
                };
                if !ending.is_empty() {
                    let place = self
                        .paths
                        .data
                        .join("plugins")
                        .join(format!("{id}{ending}"));
                    origin.hash = hash_files(&origin.local, &place).unwrap_or_default();
                }
                self.remember(&id, origin)
            }
            None => self.forget(&id),
        };
        if let Err(problem) = result {
            order.installed.notes.push(problem);
        }
        order.installed
    }
}

impl Prepared {
    /// The user said yes. Fails when somebody changed the files since the question.
    pub fn approve(self, trust: bool) -> Result<Approved, String> {
        if self.question.needs_trust && !trust {
            return Err("the user has to say first that the author is trusted".into());
        }
        let notes = self.question.problem.iter().cloned().collect();
        let mut installed = Installed {
            id: self.question.id,
            name: self.question.name,
            version: self.question.version,
            kind: self.question.kind,
            code: None,
            notes,
        };
        let origin = self.origin;
        Ok(match self.what {
            What::Plugin(package, hash) => {
                if hash_of(&package)? != hash {
                    return Err("the files have changed since the question".into());
                }
                Approved::Plugin(package, Order { installed, origin })
            }
            What::Icons(ready) => Approved::Icons(ready, Order { installed, origin }),
            What::Code(code) => {
                installed.code = Some(code);
                Approved::Code(installed)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use usrdeck_core::catalog::Reviewed;

    use super::*;
    use crate::tests::question_and_origin;

    #[test]
    fn a_program_needs_trust_again_until_somebody_has_read_this_version() {
        let (mut question, old) = question_and_origin();
        let mut new = old.clone();
        new.version = "1.1".into();
        question.version = "1.1".into();
        question.warnings.clear();
        assert!(is_trusted(&question, &old, &new));

        question.kind = EntryKind::Native;
        assert!(!is_trusted(&question, &old, &new));
        let read = |version: &str| {
            let (version, date) = (version.into(), "2026-12-28".into());
            Some(Reviewed { version, date })
        };
        question.reviewed = read("1.0");
        assert!(!is_trusted(&question, &old, &new));
        question.reviewed = read("1.1");
        assert!(is_trusted(&question, &old, &new));

        // Another source says so about itself.
        let source = "https://plugins.example/index.json".into();
        question.warnings = vec![Warning::OtherSource { source }];
        assert!(!is_trusted(&question, &old, &new));
        question.warnings = vec![Warning::Changed];
        assert!(!is_trusted(&question, &old, &new));
        question.warnings.clear();
        new.permissions.push("commands".into());
        assert!(!is_trusted(&question, &old, &new));
    }
}
