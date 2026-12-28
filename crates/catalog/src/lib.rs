// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The plugin browser of the daemon: loads the list of a collection, its pictures and its files,
//! and remembers what came from there.
//!
//! Every function that can make a request says so. While the browser is off, they all fail before
//! that. What they return was checked against the list, and nothing in here runs a file or puts it
//! where usrdeck looks for plugins.

mod index;
mod net;
mod origins;
mod prepare;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use usrdeck_core::catalog::{Browser, Catalog, Entry, IS_OFF, SOURCE, Update};
use usrdeck_core::file::Problem as FileProblem;
use usrdeck_core::file::kinds::{BROWSER, PLUGIN_LIST};

pub use crate::index::{CSS, HTML, JS};
use crate::index::{Index, Listed, hex};
use crate::net::{Net, Problem, host, join};
use crate::origins::Origins;
pub use crate::origins::{Here, Origin};
pub use crate::prepare::{Approved, Order, Prepared};

const LARGEST_LIST: u64 = 8 * 1024 * 1024;
/// A list that is not older is used again.
const FRESH: Duration = Duration::from_secs(10 * 60);
/// All files of an entry.
const PATIENCE: Duration = Duration::from_secs(10 * 60);
const MOST_PICTURES: usize = 200;

/// `plugin-browser.json`
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    enabled: bool,
    /// None: `SOURCE`.
    source: Option<String>,
}

impl Settings {
    fn source(&self) -> &str {
        self.source.as_deref().unwrap_or(SOURCE)
    }
}

/// `plugin-list.json`
#[derive(Serialize, Deserialize)]
struct Saved {
    source: String,
    loaded: i64,
    index: Value,
}

struct Loaded {
    source: String,
    index: Index,
    /// In seconds since 1970.
    at: i64,
    /// None: it is from the file.
    when: Option<Instant>,
}

struct State {
    settings: Settings,
    /// Goes up with every change of the settings, which ends everything that is loading.
    round: u64,
    list: Option<Arc<Loaded>>,
    /// As PNG, by checksum.
    pictures: HashMap<String, Arc<Vec<u8>>>,
    origins: Origins,
}

pub struct Paths {
    /// In the config folder. The others are in the state folder.
    pub settings: PathBuf,
    pub origins: PathBuf,
    /// The folder with the one of all plugins.
    pub data: PathBuf,
    pub list: PathBuf,
}

pub struct Shop {
    paths: Paths,
    net: Net,
    state: Mutex<State>,
    /// Held while a list is loading, so that nobody loads it twice.
    loading: Mutex<()>,
}

/// The files of an entry, all with the right checksum.
#[derive(Clone, Debug)]
pub struct Fetched {
    pub entry: Entry,
    pub source: String,
    pub is_custom: bool,
    pub commit: String,
    /// The name of the folder of the plugin.
    pub folder: String,
    pub digest: String,
    pub files: Vec<FetchedFile>,
}

#[derive(Clone, Debug)]
pub struct FetchedFile {
    /// In the folder, with `/`.
    pub name: String,
    pub bytes: Vec<u8>,
    pub is_executable: bool,
}

/// What a load belongs to.
struct Job {
    round: u64,
    source: String,
    is_custom: bool,
}

fn now() -> i64 {
    let time = SystemTime::now().duration_since(UNIX_EPOCH);
    time.map_or(0, |time| time.as_secs() as i64)
}

fn check_source(address: &str) -> Result<(), String> {
    if host(address).is_none() || !address.ends_with(".json") {
        return Err(
            "the source has to be the address of a list, such as https://example.org/index.json"
                .into(),
        );
    }
    Ok(())
}

impl Shop {
    /// Makes no request. Without a file that can be read, the browser is off.
    pub fn open(paths: Paths) -> Self {
        let settings = match BROWSER.load::<Settings>(&paths.settings) {
            Ok(settings) => settings,
            Err(problem) => {
                if problem != FileProblem::Missing {
                    eprintln!("usrdeckd: {}: {problem}", paths.settings.display());
                }
                Settings::default()
            }
        };
        let is_good = settings
            .source
            .as_ref()
            .is_none_or(|source| check_source(source).is_ok());
        let settings = if is_good {
            settings
        } else {
            eprintln!(
                "usrdeckd: {}: the source is not usable, so the plugin browser is off",
                paths.settings.display()
            );
            Settings::default()
        };
        let origins = Origins::load(&paths.origins);
        Self {
            net: Net::default(),
            state: Mutex::new(State {
                settings,
                round: 0,
                list: None,
                pictures: HashMap::new(),
                origins,
            }),
            loading: Mutex::new(()),
            paths,
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn browser(&self) -> Browser {
        let settings = &self.state().settings;
        Browser {
            enabled: settings.enabled,
            source: settings.source().into(),
            is_custom: settings.source.is_some(),
        }
    }

    pub fn set_enabled(&self, enabled: bool) -> Result<(), String> {
        self.change(|settings| settings.enabled = enabled)
    }

    /// None: the usual one.
    pub fn set_source(&self, address: Option<String>) -> Result<(), String> {
        if let Some(address) = &address {
            check_source(address)?;
        }
        let address = address.filter(|address| address != SOURCE);
        self.change(|settings| settings.source = address)
    }

    fn change(&self, change: impl FnOnce(&mut Settings)) -> Result<(), String> {
        let mut state = self.state();
        let mut settings = state.settings.clone();
        change(&mut settings);
        if settings == state.settings {
            return Ok(());
        }
        let path = &self.paths.settings;
        BROWSER
            .save(path, &settings)
            .map_err(|error| format!("cannot save {}: {error}", path.display()))?;
        if settings.source != state.settings.source {
            state.list = None;
            state.pictures.clear();
        }
        state.settings = settings;
        state.round += 1;
        Ok(())
    }

    fn job(&self) -> Result<Job, String> {
        let state = self.state();
        if !state.settings.enabled {
            return Err(IS_OFF.into());
        }
        Ok(Job {
            round: state.round,
            source: state.settings.source().into(),
            is_custom: state.settings.source.is_some(),
        })
    }

    fn get(
        &self,
        job: &Job,
        address: &str,
        most: u64,
        goes_on: &dyn Fn(u64) -> bool,
    ) -> Result<Vec<u8>, Problem> {
        let goes_on = |count| self.state().round == job.round && goes_on(count);
        self.net.get(address, job.is_custom, most, &goes_on)
    }

    /// The list, and why it is not a new one. Can make a request.
    fn list(&self, job: &Job, refresh: bool) -> Result<(Arc<Loaded>, Option<String>), String> {
        let asked = Instant::now();
        let _one = self.loading.lock().unwrap_or_else(PoisonError::into_inner);
        let old = self.state().list.clone();
        let old = old.filter(|list| list.source == job.source);
        if let Some(list) = &old
            && let Some(when) = list.when
            // Also when somebody else loaded it while this one was waiting.
            && (when >= asked || (!refresh && when.elapsed() < FRESH))
        {
            return Ok((list.clone(), None));
        }
        let problem = match self.load(job) {
            Ok(list) => return Ok((list, None)),
            Err(problem @ Problem::Offline(_)) => problem.to_string(),
            Err(problem) => return Err(problem.to_string()),
        };
        let old = old.or_else(|| self.saved(&job.source));
        let list = old.ok_or_else(|| problem.clone())?;
        self.keep(job, &list);
        Ok((list, Some(problem)))
    }

    fn load(&self, job: &Job) -> Result<Arc<Loaded>, Problem> {
        let bytes = self.get(job, &job.source, LARGEST_LIST, &|_| true)?;
        let value: Value = serde_json::from_slice(&bytes)
            .map_err(|_| Problem::Refused("this is no list of plugins".into()))?;
        let index = index::read(value.clone(), &job.source).map_err(Problem::Refused)?;
        let list = Arc::new(Loaded {
            source: job.source.clone(),
            index,
            at: now(),
            when: Some(Instant::now()),
        });
        let saved = Saved {
            source: job.source.clone(),
            loaded: list.at,
            index: value,
        };
        if let Err(error) = PLUGIN_LIST.save(&self.paths.list, &saved) {
            eprintln!("usrdeckd: cannot save the list of plugins: {error}");
        }
        self.keep(job, &list);
        Ok(list)
    }

    fn keep(&self, job: &Job, list: &Arc<Loaded>) {
        let mut state = self.state();
        if state.round == job.round {
            state.list = Some(list.clone());
        }
    }

    fn saved(&self, source: &str) -> Option<Arc<Loaded>> {
        let saved: Saved = PLUGIN_LIST.load(&self.paths.list).ok()?;
        if saved.source != source {
            return None;
        }
        Some(Arc::new(Loaded {
            index: index::read(saved.index, source).ok()?,
            source: saved.source,
            at: saved.loaded,
            when: None,
        }))
    }

    /// Can make a request.
    pub fn catalog(&self, refresh: bool, here: &Here) -> Result<Catalog, String> {
        let job = self.job()?;
        let (list, offline) = self.list(&job, refresh)?;
        let origins = self.state().origins.clone();
        let index = &list.index;
        let entries = index.entries.iter().map(|listed| {
            let mut entry = listed.entry.clone();
            let origin = origins.get(&entry.id);
            let origin = origin.filter(|origin| origin.source == job.source && here.has(origin));
            entry.installed = origin.map(|origin| origin.version.clone());
            entry
        });
        Ok(Catalog {
            entries: entries.collect(),
            source: job.source,
            is_custom: job.is_custom,
            homepage: index.homepage.clone(),
            commit: index.commit.clone(),
            date: index.date.clone(),
            loaded: list.at,
            offline,
            categories: index.categories.clone(),
            removed: index.removed.clone(),
            notes: index.notes.clone(),
        })
    }

    fn listed(&self, job: &Job, id: &str) -> Result<(Arc<Loaded>, Listed), String> {
        let (list, _) = self.list(job, false)?;
        let mut entries = list.index.entries.iter();
        let listed = entries.find(|listed| listed.entry.id == id).cloned();
        let listed = listed.ok_or_else(|| {
            let id = usrdeck_core::catalog::clean(id, 100);
            format!("there is no {id} in the list")
        })?;
        Ok((list, listed))
    }

    /// The picture of an entry as PNG. Can make a request.
    pub fn preview(&self, id: &str) -> Result<Arc<Vec<u8>>, String> {
        let job = self.job()?;
        let (list, listed) = self.listed(&job, id)?;
        let file = listed.preview.ok_or("it has no picture")?;
        if let Some(png) = self.state().pictures.get(&file.sha256) {
            return Ok(png.clone());
        }
        let bytes = self
            .file(&job, &list.index, &file, &|_| true)
            .map_err(|problem| problem.to_string())?;
        let png = usrdeck_pictures::preview(&bytes)
            .map_err(|problem| format!("cannot use its picture: {problem}"))?;
        let png = Arc::new(png);
        let mut state = self.state();
        if state.round == job.round {
            if state.pictures.len() >= MOST_PICTURES {
                state.pictures.clear();
            }
            state.pictures.insert(file.sha256, png.clone());
        }
        Ok(png)
    }

    fn file(
        &self,
        job: &Job,
        index: &Index,
        file: &index::File,
        goes_on: &dyn Fn(u64) -> bool,
    ) -> Result<Vec<u8>, Problem> {
        let address = join(&index.files, &file.path);
        let bytes = self.get(job, &address, file.size, goes_on)?;
        let is_right = bytes.len() as u64 == file.size;
        if !is_right || hex(&Sha256::digest(&bytes)) != file.sha256 {
            return Err(Problem::Refused(format!(
                "{} is not the file that is in the list, so nothing was installed",
                file.path
            )));
        }
        Ok(bytes)
    }

    /// Loads all files of an entry and compares them with the list. Makes requests. `progress`
    /// hears how many bytes are there, and says whether somebody still wants it.
    pub fn fetch(&self, id: &str, progress: &dyn Fn(u64, u64) -> bool) -> Result<Fetched, String> {
        let job = self.job()?;
        let (list, listed) = self.listed(&job, id)?;
        if let Some(reason) = &listed.entry.blocked {
            return Err(format!(
                "{} cannot be installed. {reason}",
                listed.entry.name
            ));
        }
        let total = listed.entry.bytes;
        let start = Instant::now();
        let mut done = 0;
        let mut files = Vec::new();
        for file in &listed.files {
            let goes_on = |count| start.elapsed() < PATIENCE && progress(done + count, total);
            let bytes = self
                .file(&job, &list.index, file, &goes_on)
                .map_err(|problem| problem.to_string())?;
            done += file.size;
            files.push(FetchedFile {
                name: file.name.clone(),
                bytes,
                is_executable: file.is_executable,
            });
        }
        Ok(Fetched {
            entry: listed.entry,
            source: job.source,
            is_custom: job.is_custom,
            commit: list.index.commit.clone(),
            folder: listed.folder,
            digest: listed.digest,
            files,
        })
    }

    /// Everything that came from a list and is still here. Can make a request.
    pub fn updates(&self, refresh: bool, here: &Here) -> Result<Vec<Update>, String> {
        let job = self.job()?;
        let origins = self.state().origins.clone();
        if !origins.iter().any(|(_, origin)| here.has(origin)) {
            return Ok(Vec::new());
        }
        let (list, _) = self.list(&job, refresh)?;
        Ok(origins.updates(&job.source, &list.index, here))
    }

    /// Where something came from, by the id of its entry. Makes no request.
    pub fn origin(&self, id: &str) -> Option<Origin> {
        self.state().origins.get(id).cloned()
    }

    pub fn remember(&self, id: &str, origin: Origin) -> Result<(), String> {
        let mut state = self.state();
        state.origins.add(id, origin);
        state.origins.save(&self.paths.origins)
    }

    /// It was installed from elsewhere or removed.
    pub fn forget(&self, id: &str) -> Result<(), String> {
        let mut state = self.state();
        if state.origins.remove(id) {
            state.origins.save(&self.paths.origins)?;
        }
        Ok(())
    }
}
