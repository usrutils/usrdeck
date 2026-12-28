// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The middle of it all: one thread that owns the profiles, the open page and what is shown.
//!
//! It sleeps until an event arrives or something is due, such as saving.

mod api;
mod blocks;
mod bundled;
#[cfg(test)]
mod bundled_tests;
mod closed;
mod code;
#[cfg(test)]
mod code_tests;
mod desk;
mod effects;
mod fall;
mod flash;
mod input;
mod layer;
mod look_up;
mod mail;
mod menu;
mod notice;
mod overlay;
mod pages;
mod paint;
mod panel;
mod routines;
mod shop;
mod show;
mod shows;
mod signal;
mod soundboard;
mod standby;
mod tell;
#[cfg(test)]
mod tests;
mod toggle;
mod twice;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError, channel};
use std::thread;
use std::time::{Duration, Instant};

use image::{RgbaImage, imageops};
use jiff::ZonedDateTime;
use serde_json::Value;
use usrdeck_builtin::alarms::{self, Alarm};
use usrdeck_core::action::ActionInfo;
use usrdeck_core::block::ConditionInfo;
use usrdeck_core::deck::{DeckDetails, DeckStatus};
use usrdeck_core::draw::Drawing;
use usrdeck_core::grant::CodeState;
use usrdeck_core::ipc::{
    Call, Event as Told, Input, Message, Outcome, Part, PluginInfo, Request, Settings, Status,
};
use usrdeck_core::model::{DeckInfo, Gesture, Item, Look, Page, Profile};
use usrdeck_core::provider::{Command, FromProvider, Provider, ToProvider};
use usrdeck_core::span::Spread;
use usrdeck_device::{Blocked, Decks, Event as DeckEvent, Screen, Simulated};
use usrdeck_pictures::Store as Pictures;
use usrdeck_plugins::package::Package;

use self::api::Api;
use self::blocks::{Blocks, Watch};
use self::bundled::Bundle;
pub use self::bundled::removed_plugins;
use self::code::Pass;
use self::desk::{Desk, named};
use self::fall::Sky;
use self::layer::Layer;
use self::look_up::LookUps;
use self::menu::OpenMenu;
use self::notice::Hearing;
use self::paint::{blank, line, size};
use self::routines::{Routines, WEB};
use self::shop::Counter;
use self::shows::Shows;
use self::signal::TimeOfDay;
use self::toggle::Flip;
use self::twice::{Control, Waiting};
use crate::busy::Busy;
use crate::drawings;
use crate::grants::Grants;
use crate::layout::{self, Slot, Spot};
use crate::mailbox::Mailbox;
use crate::notices::Notice;
use crate::server::{Output, picture_line};
use crate::services::{Answer, Nothing};
use crate::settings;
use crate::state::State;
use crate::stats::Stats;
use crate::store::Store;
use crate::tray::View;
use crate::worker::Worker;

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
    /// Something that took a while. The connection and the request get the result.
    Answered(u64, u64, Result<Value, String>),
    IconsReloaded,
    /// Only for this connection.
    TellOne(u64, Told),
    /// An installation waits for the user, or it does not work. See `daemon/shop.rs`.
    Prepared(u64, u64, Result<Box<usrdeck_catalog::Prepared>, String>),
    /// The user said yes.
    Approved((u64, u64), Box<Package>, usrdeck_catalog::Order),
    /// The time for an announcement has come, or somebody set the clock.
    Time,
    /// Nobody can hear them on Windows.
    #[cfg_attr(windows, allow(dead_code))]
    Notice(Notice),
    /// For a page, see `Services`.
    Answer(Answer),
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
    /// Puts it in place, and starts all plugins again like `reload`, also after an error.
    fn install(&mut self, package: Package) -> Result<(), String>;
    /// Takes away a plugin that comes with usrdeck, with its folder.
    fn remove(&mut self, id: &str) -> Result<(), String>;
    /// Writes its folder again. The new provider is there afterwards.
    fn restore(&mut self, id: &str) -> Result<(), String>;
    /// The plugins whose settings somebody has open.
    fn look_at(&mut self, ids: BTreeSet<String>);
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
    /// The deck that it wants. None: the first one.
    deck: Option<String>,
    /// The number of the deck that it got everything about, after subscribing.
    desk: Option<usize>,
    /// What it was told about the decks.
    decks: Option<Vec<DeckStatus>>,
    /// The plugins whose settings it shows.
    looks_at: Vec<String>,
}

/// An item that is on the deck.
struct Shown {
    slot: Slot,
    /// The provider knows that it is there.
    is_told: bool,
    /// None: it has no code of its own.
    pass: Option<Pass>,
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
    /// For a key that is linked to a widget: the items get it as a press of this dial.
    as_dial: Option<u8>,
    /// The release goes to the panel that has borrowed the key.
    is_for_panel: bool,
    /// The items get the press only with the release, because a turn may come first.
    is_late: bool,
    /// The end of the press changes a slideshow.
    flip: Option<Flip>,
}

impl Held {
    fn new(items: Vec<String>, connection: Option<u64>) -> Self {
        Self {
            items,
            connection,
            as_dial: None,
            is_for_panel: false,
            is_late: false,
            flip: None,
        }
    }

    /// What an item gets when the key goes up.
    fn key_up(&self, item: &str) -> ToProvider {
        let item = item.to_owned();
        match self.as_dial {
            Some(dial) => ToProvider::DialUp { item, dial },
            None => ToProvider::KeyUp { item },
        }
    }
}

pub struct Paths {
    pub profiles: PathBuf,
    pub state: PathBuf,
    pub settings: PathBuf,
    /// A folder of its own.
    pub stats: PathBuf,
    pub grants: PathBuf,
    /// None in tests.
    pub pictures: Option<Pictures>,
}

pub struct Daemon {
    events: SyncSender<Event>,
    mailbox: Mailbox,
    painter: Box<dyn Painter>,
    plugins: Box<dyn Plugins>,
    tray: Option<Box<dyn Tray>>,
    /// In the order of the action list.
    workers: Vec<Worker>,
    bundle: Bundle,
    /// The sound that somebody tries out, and the connection that wanted it.
    trial: Option<(u64, Alarm)>,
    store: Store,
    state: State,
    state_path: PathBuf,
    settings: Settings,
    settings_path: PathBuf,
    stats: Stats,
    /// The actions that get something now count in the statistics.
    is_counting: bool,
    connections: HashMap<u64, Connection>,
    grants: Grants,
    /// What the connections were told about code.
    told_code: Vec<CodeState>,
    told_conditions: Vec<ConditionInfo>,
    /// The tests of all blocks that somebody can see, by the names that providers know.
    watches: BTreeMap<String, Watch>,
    are_watches_outdated: bool,
    api: Api,
    look_ups: LookUps,
    /// As the actions for them know it.
    soundboards: Vec<usrdeck_core::soundboard::Board>,
    routines: Routines,
    hearing: Hearing,
    counter: Counter,

    /// The deck that everything is about at this moment, see `Desk`.
    desk: Desk,
    others: Vec<Desk>,
    /// Finds decks. None: it stops.
    finder: Option<Decks>,
    /// Decks that cannot be used.
    blocked: Vec<Blocked>,
    /// What pages are laid out for while no deck can be used: one that is blocked, or else the one
    /// that was used last. It stays when that one is unplugged, so that nothing jumps in the
    /// editor. Before the first deck it is a Stream Deck +.
    layout: DeckInfo,
    busy: Busy,
    sky: Sky,
    time: TimeOfDay,
    /// What the plugins know: the first deck. Without a deck, but with the editor open, it is
    /// `layout`.
    plugin_deck: Option<DeckInfo>,
    pictures: Option<Pictures>,
    /// For the names of pictures that are in use.
    used: Option<Sender<BTreeSet<String>>>,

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
        finder: Decks,
        painter: Box<dyn Painter>,
        plugins: Box<dyn Plugins>,
        tray: Option<Box<dyn Tray>>,
    ) -> Result<Self, String> {
        let store = Store::open(paths.profiles)?;
        let mut state = State::load(&paths.state);
        let settings = settings::load(&paths.settings);
        let last = state.last.clone();
        let layout = state.layout.clone().unwrap_or_else(|| DeckInfo {
            name: "Stream Deck +".into(),
            ..Simulated::info()
        });
        let desk = Desk::new(0, last.clone(), state.take(&last));
        let mut daemon = Self {
            events,
            mailbox,
            painter,
            plugins,
            tray,
            workers: Vec::new(),
            bundle: Bundle::default(),
            trial: None,
            store,
            state,
            state_path: paths.state,
            stats: Stats::new(paths.stats, settings.statistics),
            settings,
            routines: Routines::load(&paths.settings),
            settings_path: paths.settings,
            is_counting: false,
            connections: HashMap::new(),
            grants: Grants::load(paths.grants),
            told_code: Vec::new(),
            told_conditions: Vec::new(),
            watches: BTreeMap::new(),
            are_watches_outdated: false,
            api: Api::new(Box::new(Nothing)),
            look_ups: LookUps::default(),
            soundboards: Vec::new(),
            hearing: Hearing::default(),
            counter: Counter::default(),
            desk,
            others: Vec::new(),
            finder: Some(finder),
            blocked: Vec::new(),
            layout,
            busy: Busy::default(),
            sky: Sky::default(),
            time: TimeOfDay::default(),
            plugin_deck: None,
            used: paths.pictures.clone().and_then(remember_used),
            pictures: paths.pictures,
            unsaved: BTreeSet::new(),
            is_state_unsaved: false,
            save_at: None,
        };
        daemon.settle();
        if let Some(profile) = daemon.profile() {
            daemon.mark_used(profile);
        }
        daemon.mark_closed_used();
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
        self.add_plugins();
        self.tell_soundboards();
        self.arrange_all();
        self.show_tray();
        self.wait_for_mark();
        self.routines_changed();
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
        // No more decks from here on, and the rest can take a while.
        self.finder = None;
        self.leave_decks();
        self.on_all(|daemon| {
            daemon.drop_layer();
            daemon.empty();
        });
        self.save();
        self.stats.write();
        if let Some(tray) = &self.tray {
            tray.show(None);
        }
        // They have what they show without a program.
        self.desk.screen = None;
        self.others.clear();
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
                    deck: None,
                    desk: None,
                    decks: None,
                    looks_at: Vec::new(),
                };
                self.connections.insert(number, connection);
            }
            Event::Request(number, request) => {
                self.turn_to(self.desk_of(number));
                if matches!(request.call, Call::Fonts | Call::ReloadIcons) {
                    self.answer_later(number, request.id, &request.call);
                    return false;
                }
                if let Call::TrySound { settings } = &request.call {
                    self.try_sound(number, request.id, settings);
                    return false;
                }
                if let Call::Sounds { board } = request.call {
                    self.look_for_sounds((number, request.id), board);
                    return false;
                }
                if shop::is_for_shop(&request.call) {
                    self.ask_shop((number, request.id), request.call);
                    return false;
                }
                if let Call::LookUp {
                    action,
                    key,
                    text,
                    known,
                } = request.call
                {
                    self.look_up((number, request.id), action, key, text, known);
                    return false;
                }
                let is_quit = request.call == Call::Quit;
                let is_subscribing = request.call == Call::Subscribe;
                let is_choosing = matches!(request.call, Call::UseDeck { .. });
                let result = self.answer(number, request.call);
                let is_done = result.is_ok();
                self.reply(number, request.id, result);
                if is_subscribing {
                    self.subscribe(number);
                } else if is_choosing && is_done {
                    self.move_connection(number, true);
                }
                return is_quit;
            }
            Event::Answered(number, id, result) => self.reply(number, id, result),
            Event::IconsReloaded => self.on_all(|daemon| {
                daemon.paint_all();
                daemon.draw_menu();
            }),
            Event::Time => {
                let (clock, now) = (ZonedDateTime::now(), Instant::now());
                self.routine_times(&clock, now);
                self.wait_for_routine();
                self.time_has_come(clock, now);
            }
            Event::Notice(notice) => self.notice_came(notice, Instant::now()),
            Event::TellOne(number, event) => {
                if let Some(connection) = self.connections.get(&number) {
                    connection.output.send(&Message::Event(event));
                }
            }
            Event::Prepared(number, id, result) => self.has_prepared(number, id, result),
            Event::Approved(asker, package, order) => self.install(asker, *package, order),
            Event::Answer(answer) => self.service_answers(answer),
            Event::Closed(number) => {
                self.connections.remove(&number);
                self.leave_shop(number);
                self.look_at_plugins();
                self.trial.take_if(|(own, _)| *own == number);
                self.end_holds(number);
                self.on_all(|daemon| daemon.release(|held| held.connection == Some(number)));
                self.arrange_all();
            }
            Event::Crashed(name) => {
                eprintln!("usrdeckd: {name} crashed, its actions are off until the next start");
                self.workers.retain(|worker| worker.name != name);
                self.scripts_stopped(&name);
                self.forget_sky(&name);
                self.tell_actions();
                self.arrange_all();
                self.tell_soundboards();
                self.tell_plugins();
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
            Call::Status => return json(self.status(&self.desk)),
            Call::Profiles => return json(self.store.all()),
            Call::Actions => return json(self.actions()),
            Call::Plugins => return json(self.plugin_list()),
            Call::Conditions => return json(self.conditions()),
            Call::Blocks => return json(self.block_states()),
            Call::HoldBranch { block, branch } => self.hold_branch(number, &block, branch)?,
            Call::SaveProfile(profile) => {
                let id = profile.id.clone();
                self.note_use();
                self.mark_used(&profile);
                self.store.save(profile)?;
                self.unsaved.remove(&id);
                self.tell_profile(&id);
                self.after_change();
            }
            Call::DeleteProfile { id } => {
                self.store.delete(&id)?;
                self.unsaved.remove(&id);
                for open in self.state.decks.values_mut() {
                    open.pages.remove(&id);
                }
                self.on_all(|daemon| {
                    daemon.desk.state.pages.remove(&id);
                    daemon.state_changed();
                });
                self.tell(&Told::ProfileDeleted { id: id.clone() });
                // The last one was replaced by an empty one.
                if let [only] = self.store.all()[..] {
                    let only = only.id.clone();
                    self.tell_profile(&only);
                }
                self.after_change();
            }
            Call::Command(command) => self.command_by_hand(command)?,
            Call::Input(input) => {
                self.check(input)?;
                // Not from a script or a plugin.
                if self.connections.contains_key(&number) {
                    self.input_for_routines(input);
                }
                self.input(input, Some(number));
            }
            // `handle` does it after the reply, so that no event comes before that.
            Call::Subscribe => {}
            Call::OpenSettingsPage { item } => {
                let (_, found) = self
                    .store
                    .item(&item)
                    .ok_or_else(|| format!("there is no item {item}"))?;
                let (action, settings) = (found.action.clone(), found.settings.clone());
                let name = self.name_of(&item);
                self.plugins.open_settings_page(&name, &action, &settings)?;
            }
            Call::Decks => return json(self.decks(self.desk.number)),
            Call::DeckDetails => return json(self.details()),
            Call::UseDeck { deck } => {
                self.use_deck(number, deck)?;
                self.end_holds(number);
            }
            Call::ShowTime => self.show_time()?,
            Call::ShowClosed { closed } => self.show_closed(closed)?,
            Call::ShowNotice => self.try_notice()?,
            Call::NoticeApps => return json(self.notice_apps()),
            Call::ShowFall { kind } => self.show_fall(kind)?,
            Call::Winter => return json(self.winter_now()),
            Call::Settings => return json(&self.settings),
            Call::SaveSettings(settings) => self.save_settings(settings)?,
            Call::Statistics { year } => return json(self.stats.read(year)?),
            Call::DeleteStatistics => self.stats.delete()?,
            Call::ReloadPlugins => self.reload_plugins(|plugins| plugins.reload()),
            Call::Code => return json(self.code()),
            Call::Grant {
                kind,
                subject,
                hash,
                permissions,
            } => self.grant(kind, &subject, &hash, permissions)?,
            Call::Revoke { kind, subject } => self.revoke(kind, &subject)?,
            Call::SaveCode { item, settings } => return json(self.save_code(&item, settings)?),
            Call::RemovePlugin { id } => {
                self.remove_plugin(&id)?;
                self.forget_origin(&id);
            }
            Call::AddPlugin { id } => self.add_plugin(&id)?,
            Call::LookAtPlugins { ids } => {
                if let Some(connection) = self.connections.get_mut(&number) {
                    connection.looks_at = ids;
                }
                self.look_at_plugins();
            }
            Call::SetPluginOptions { id, values } => self.set_options(&id, values)?,
            Call::PressPluginButton { id, button } => self.press_option(&id, button)?,
            Call::Routines => return json(self.routines()),
            Call::RoutineStates => return json(self.routine_states()),
            Call::Topics => return json(self.topics()),
            Call::SaveRoutine(routine) => self.save_routine(routine)?,
            Call::DeleteRoutine { id } => self.delete_routine(&id)?,
            Call::RunRoutine { routine } => self.run_by_hand(&routine)?,
            Call::StopRoutine { id } => self.stop_routine(&id)?,
            // `handle` looks for them.
            Call::Quit
            | Call::Fonts
            | Call::ReloadIcons
            | Call::TrySound { .. }
            | Call::Sounds { .. }
            | Call::LookUp { .. }
            | Call::Browser
            | Call::SetBrowser { .. }
            | Call::SetPluginSource { .. }
            | Call::PluginCatalog { .. }
            | Call::PluginPreview { .. }
            | Call::PluginUpdates { .. }
            | Call::PrepareInstall { .. }
            | Call::ConfirmInstall { .. }
            | Call::CancelInstall { .. } => {}
        }
        Ok(Value::Null)
    }

    fn save_settings(&mut self, settings: Settings) -> Result<(), String> {
        settings::check(&settings)?;
        if settings == self.settings {
            return Ok(());
        }
        let turns_on = settings.notices.on && !self.settings.notices.on;
        if let Some(problem) = usrdeck_core::notice::PROBLEM.filter(|_| turns_on) {
            return Err(problem.into());
        }
        settings::save(&self.settings_path, &settings)?;
        let old = std::mem::replace(&mut self.settings, settings);
        let decks: Vec<DeckInfo> = self
            .in_order()
            .iter()
            .filter_map(|d| d.deck.clone())
            .collect();
        self.stats.turn(self.settings.statistics, &decks);
        self.watch_processor();
        let marks = |settings: &Settings| (settings.time_signal, settings.time_signal_before);
        if marks(&self.settings) != marks(&old) {
            self.wait_for_mark();
        }
        let units = self.settings.units.resolve();
        if units != old.units.resolve() {
            for worker in &mut self.workers {
                worker.send(ToProvider::Units(units));
            }
        }
        let looks = |settings: &Settings| {
            let (accent, font) = (settings.accent.clone(), settings.font.clone());
            (accent, font, settings.decks.clone())
        };
        if looks(&self.settings) != looks(&old) {
            self.on_all(|daemon| {
                daemon.paint_all();
                daemon.draw_menu();
            });
        }
        self.settings_of_sky_changed();
        self.change_standby(&old);
        self.change_notices(&old.notices);
        self.mark_closed_used();
        self.tell(&Told::Settings(self.settings.clone()));
        self.show_tray();
        Ok(())
    }

    fn reply(&self, connection: u64, id: u64, result: Result<Value, String>) {
        let result = match result {
            Ok(value) => Outcome::Ok(value),
            Err(error) => Outcome::Error(error),
        };
        if let Some(connection) = self.connections.get(&connection) {
            connection.output.send(&Message::Reply { id, result });
        }
    }

    fn try_sound(&mut self, connection: u64, id: u64, settings: &Value) {
        // The old one ends first, so that nobody hears two.
        self.trial = None;
        let events = self.events.clone();
        let alarm = alarms::try_out(settings, move |result| {
            // This can be the thread that reads the events, which must not wait for itself.
            let answer = Event::Answered(connection, id, result.map(|()| Value::Null));
            if let Err(TrySendError::Full(answer)) = events.try_send(answer) {
                thread::spawn(move || {
                    let _ = events.send(answer);
                });
            }
        });
        self.trial = alarm.map(|alarm| (connection, alarm));
    }

    /// Reading all fonts or icon packs takes too long for this thread.
    fn answer_later(&self, connection: u64, id: u64, call: &Call) {
        let events = self.events.clone();
        let is_for_icons = *call == Call::ReloadIcons;
        let work = move || {
            let result = if is_for_icons {
                usrdeck_render::reload_icon_packs();
                let _ = events.send(Event::IconsReloaded);
                Ok(Value::Null)
            } else {
                serde_json::to_value(usrdeck_render::font_families())
                    .map_err(|error| error.to_string())
            };
            let _ = events.send(Event::Answered(connection, id, result));
        };
        let thread = std::thread::Builder::new().name("answer".into());
        if let Err(error) = thread.spawn(work) {
            self.reply(
                connection,
                id,
                Err(format!("cannot start a thread: {error}")),
            );
        }
    }

    fn subscribe(&mut self, number: u64) {
        if let Some(connection) = self.connections.get_mut(&number) {
            connection.is_subscribed = true;
            connection.desk = Some(self.desk.number);
        }
        self.arrange_all();
        self.tell_decks();
        if let Some(connection) = self.connections.get(&number) {
            self.tell_everything(&connection.output);
        }
    }

    /// `reload` leaves new plugins behind, also when it fails.
    fn reload_plugins<T>(&mut self, reload: impl FnOnce(&mut dyn Plugins) -> T) -> T {
        // Their items go back to placeholders until the new ones are there.
        let (old, kept) = std::mem::take(&mut self.workers)
            .into_iter()
            .partition(|worker| worker.is_plugin || self.bundle.is_running(&worker.name));
        self.workers = kept;
        self.arrange_all();
        let until = Instant::now() + STOP;
        for worker in old {
            // The new one has to hear again who listens to it.
            self.api.stopped(&worker.name);
            self.scripts_stopped(&worker.name);
            let _: bool = worker.stop(until);
        }
        let result = reload(&mut *self.plugins);
        self.add_plugins();
        self.tell_actions();
        self.arrange_all();
        self.tell_soundboards();
        self.tell_plugins();
        result
    }
}

/// A thread that writes down which pictures are in use. Losing that costs nothing.
fn remember_used(store: Pictures) -> Option<Sender<BTreeSet<String>>> {
    let (sender, names) = channel::<BTreeSet<String>>();
    let work = move || {
        while let Ok(mut all) = names.recv() {
            all.extend(names.try_iter().flatten());
            let _ = store.mark_used(&all);
        }
    };
    let thread = std::thread::Builder::new().name("pictures".into());
    thread.spawn(work).ok().map(|_| sender)
}

fn keys_of(held: &BTreeMap<u8, Held>, which: impl Fn(&Held) -> bool) -> Vec<u8> {
    let matching = held.iter().filter(|(_, held)| which(held));
    matching.map(|(key, _)| *key).collect()
}

fn provider_of(action: &str) -> &str {
    action.split_once('/').map_or(action, |(name, _)| name)
}
