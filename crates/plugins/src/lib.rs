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
mod plugin;
mod program;

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::Sender;

use serde_json::Value;
use usrdeck_core::action::ActionInfo;
use usrdeck_core::grant::hash_files;
use usrdeck_core::ipc::{PluginInfo, PluginKind};
use usrdeck_core::model::DeckInfo;
use usrdeck_core::paths;
use usrdeck_core::provider::{FromProvider, Outbox, Provider};

use crate::elgato::server::Server;
use crate::folder::Found;
use crate::plugin::{Event, Handle, Shared};

pub struct Host {
    outbox: Outbox,
    deck: Option<DeckInfo>,
    plugins: Vec<Plugin>,
    /// Plugins in the format of Elgato connect to it. There is none without such plugins.
    server: Option<Arc<Server>>,
    /// Why the widget "Custom" is not there.
    custom_problem: Option<PluginInfo>,
}

struct Plugin {
    shared: Shared,
    events: Option<Sender<Event>>,
    /// Until the daemon takes it.
    provider: Option<Handle>,
}

impl Host {
    /// Reads the plugin folder and sends the actions of every plugin. It does not wait for
    /// programs.
    pub fn start(outbox: Outbox, deck: Option<DeckInfo>) -> Self {
        let mut host = Self {
            outbox,
            deck,
            plugins: Vec::new(),
            server: None,
            custom_problem: None,
        };
        host.load();
        host
    }

    fn load(&mut self) {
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
        for found in folder::find(&paths::data().join("plugins")) {
            let plugin = self.open(found);
            self.plugins.push(plugin);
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
        let actions = plugin.actions.clone();
        (shared.clone(), native::start(plugin, shared), actions)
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
        Ok((shared, started, actions))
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
        plugin::web_helper()?;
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

    /// Ends all programs. Waits a second at most for those that take their time.
    pub fn stop(&mut self) {
        for events in self.plugins.iter().filter_map(|p| p.events.as_ref()) {
            let _ = events.send(Event::Stop);
        }
        for mut plugin in self.plugins.drain(..) {
            if let Some(provider) = &mut plugin.provider {
                provider.stop();
            } else if let Some(events) = plugin.events {
                // The daemon has the provider. The thread is gone when nobody listens any more.
                while events.send(Event::Stop).is_ok() {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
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
        options: None,
        wants: Vec::new(),
        granted: None,
        hash: String::new(),
        apis: Vec::new(),
    }
}

fn started((shared, (handle, events), actions): Opened) -> Plugin {
    shared.send(FromProvider::Actions { actions });
    Plugin {
        shared,
        events: Some(events),
        provider: Some(handle),
    }
}

type Opened = (Shared, (Handle, Sender<Event>), Vec<ActionInfo>);
