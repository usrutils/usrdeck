// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The middle of it all: one thread that owns the profiles, the open page and what is shown.
//!
//! It sleeps until an event arrives or something is due, such as saving.

mod input;
mod mail;
mod menu;
mod pages;
mod paint;
mod show;
mod shows;
mod tell;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};

use image::{RgbaImage, imageops};
use serde_json::Value;
use usrdeck_core::action::ActionInfo;
use usrdeck_core::draw::Drawing;
use usrdeck_core::ipc::{
    Call, Event as Told, Input, Message, Outcome, Part, PluginInfo, Request, Settings, Status,
};
use usrdeck_core::model::{DeckInfo, Gesture, Look, Page, Profile};
use usrdeck_core::provider::{Command, FromProvider, Provider, ToProvider};
use usrdeck_device::{Event as DeckEvent, Screen, Simulated};

use self::menu::OpenMenu;
use self::paint::{blank, line, size};
use self::shows::Shows;
use crate::drawings;
use crate::layout::{self, Slot, Spot};
use crate::mailbox::Mailbox;
use crate::server::{Output, picture_line};
use crate::settings;
use crate::state::State;
use crate::stats::Stats;
use crate::store::Store;
use crate::tray::View;
use crate::worker::Worker;

/// Not more than about 30 pictures of a part in a second.
const FRAME: Duration = Duration::from_millis(33);
/// The old page stays this long while the actions of the new one draw, so nothing flickers.
const FIRST_DRAWING: Duration = Duration::from_millis(120);
/// How long the mark for success or failure is there.
const MARK: Duration = Duration::from_millis(1200);
/// Turning a dial changes settings many times in a second. The file is written once.
const SAVE: Duration = Duration::from_millis(300);
const STOP: Duration = Duration::from_secs(3);
/// A shorter swipe on an empty part of the strip does nothing.
const SWIPE: u32 = 30;

#[allow(clippy::large_enum_variant)] // Room for 256 of them is less than one picture.
pub enum Event {
    /// Providers sent something, see `Mailbox`.
    Mail,
    Deck(DeckEvent),
    Opened(u64, Output),
    Request(u64, Request),
    Closed(u64),
    Crashed(String),
    Stop,
}

/// Turns drawings into pixels.
pub trait Painter {
    fn paint(&mut self, drawing: &Drawing, width: u32, height: u32) -> RgbaImage;
    /// Puts in what the user changed.
    fn apply(&self, drawing: Drawing, look: &Look, width: u32, height: u32) -> Drawing;
}

/// The plugin host, or nothing in tests.
pub trait Plugins {
    fn list(&self) -> Vec<PluginInfo>;
    fn take_providers(&mut self) -> Vec<Box<dyn Provider>>;
    fn open_settings_page(
        &mut self,
        item: &str,
        action: &str,
        settings: &Value,
    ) -> Result<(), String>;
    fn set_deck(&mut self, deck: Option<DeckInfo>);
    /// Stops the plugins and starts the ones that are there now.
    fn reload(&mut self);
    fn stop(&mut self);
}

/// The icon in the system tray. Tests have none.
pub trait Tray {
    /// None: no icon.
    fn show(&self, view: Option<View>);
}

struct Connection {
    output: Output,
    is_subscribed: bool,
}

/// An item that is on the deck.
struct Shown {
    slot: Slot,
    /// The provider knows that it is there.
    is_told: bool,
    drawing: Option<Drawing>,
    /// Until then the first drawing may still come.
    wait: Option<Instant>,
    mark: Option<(bool, Instant)>,
    picture: Option<RgbaImage>,
    /// Something lies behind it and shows through.
    is_clear: bool,
    is_outdated: bool,
}

impl Shown {
    fn is_waiting(&self) -> bool {
        self.wait.is_some() && self.drawing.is_none()
    }
}

/// A key or dial that somebody holds down.
struct Held {
    /// The release goes to the same items, whatever is there by then.
    items: Vec<String>,
    /// None: the deck itself.
    connection: Option<u64>,
}

pub struct Paths {
    pub profiles: PathBuf,
    pub state: PathBuf,
    pub settings: PathBuf,
    /// A folder of its own.
    pub stats: PathBuf,
}

pub struct Daemon {
    events: SyncSender<Event>,
    mailbox: Mailbox,
    screen: Screen,
    painter: Box<dyn Painter>,
    plugins: Box<dyn Plugins>,
    tray: Option<Box<dyn Tray>>,
    /// In the order of the action list.
    workers: Vec<Worker>,
    store: Store,
    state: State,
    state_path: PathBuf,
    settings: Settings,
    settings_path: PathBuf,
    stats: Stats,
    /// The actions that get something now count in the statistics.
    is_counting: bool,
    connections: HashMap<u64, Connection>,

    deck: Option<DeckInfo>,
    problem: Option<String>,
    /// What the plugins know. Without a deck, but with the editor open, it is a simulated one.
    plugin_deck: Option<DeckInfo>,
    /// The open page with what is pinned.
    base: Page,
    /// The same with the open slides in place of the slideshows.
    now: Page,
    shows: Shows,
    menu: Option<OpenMenu>,
    shown: BTreeMap<String, Shown>,
    pictures: HashMap<Part, Arc<RgbaImage>>,
    /// Keys to put together again, also when no item is there.
    dirty_keys: BTreeSet<u8>,
    is_strip_outdated: bool,
    next_paint: Instant,
    keys: BTreeMap<u8, Held>,
    dials: BTreeMap<u8, Held>,

    /// Profiles to write, and when.
    unsaved: BTreeSet<String>,
    is_state_unsaved: bool,
    save_at: Option<Instant>,
}

impl Daemon {
    pub fn new(
        paths: Paths,
        events: SyncSender<Event>,
        mailbox: Mailbox,
        screen: Screen,
        painter: Box<dyn Painter>,
        plugins: Box<dyn Plugins>,
        tray: Option<Box<dyn Tray>>,
    ) -> Result<Self, String> {
        let store = Store::open(paths.profiles)?;
        let state = State::load(&paths.state);
        let settings = settings::load(&paths.settings);
        screen.set_brightness(state.brightness);
        let mut daemon = Self {
            events,
            mailbox,
            screen,
            painter,
            plugins,
            tray,
            workers: Vec::new(),
            store,
            state,
            state_path: paths.state,
            stats: Stats::new(paths.stats, settings.statistics),
            settings,
            settings_path: paths.settings,
            is_counting: false,
            connections: HashMap::new(),
            deck: None,
            problem: None,
            plugin_deck: None,
            base: Page::default(),
            now: Page::default(),
            shows: Shows::default(),
            menu: None,
            shown: BTreeMap::new(),
            pictures: HashMap::new(),
            dirty_keys: BTreeSet::new(),
            is_strip_outdated: false,
            next_paint: Instant::now(),
            keys: BTreeMap::new(),
            dials: BTreeMap::new(),
            unsaved: BTreeSet::new(),
            is_state_unsaved: false,
            save_at: None,
        };
        daemon.settle();
        Ok(daemon)
    }

    pub fn add_providers(&mut self, providers: Vec<Box<dyn Provider>>, are_plugins: bool) {
        for provider in providers {
            let events = self.events.clone();
            let name = provider.name().to_owned();
            if self.workers.iter().any(|worker| worker.name == name) {
                eprintln!("usrdeckd: there are two providers called {name}, one is left out");
                continue;
            }
            let crashed = move |name| {
                let _ = events.send(Event::Crashed(name));
            };
            match Worker::start(provider, are_plugins, crashed) {
                Ok(mut worker) => {
                    // Before the first item, see `ToProvider::Units`.
                    worker.send(ToProvider::Units(self.settings.units.resolve()));
                    self.workers.push(worker);
                }
                Err(error) => eprintln!("usrdeckd: cannot start {name}: {error}"),
            }
        }
    }

    pub fn run(mut self, events: Receiver<Event>) {
        let new = self.plugins.take_providers();
        self.add_providers(new, true);
        self.arrange();
        self.show_tray();
        'run: loop {
            let event = match self.due() {
                Some(due) => events.recv_timeout(due.saturating_duration_since(Instant::now())),
                None => events.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match event {
                Ok(event) => {
                    if self.handle(event) {
                        break;
                    }
                    // Several events at once need only one picture, but it must not wait forever.
                    for event in events.try_iter().take(64) {
                        if self.handle(event) {
                            break 'run;
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            self.do_what_is_due();
        }
        self.stop(events);
    }

    fn stop(mut self, events: Receiver<Event>) {
        // Nobody may wait for room in the channel from here on.
        drop(events);
        self.release(|_| true);
        for shown in std::mem::take(&mut self.shown).into_values() {
            self.hide(&shown);
        }
        self.save();
        self.stats.disconnected();
        if let Some(tray) = &self.tray {
            tray.show(None);
        }
        self.screen.stop();
        let until = Instant::now() + STOP;
        for worker in std::mem::take(&mut self.workers) {
            let name = worker.name.clone();
            if !worker.stop(until) {
                eprintln!("usrdeckd: {name} did not stop in time");
            }
        }
        self.plugins.stop();
        let until = Instant::now() + Duration::from_millis(500);
        for connection in self.connections.values() {
            connection.output.finish(until);
        }
    }

    /// True: stop.
    fn handle(&mut self, event: Event) -> bool {
        match event {
            Event::Mail => self.read_mail(),
            Event::Deck(event) => self.deck_event(event),
            Event::Opened(number, output) => {
                let connection = Connection {
                    output,
                    is_subscribed: false,
                };
                self.connections.insert(number, connection);
            }
            Event::Request(number, request) => {
                let is_quit = request.call == Call::Quit;
                let is_subscribing = request.call == Call::Subscribe;
                let result = match self.answer(number, request.call) {
                    Ok(value) => Outcome::Ok(value),
                    Err(error) => Outcome::Error(error),
                };
                if let Some(connection) = self.connections.get(&number) {
                    connection.output.send(&Message::Reply {
                        id: request.id,
                        result,
                    });
                }
                if is_subscribing {
                    self.subscribe(number);
                }
                return is_quit;
            }
            Event::Closed(number) => {
                self.connections.remove(&number);
                self.release(|held| held.connection == Some(number));
                self.arrange();
            }
            Event::Crashed(name) => {
                eprintln!("usrdeckd: {name} crashed, its actions are off until the next start");
                self.workers.retain(|worker| worker.name != name);
                self.tell_actions();
                self.arrange();
            }
            Event::Stop => return true,
        }
        false
    }

    fn answer(&mut self, number: u64, call: Call) -> Result<Value, String> {
        fn json(value: impl serde::Serialize) -> Result<Value, String> {
            serde_json::to_value(value).map_err(|error| error.to_string())
        }
        match call {
            Call::Status => return json(self.status()),
            Call::Profiles => return json(self.store.all()),
            Call::Actions => return json(self.actions()),
            Call::Plugins => return json(self.plugins.list()),
            Call::SaveProfile(profile) => {
                let id = profile.id.clone();
                self.store.save(profile)?;
                self.unsaved.remove(&id);
                self.tell_profile(&id);
                self.after_change();
            }
            Call::DeleteProfile { id } => {
                self.store.delete(&id)?;
                self.unsaved.remove(&id);
                self.state.pages.remove(&id);
                self.state_changed();
                self.tell(&Told::ProfileDeleted { id: id.clone() });
                // The last one was replaced by an empty one.
                if let [only] = self.store.all()[..] {
                    let only = only.id.clone();
                    self.tell_profile(&only);
                }
                self.after_change();
            }
            Call::Command(command) => self.command(command)?,
            Call::Input(input) => {
                self.check(input)?;
                self.input(input, Some(number));
            }
            // `handle` does it after the reply, so that no event comes before that.
            Call::Subscribe => {}
            Call::OpenSettingsPage { item } => {
                let (_, found) = self
                    .store
                    .item(&item)
                    .ok_or_else(|| format!("there is no item {item}"))?;
                self.plugins
                    .open_settings_page(&item, &found.action, &found.settings)?;
            }
            Call::Decks | Call::UseDeck { .. } | Call::DeckDetails | Call::Fonts => {
                return Err("this version of usrdeckd cannot do that yet".into());
            }
            Call::Settings => return json(&self.settings),
            Call::SaveSettings(settings) => self.save_settings(settings)?,
            Call::Statistics { year } => return json(self.stats.read(year)?),
            Call::DeleteStatistics => self.stats.delete()?,
            Call::ReloadPlugins => self.reload_plugins(),
            Call::Code
            | Call::Grant { .. }
            | Call::Revoke { .. }
            | Call::SaveCode { .. }
            | Call::RemovePlugin { .. }
            | Call::AddPlugin { .. }
            | Call::SetPluginOptions { .. }
            | Call::PressPluginButton { .. } => {
                return Err("this version of usrdeckd cannot do that yet".into());
            }
            // `handle` looks for it.
            Call::Quit => {}
        }
        Ok(Value::Null)
    }

    fn save_settings(&mut self, settings: Settings) -> Result<(), String> {
        settings::check(&settings)?;
        if settings == self.settings {
            return Ok(());
        }
        settings::save(&self.settings_path, &settings)?;
        let old = std::mem::replace(&mut self.settings, settings);
        self.stats
            .turn(self.settings.statistics, self.deck.as_ref());
        let units = self.settings.units.resolve();
        if units != old.units.resolve() {
            for worker in &mut self.workers {
                worker.send(ToProvider::Units(units));
            }
        }
        if self.settings.accent != old.accent {
            self.paint_all();
            self.draw_menu();
        }
        self.tell(&Told::Settings(self.settings.clone()));
        self.show_tray();
        Ok(())
    }

    fn subscribe(&mut self, number: u64) {
        let Some(connection) = self.connections.get_mut(&number) else {
            return;
        };
        connection.is_subscribed = true;
        let output = connection.output.clone();
        self.arrange();
        let deck = self.layout_deck();
        let parts = (0..layout::keys(&deck))
            .map(Part::Key)
            .chain(deck.strip.map(|_| Part::Strip));
        for part in parts {
            let picture = self.pictures.get(&part).cloned();
            let picture = picture.unwrap_or_else(|| Arc::new(blank(size(part, &deck))));
            if let Some(line) = line(part, &picture) {
                output.send_picture(part, line);
            }
        }
        self.tell_slides(&output);
    }

    fn reload_plugins(&mut self) {
        // Their items go back to placeholders until the new ones are there.
        let (old, kept) = std::mem::take(&mut self.workers)
            .into_iter()
            .partition(|worker| worker.is_plugin);
        self.workers = kept;
        self.arrange();
        let until = Instant::now() + STOP;
        for worker in old {
            let _: bool = worker.stop(until);
        }
        self.plugins.reload();
        let new = self.plugins.take_providers();
        self.add_providers(new, true);
        self.tell_actions();
        self.arrange();
    }
}

fn keys_of(held: &BTreeMap<u8, Held>, which: impl Fn(&Held) -> bool) -> Vec<u8> {
    let matching = held.iter().filter(|(_, held)| which(held));
    matching.map(|(key, _)| *key).collect()
}

fn provider_of(action: &str) -> &str {
    action.split_once('/').map_or(action, |(name, _)| name)
}
