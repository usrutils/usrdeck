// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Runs plugins: native ones, plugins in the format of Elgato, and HTML widgets.
//!
//! The daemon starts a [`Host`], takes a provider for each plugin and talks to it like to the
//! built-in actions. The programs start when one of their actions is shown.

mod elgato;
mod folder;
mod limits;
mod log;
mod manifest;
mod native;
mod own;
pub mod package;
mod plugin;
mod program;
mod system;

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::Sender;

use serde_json::Value;
use usrdeck_core::action::ActionInfo;
use usrdeck_core::block::ConditionInfo;
use usrdeck_core::grant::hash_files;
use usrdeck_core::ipc::{PluginInfo, PluginKind};
use usrdeck_core::model::DeckInfo;
use usrdeck_core::paths;
use usrdeck_core::provider::{FromProvider, Outbox, Provider};

use crate::elgato::server::Server;
use crate::folder::Found;
pub use crate::own::Own;
use crate::own::{CHANGED, Folders, State};
use crate::package::Package;
use crate::plugin::{Event, Handle, Shared};
use crate::program::Launch;

pub struct Host {
    outbox: Outbox,
    deck: Option<DeckInfo>,
    plugins: Vec<Plugin>,
    /// Plugins in the format of Elgato connect to it. There is none without such plugins.
    server: Option<Arc<Server>>,
    /// Why the widget "Custom" is not there.
    custom_problem: Option<PluginInfo>,
    /// The plugins that come with usrdeck, first in every list.
    own: Vec<Own>,
    folders: Folders,
    removed: BTreeSet<String>,
    /// The plugins whose settings somebody has open.
    looked_at: BTreeSet<String>,
}

struct Plugin {
    shared: Shared,
    events: Option<Sender<Event>>,
    /// Until the daemon takes it.
    provider: Option<Handle>,
}

impl Host {
    /// Reads the plugin folder and sends the actions of every plugin. It does not wait for
    /// programs. `own` come with usrdeck, and the user took away those in `removed`. That counts
    /// only as long as they have no folder.
    pub fn start(
        outbox: Outbox,
        deck: Option<DeckInfo>,
        own: Vec<Own>,
        removed: BTreeSet<String>,
    ) -> Self {
        let file = paths::state().join("plugin-folders.json");
        let mut host = Self {
            outbox,
            deck,
            plugins: Vec::new(),
            server: None,
            custom_problem: None,
            own,
            folders: Folders::new(paths::data().join("plugins"), file),
            removed,
            looked_at: BTreeSet::new(),
        };
        package::recover(&paths::data());
        host.load();
        host
    }

    fn load(&mut self) {
        for own in &self.own {
            let is_removed = self.removed.contains(&own.id);
            let state = self.folders.settle(own, is_removed);
            self.plugins.push(open_own(own, state, &self.outbox));
        }
        self.custom_problem = None;
        let info = PluginInfo {
            name: "Custom".into(),
            ..new_info(manifest::CUSTOM, PluginKind::Web)
        };
        match manifest::custom(&paths::state()) {
            Ok(plugin) => {
                let opened = self.open_plugin(plugin, info);
                self.plugins.push(started(opened));
            }
            Err(problem) => {
                self.custom_problem = Some(PluginInfo {
                    problem: Some(problem),
                    ..info
                });
            }
        }
        for found in folder::find(&paths::data().join("plugins"), &self.own) {
            let plugin = self.open(found);
            self.plugins.push(plugin);
        }
        self.tell_looked_at();
    }

    /// The place in both lists.
    fn own(&self, id: &str) -> Result<usize, String> {
        let place = self.own.iter().position(|own| own.id == id);
        place.ok_or_else(|| {
            if self.plugins.iter().any(|plugin| plugin.shared.id == id) {
                format!("{id} did not come with usrdeck")
            } else {
                format!("there is no plugin {id}")
            }
        })
    }

    /// Takes away a plugin with its folder.
    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        let is_installed = |plugin: &Plugin| {
            plugin.shared.id == id
                && id != manifest::CUSTOM
                && plugin.shared.info().kind != PluginKind::BuiltIn
        };
        let is_own = self.own.iter().any(|own| own.id == id);
        if !is_own && let Some(place) = self.plugins.iter().position(is_installed) {
            // Windows does not delete the files of a program that runs.
            if let Some(events) = self.plugins[place].events.take() {
                wait_for_end(&events);
            }
            let kind = self.plugins[place].shared.info().kind;
            package::remove(&paths::data(), id, kind)?;
            self.plugins.remove(place);
            return Ok(());
        }
        let place = self.own(id)?;
        self.folders.remove(&self.own[place])?;
        self.removed.insert(id.into());
        let gone = open_own(&self.own[place], State::Removed, &self.outbox);
        let old = std::mem::replace(&mut self.plugins[place], gone);
        if let Some(events) = old.events {
            wait_for_end(&events);
        }
        for file in &self.own[place].leftovers {
            let _ = std::fs::remove_file(file);
        }
        Ok(())
    }

    /// Brings it back, or puts its files back. Take the new provider afterwards.
    pub fn restore(&mut self, id: &str) -> Result<(), String> {
        let place = self.own(id)?;
        self.folders.restore(&self.own[place])?;
        self.removed.remove(id);
        if self.plugins[place].events.is_none() {
            self.plugins[place] = open_own(&self.own[place], State::Here, &self.outbox);
            self.tell_looked_at();
        }
        Ok(())
    }

    /// The plugins whose settings somebody has open. They run, so that they can say how they are.
    pub fn look_at(&mut self, ids: BTreeSet<String>) {
        if self.looked_at != ids {
            self.looked_at = ids;
            self.tell_looked_at();
        }
    }

    fn tell_looked_at(&self) {
        for plugin in self.plugins.iter().take(self.own.len()) {
            if let Some(events) = &plugin.events {
                let is_on = self.looked_at.contains(&plugin.shared.id);
                let _ = events.send(Event::Looked(is_on));
            }
        }
    }

    fn open(&mut self, found: Found) -> Plugin {
        let mut info = new_info(&found.id, found.kind);
        let opened = match found.problem {
            Some(problem) => Err(problem),
            None => self.open_kind(&mut info, &found.folder),
        };
        match opened {
            Ok(opened) => started(opened),
            Err(problem) => {
                // It has a name also when its program is not for this system.
                if let Ok(about) = manifest::about(info.kind, &found.folder, &info.id) {
                    info.name = about.name;
                    info.version = about.version;
                    info.author = about.author;
                }
                info.problem = Some(problem);
                Plugin {
                    shared: Shared::new(info, self.outbox.clone()),
                    events: None,
                    provider: None,
                }
            }
        }
    }

    fn open_kind(&mut self, info: &mut PluginInfo, folder: &Path) -> Result<Opened, String> {
        if info.kind == PluginKind::Elgato {
            return self.open_elgato(info, folder);
        }
        let read = match info.kind {
            PluginKind::Web => manifest::widget(folder, &info.id),
            _ => manifest::plugin(folder, &info.id),
        };
        let plugin = read?;
        info.name.clone_from(&plugin.name);
        info.version.clone_from(&plugin.version);
        info.author.clone_from(&plugin.author);
        info.wants.clone_from(&plugin.wants);
        info.apis.clone_from(&plugin.apis);
        if !info.wants.is_empty() {
            match hash_files(&info.id, folder) {
                Ok(hash) => info.hash = hash,
                Err(error) => return Err(format!("It cannot ask for permissions: {error}")),
            }
        }
        Ok(self.open_plugin(plugin, info.clone()))
    }

    fn open_plugin(&self, plugin: manifest::Plugin, info: PluginInfo) -> Opened {
        let shared = Shared::new(info, self.outbox.clone());
        let offers = (plugin.actions.clone(), plugin.conditions.clone());
        (shared.clone(), native::start(plugin, shared), offers)
    }

    fn open_elgato(&mut self, info: &mut PluginInfo, folder: &Path) -> Result<Opened, String> {
        let manifest = elgato::manifest::read(folder)?;
        info.name.clone_from(&manifest.name);
        info.version.clone_from(&manifest.version);
        info.author.clone_from(&manifest.author);
        let runner = elgato::manifest::runner(&manifest, folder)?;
        let server = match &self.server {
            Some(server) => server.clone(),
            None => match Server::start() {
                Ok(server) => self.server.insert(Arc::new(server)).clone(),
                Err(error) => return Err(format!("There is no port for it: {error}")),
            },
        };
        let actions = elgato::manifest::actions(&manifest, folder, &info.id);
        let shared = Shared::new(info.clone(), self.outbox.clone());
        let started = elgato::plugin::start(
            manifest,
            runner,
            folder.into(),
            shared.clone(),
            server,
            self.deck.clone(),
        );
        Ok((shared, started, (actions, Vec::new())))
    }

    pub fn list(&self) -> Vec<PluginInfo> {
        // The widget "Custom" is no plugin for people, unless it cannot work.
        let others = |info: &PluginInfo| info.id != manifest::CUSTOM || info.problem.is_some();
        let infos = self.plugins.iter().map(|plugin| plugin.shared.info());
        infos
            .filter(others)
            .chain(self.custom_problem.clone())
            .collect()
    }

    /// Each provider once. After `reload` there are new ones, and the old ones are dead.
    pub fn take_providers(&mut self) -> Vec<Box<dyn Provider>> {
        self.plugins
            .iter_mut()
            .filter_map(|plugin| Some(Box::new(plugin.provider.take()?) as Box<dyn Provider>))
            .collect()
    }

    /// Opens a window with the HTML settings of an item. It does not wait for the window.
    pub fn open_settings_page(
        &self,
        item: &str,
        action: &str,
        settings: &Value,
    ) -> Result<(), String> {
        let (id, action) = action
            .split_once('/')
            .ok_or("This action has no settings page")?;
        let plugin = self
            .plugins
            .iter()
            .find(|plugin| plugin.shared.id == id)
            .ok_or_else(|| format!("The plugin {id} is not installed"))?;
        let events = match &plugin.events {
            Some(events) if plugin.shared.info().kind == PluginKind::Elgato => events,
            Some(_) => return Err("This action has no settings page".into()),
            None => {
                let problem = plugin.shared.info().problem;
                return Err(problem.unwrap_or_else(|| "The plugin does not work".into()));
            }
        };
        plugin::page_helper()?;
        let open = Event::OpenPage {
            item: item.into(),
            action: action.into(),
            settings: settings.clone(),
        };
        events
            .send(open)
            .map_err(|_| "The plugin was stopped".into())
    }

    /// Tells plugins that a deck was connected, or that it is gone.
    pub fn set_deck(&mut self, deck: Option<DeckInfo>) {
        for events in self.plugins.iter().filter_map(|p| p.events.as_ref()) {
            let _ = events.send(Event::Deck(deck.clone()));
        }
        self.deck = deck;
    }

    /// Stops all plugins and reads the folder again. Take the new providers afterwards.
    pub fn reload(&mut self) {
        self.stop();
        self.load();
    }

    /// Installs what the user said yes to, and reads the folder again. Take the new providers
    /// afterwards, also after an error. Then the old version is still there.
    pub fn install(&mut self, package: Package) -> Result<(), String> {
        // Nothing stops as long as it is not right.
        if self.own.iter().any(|own| own.id == package.id) {
            return Err(format!("The name {} is taken", package.id));
        }
        package.check()?;
        self.stop();
        let result = package.put_in_place();
        self.load();
        result
    }

    /// Ends all programs. Waits a second at most for those that take their time.
    pub fn stop(&mut self) {
        for events in self.plugins.iter().filter_map(|p| p.events.as_ref()) {
            let _ = events.send(Event::Stop);
        }
        for mut plugin in self.plugins.drain(..) {
            if let Some(provider) = &mut plugin.provider {
                provider.stop();
            } else if let Some(events) = plugin.events {
                // The daemon has the provider.
                wait_for_end(&events);
            }
        }
        self.server = None;
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The thread of a plugin is gone when nobody listens any more.
fn wait_for_end(events: &Sender<Event>) {
    while events.send(Event::Stop).is_ok() {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn new_info(id: &str, kind: PluginKind) -> PluginInfo {
    PluginInfo {
        id: id.into(),
        name: id.into(),
        version: String::new(),
        author: String::new(),
        kind,
        running: false,
        problem: None,
        removed: false,
        changed: false,
        options: None,
        wants: Vec::new(),
        granted: None,
        hash: String::new(),
        apis: Vec::new(),
    }
}

fn started((shared, (handle, events), (actions, conditions)): Opened) -> Plugin {
    shared.send(FromProvider::Actions { actions });
    if !conditions.is_empty() {
        shared.send(FromProvider::Conditions { conditions });
    }
    Plugin {
        shared,
        events: Some(events),
        provider: Some(handle),
    }
}

/// Nothing in here comes from the folder, see `own`.
fn open_own(own: &Own, state: State, outbox: &Outbox) -> Plugin {
    let info = PluginInfo {
        name: own.name.clone(),
        version: own.version.clone(),
        author: "usrdeck".into(),
        problem: (state == State::Changed).then(|| CHANGED.into()),
        removed: state == State::Removed,
        changed: state == State::Changed,
        apis: own.apis.clone(),
        ..new_info(&own.id, PluginKind::BuiltIn)
    };
    let shared = Shared::new(info, outbox.clone());
    if state != State::Here {
        return Plugin {
            shared,
            events: None,
            provider: None,
        };
    }
    let plugin = manifest::Plugin {
        name: own.name.clone(),
        version: own.version.clone(),
        author: String::new(),
        actions: Vec::new(),
        conditions: Vec::new(),
        launch: Launch {
            program: own.program.clone(),
            arguments: own.arguments.clone(),
            folder: "/".into(),
            is_talking: true,
            is_own: true,
            is_bare: !own.starts_programs,
            ..Launch::default()
        },
        is_always_on: false,
        is_web: false,
        wants: Vec::new(),
        apis: own.apis.clone(),
    };
    // It says itself which actions it has, as soon as it runs.
    let (handle, events) = native::start(plugin, shared.clone());
    Plugin {
        shared,
        events: Some(events),
        provider: Some(handle),
    }
}

type Offers = (Vec<ActionInfo>, Vec<ConditionInfo>);
type Opened = (Shared, (Handle, Sender<Event>), Offers);
