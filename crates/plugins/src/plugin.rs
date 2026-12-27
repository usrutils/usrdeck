// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What all kinds of plugins have in common.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use serde_json::Value;
use usrdeck_core::ipc::PluginInfo;
use usrdeck_core::model::DeckInfo;
use usrdeck_core::provider::{FromProvider, Outbox, Provider, ToProvider};

use crate::elgato::server::Told;
use crate::log::Log;
use crate::program::Heard;

/// To the thread of a plugin.
pub enum Event {
    To(ToProvider),
    /// With the number of the run, so that nothing from an older one is mixed up with it.
    Heard(u64, Heard),
    /// From a WebSocket. The text tells which one.
    Socket(String, Told),
    /// The window of a settings page is gone.
    PageEnded(String),
    /// Whether the user has the settings of the plugin open.
    Looked(bool),
    OpenPage {
        item: String,
        action: String,
        settings: Value,
    },
    Deck(Option<DeckInfo>),
    Stop,
}

/// Plugins are listed by other threads while they run.
#[derive(Clone)]
pub struct Shared {
    pub id: String,
    info: Arc<Mutex<PluginInfo>>,
    pub log: Log,
    outbox: Outbox,
}

impl Shared {
    pub fn new(info: PluginInfo, outbox: Outbox) -> Self {
        Self {
            id: info.id.clone(),
            log: Log::new(&info.id),
            info: Arc::new(Mutex::new(info)),
            outbox,
        }
    }

    fn lock(&self) -> MutexGuard<'_, PluginInfo> {
        self.info.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn info(&self) -> PluginInfo {
        self.lock().clone()
    }

    fn change(&self, change: impl FnOnce(&mut PluginInfo)) {
        let is_new = {
            let mut info = self.lock();
            let old = (info.running, info.problem.clone());
            change(&mut info);
            old != (info.running, info.problem.clone())
        };
        if is_new {
            self.send(FromProvider::Listed);
        }
    }

    pub fn set_running(&self, running: bool) {
        self.change(|info| info.running = running);
    }

    pub fn set_problem(&self, problem: Option<String>) {
        if let Some(problem) = &problem {
            self.log.add(&format!("usrdeck: {problem}"));
        }
        self.change(|info| info.problem = problem);
    }

    /// It does not run any more. In one step, so that nobody sees an older problem with it.
    pub fn set_broken(&self, problem: &str) {
        self.log.add(&format!("usrdeck: {problem}"));
        self.change(|info| {
            info.running = false;
            info.problem = Some(problem.into());
        });
    }

    pub fn send(&self, message: FromProvider) {
        // Nobody listens any more when usrdeckd stops.
        let _ = self.outbox.send((self.id.clone(), message));
    }
}

/// The daemon's end of a plugin.
pub struct Handle {
    id: String,
    events: Sender<Event>,
    thread: Option<JoinHandle<()>>,
}

impl Handle {
    pub fn new(id: String, events: Sender<Event>, thread: JoinHandle<()>) -> Self {
        Self {
            id,
            events,
            thread: Some(thread),
        }
    }
}

impl Provider for Handle {
    fn name(&self) -> &str {
        &self.id
    }

    fn handle(&mut self, message: ToProvider) {
        let _ = self.events.send(Event::To(message));
    }

    fn stop(&mut self) {
        let _ = self.events.send(Event::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A file of a plugin. None if it is missing or outside of its folder.
pub fn inside(folder: &Path, name: &str) -> Option<PathBuf> {
    let folder = folder.canonicalize().ok()?;
    let path = folder
        .join(name.trim_start_matches('/'))
        .canonicalize()
        .ok()?;
    path.starts_with(&folder).then_some(path)
}

/// An installed program.
pub fn installed(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|folder| folder.join(name))
        .find(|path| is_program(path))
}

pub fn is_program(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|info| info.is_file() && info.permissions().mode() & 0o111 != 0)
}

/// The helper with the browser engine. `USRDECK_WEB` names another one.
pub fn web_helper() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("USRDECK_WEB").filter(|path| !path.is_empty()) {
        return Ok(path.into());
    }
    let beside = std::env::current_exe()
        .ok()
        .map(|own| own.with_file_name("usrdeck-web"));
    beside
        .filter(|path| is_program(path))
        .or_else(|| installed("usrdeck-web"))
        .ok_or_else(|| "usrdeck-web is not installed. HTML pages need it".into())
}
