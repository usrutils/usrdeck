// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! One plugin in the format of Elgato: its program, its items and its settings windows.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use usrdeck_core::action::Place;
use usrdeck_core::model::DeckInfo;
use usrdeck_core::paths;
use usrdeck_core::provider::{FromProvider, ToProvider};

use super::drawing::{self, Fit};
use super::layout::{Kind, Layout};
use super::manifest::{Action, Manifest, Runner, State};
use super::messages;
use super::pictures;
use super::server::{Link, Server, Told, new_id};
use crate::limits::Pauses;
use crate::manifest::offscreen;
use crate::native::IDLE;
use crate::plugin::{Event, Handle, Shared, web_helper};
use crate::program::{Heard, Launch, Program, reason};

const REGISTER: &str = "registerPlugin";
const REGISTER_PAGE: &str = "registerPropertyInspector";
/// Wine can take a while when it starts for the first time.
const CONNECT: Duration = Duration::from_secs(60);
/// Items that are not on the deck keep their title and state. This many at most.
const MAX_HIDDEN: usize = 1000;
const MAX_URL: usize = 8 * 1024;
/// So that a plugin cannot fill the screen with browser windows.
const BETWEEN_URLS: Duration = Duration::from_millis(500);
/// `target` of titles and pictures: only in the editor, not on the deck.
const SOFTWARE: u64 = 2;

pub fn start(
    manifest: Manifest,
    runner: Runner,
    folder: PathBuf,
    shared: Shared,
    server: Arc<Server>,
    deck: Option<DeckInfo>,
) -> (Handle, Sender<Event>) {
    let (events, inbox) = channel();
    let id = shared.id.clone();
    let own = events.clone();
    let thread = thread::spawn(move || {
        let mut plugin = Plugin {
            globals: read_globals(&shared.id),
            manifest,
            runner,
            folder,
            shared,
            server,
            deck,
            items: HashMap::new(),
            pages: HashMap::new(),
            program: None,
            link: None,
            id: String::new(),
            run: 0,
            pauses: Pauses::default(),
            retry_at: None,
            idle_at: None,
            connect_until: None,
            last_url: None,
            events: own,
        };
        plugin.work(&inbox);
    });
    (Handle::new(id, events.clone(), thread), events)
}

struct Plugin {
    manifest: Manifest,
    runner: Runner,
    folder: PathBuf,
    shared: Shared,
    server: Arc<Server>,
    deck: Option<DeckInfo>,
    /// By the id of the item, which is the `context` of the protocol.
    items: HashMap<String, Item>,
    /// Open settings windows by their id.
    pages: HashMap<String, Page>,
    globals: Value,
    program: Option<Program>,
    /// The connection of the plugin, when it has registered.
    link: Option<Link>,
    /// The registration id of this run.
    id: String,
    run: u64,
    pauses: Pauses,
    retry_at: Option<Instant>,
    idle_at: Option<Instant>,
    connect_until: Option<Instant>,
    last_url: Option<Instant>,
    events: Sender<Event>,
}

struct Item {
    /// Place in `Manifest::actions`.
    action: usize,
    settings: Value,
    place: Place,
    size: (u32, u32),
    is_shown: bool,
    /// The key or dial. A widget over several dials has the one that was used last.
    position: u8,
    state: usize,
    /// What the plugin set, for each state.
    titles: Vec<Option<String>>,
    images: Vec<Option<String>>,
    layout: Option<Layout>,
}

struct Page {
    item: String,
    program: Program,
    link: Option<Link>,
}

impl Item {
    fn new(action: usize, place: Place) -> Self {
        Self {
            action,
            settings: json!({}),
            place,
            size: (0, 0),
            is_shown: false,
            position: 0,
            state: 0,
            titles: Vec::new(),
            images: Vec::new(),
            layout: None,
        }
    }

    fn is_dial(&self) -> bool {
        self.place != Place::Key
    }

    fn controller(&self) -> &'static str {
        if self.is_dial() { "Encoder" } else { "Keypad" }
    }
}

/// Plugins expect an object, also when nothing was set yet.
fn object(value: Value) -> Value {
    if value.is_object() { value } else { json!({}) }
}

fn set(list: &mut Vec<Option<String>>, index: usize, value: Option<String>) {
    if list.len() <= index {
        list.resize(index + 1, None);
    }
    list[index] = value;
}

impl Plugin {
    fn work(&mut self, inbox: &Receiver<Event>) {
        loop {
            let times = [self.retry_at, self.idle_at, self.connect_until];
            let event = match times.into_iter().flatten().min() {
                Some(due) => inbox.recv_timeout(due.saturating_duration_since(Instant::now())),
                None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match event {
                Ok(Event::To(message)) => self.tell(message),
                Ok(Event::Heard(run, Heard::Ended)) if run == self.run => self.ended(),
                Ok(Event::Socket(id, told)) => self.socket(&id, told),
                Ok(Event::PageEnded(id)) => self.close_page(&id),
                Ok(Event::OpenPage {
                    item,
                    action,
                    settings,
                }) => self.open_page(item, &action, settings),
                Ok(Event::Deck(deck)) => self.set_deck(deck),
                Ok(Event::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(Event::Heard(..)) | Err(RecvTimeoutError::Timeout) => {}
            }
            let now = Instant::now();
            if self.connect_until.is_some_and(|until| until <= now) {
                self.end("The program did not connect");
            }
            if self.retry_at.is_some_and(|at| at <= now) {
                self.start();
            }
            if self.idle_at.is_some_and(|at| at <= now) {
                self.stop();
            }
        }
        for id in self.pages.keys().cloned().collect::<Vec<_>>() {
            self.close_page(&id);
        }
        self.stop();
    }

    // The program.

    fn is_needed(&self) -> bool {
        !self.pages.is_empty() || self.items.values().any(|item| item.is_shown)
    }

    /// Starts the program when it is missing, and lets it end some time after it was needed last.
    fn check_need(&mut self) {
        if !self.is_needed() {
            self.retry_at = None;
            if self.program.is_some() && self.idle_at.is_none() {
                self.idle_at = Some(Instant::now() + IDLE);
            }
            return;
        }
        self.idle_at = None;
        if self.program.is_none() && self.retry_at.is_none() {
            self.start();
        }
    }

    fn start(&mut self) {
        self.retry_at = None;
        if self.program.is_some() {
            return;
        }
        let id = match new_id() {
            Ok(id) => id,
            Err(error) => return self.broke(&error.to_string(), Duration::ZERO),
        };
        self.run += 1;
        let launch = self.launch(&id);
        let (run, events) = (self.run, self.events.clone());
        self.server.expect(&id, REGISTER, tell(&id, &events));
        self.id = id;
        let hear = move |heard| {
            let _ = events.send(Event::Heard(run, heard));
        };
        match Program::start(&launch, &self.shared.log, hear) {
            Ok(program) => {
                self.program = Some(program);
                self.connect_until = Some(Instant::now() + CONNECT);
                self.shared.set_running(true);
            }
            Err(error) => {
                let name = launch.program.display();
                self.broke(&format!("{name} does not start: {error}"), Duration::ZERO);
            }
        }
    }

    fn launch(&self, id: &str) -> Launch {
        let is_windows = matches!(self.runner, Runner::Wine(..));
        let version = &self.manifest.version;
        let info = messages::info(&self.shared.id, version, self.deck.as_ref(), is_windows);
        let port = self.server.port.to_string();
        let arguments = [
            "-port",
            &port,
            "-pluginUUID",
            id,
            "-registerEvent",
            REGISTER,
            "-info",
            &info.to_string(),
        ];
        let with = |first: Vec<PathBuf>| {
            let first = first.into_iter().map(PathBuf::into_os_string);
            first.chain(arguments.iter().map(Into::into)).collect()
        };
        let mut launch = Launch {
            folder: self.folder.clone(),
            ..Launch::default()
        };
        match self.runner.clone() {
            Runner::Program(program, first) => {
                launch.program = program;
                launch.arguments = with(first);
            }
            Runner::Wine(wine, path) => {
                launch.program = wine;
                launch.arguments = with(vec![path]);
                launch.environment = vec![("WINEDEBUG", "-all".into())];
            }
            Runner::Page(helper, page) => {
                let start = json!({
                    "mode": "plugin",
                    "folder": self.folder,
                    "page": page,
                    "connect": [port, id, REGISTER, info.to_string()],
                });
                launch.program = helper;
                launch.environment = offscreen();
                launch.first_line = Some(start.to_string());
            }
        }
        launch
    }

    fn forget_program(&mut self) {
        self.server.forget(&self.id);
        self.link = None;
        self.id.clear();
        self.connect_until = None;
        self.run += 1;
        self.shared.set_running(false);
    }

    fn stop(&mut self) {
        self.idle_at = None;
        self.retry_at = None;
        self.forget_program();
        if let Some(program) = self.program.take() {
            program.stop();
        }
    }

    fn broke(&mut self, problem: &str, ran: Duration) {
        self.forget_program();
        self.shared.set_problem(Some(problem.into()));
        let pause = self.pauses.next(ran);
        if self.is_needed() {
            self.retry_at = Some(Instant::now() + pause);
        }
    }

    fn end(&mut self, problem: &str) {
        if let Some(mut program) = self.program.take() {
            let ran = program.started.elapsed();
            program.collect();
            self.broke(problem, ran);
        }
    }

    fn ended(&mut self) {
        if let Some(mut program) = self.program.take() {
            let ran = program.started.elapsed();
            let status = program.collect();
            self.broke(&reason(status), ran);
        }
    }

    // Connections.

    fn socket(&mut self, id: &str, told: Told) {
        if id == self.id {
            match told {
                Told::Open(link) => {
                    self.link = Some(link);
                    self.connect_until = None;
                    self.shared.set_problem(None);
                    self.greet();
                }
                Told::Text(message) => self.receive(&message, None),
                Told::Closed => self.end("The program closed its connection"),
            }
        } else if let Some(page) = self.pages.get_mut(id) {
            let item = page.item.clone();
            match told {
                Told::Open(link) => {
                    page.link = Some(link);
                    self.item_event("propertyInspectorDidAppear", &item, None);
                }
                Told::Text(message) => self.receive(&message, Some(&item)),
                Told::Closed => self.close_page(id),
            }
        }
    }

    fn send(&mut self, message: &Value) {
        if self.link.as_ref().is_some_and(|link| !link.send(message)) {
            self.end("The program does not read its messages");
        }
    }

    fn send_to_pages(&self, item: Option<&str>, message: &Value) {
        let pages = self.pages.values();
        for page in pages.filter(|page| item.is_none_or(|item| page.item == item)) {
            if let Some(link) = &page.link {
                link.send(message);
            }
        }
    }

    /// Tells a program that just connected what is there.
    fn greet(&mut self) {
        self.tell_deck();
        let shown = self.items.iter().filter(|(_, item)| item.is_shown);
        for id in shown.map(|(id, _)| id.clone()).collect::<Vec<_>>() {
            self.appear(&id);
        }
        let open = self.pages.values().filter(|page| page.link.is_some());
        for id in open.map(|page| page.item.clone()).collect::<Vec<_>>() {
            self.item_event("propertyInspectorDidAppear", &id, None);
        }
    }

    fn tell_deck(&mut self) {
        if let Some(deck) = &self.deck {
            let message = json!({
                "event": "deviceDidConnect",
                "device": deck.id,
                "deviceInfo": messages::device(deck),
            });
            self.send(&message);
        }
    }

    fn set_deck(&mut self, deck: Option<DeckInfo>) {
        if deck == self.deck {
            return;
        }
        if let Some(old) = std::mem::replace(&mut self.deck, deck) {
            self.send(&json!({"event": "deviceDidDisconnect", "device": old.id}));
        }
        self.tell_deck();
    }

    // Events of the deck.

    fn find_action(&self, action: &str) -> Option<usize> {
        let uuid = action.split_once('/').map_or(action, |(_, uuid)| uuid);
        let mut actions = self.manifest.actions.iter();
        actions.position(|action| action.uuid == uuid)
    }

    fn action(&self, item: &Item) -> &Action {
        &self.manifest.actions[item.action]
    }

    /// The payload that most events have.
    fn payload(&self, item: &Item) -> Value {
        let columns = self.deck.as_ref().map_or(1, |deck| deck.columns.max(1));
        let (column, row) = if item.is_dial() {
            (item.position, 0)
        } else {
            (item.position % columns, item.position / columns)
        };
        let mut payload = json!({
            "controller": item.controller(),
            "coordinates": {"column": column, "row": row},
            "isInMultiAction": false,
            "resources": {},
            "settings": item.settings,
        });
        if self.action(item).states.len() > 1 {
            payload["state"] = item.state.into();
        }
        payload
    }

    fn event(&self, name: &str, id: &str, payload: Option<Value>) -> Option<Value> {
        let item = self.items.get(id)?;
        let mut message = json!({
            "event": name,
            "action": self.action(item).uuid,
            "context": id,
            "device": messages::device_id(self.deck.as_ref()),
        });
        if let Some(payload) = payload {
            message["payload"] = payload;
        }
        Some(message)
    }

    fn item_event(&mut self, name: &str, id: &str, payload: Option<Value>) {
        if let Some(message) = self.event(name, id, payload) {
            self.send(&message);
        }
    }

    /// Sends an event with the usual payload and something more.
    fn full_event(&mut self, name: &str, id: &str, more: Value) {
        let Some(item) = self.items.get(id) else {
            return;
        };
        let mut payload = self.payload(item);
        if let (Some(payload), Value::Object(more)) = (payload.as_object_mut(), more) {
            payload.extend(more);
        }
        self.item_event(name, id, Some(payload));
    }

    fn appear(&mut self, id: &str) {
        self.full_event("willAppear", id, json!({}));
        self.tell_title(id);
    }

    fn tell_title(&mut self, id: &str) {
        let Some(item) = self.items.get(id) else {
            return;
        };
        let state = self.action(item).states.get(item.state);
        let or = |text: Option<&String>, usual: &str| match text {
            Some(text) if !text.is_empty() => text.clone(),
            _ => usual.into(),
        };
        let more = json!({
            "title": self.title(item),
            "titleParameters": {
                "fontFamily": "",
                "fontSize": state.and_then(|state| state.font_size.get()).unwrap_or(12.0),
                "fontStyle": or(state.map(|state| &state.font_style), ""),
                "fontUnderline": false,
                "showTitle": state.is_none_or(|state| state.show_title != Some(false)),
                "titleAlignment": or(state.map(|state| &state.title_alignment), "bottom"),
                "titleColor": or(state.map(|state| &state.title_color), "#ffffff"),
            },
        });
        self.full_event("titleParametersDidChange", id, more);
    }

    fn tell(&mut self, message: ToProvider) {
        match message {
            ToProvider::Show {
                item,
                action,
                settings,
                place,
                position,
                width,
                height,
                look: _,
            } => {
                let Some(action) = self.find_action(&action) else {
                    let problem = format!("The plugin has no action {action}");
                    self.shared.log.add(&format!("usrdeck: {problem}"));
                    return;
                };
                // A title or icon of the user is nothing that the plugin has to know.
                let is_known = |known: &Item| {
                    known.is_shown
                        && known.action == action
                        && known.place == place
                        && known.position == position
                        && known.size == (width, height)
                        && known.settings == object(settings.clone())
                };
                if self.items.get(&item).is_some_and(is_known) {
                    return;
                }
                // It moved, and plugins only learn the new place when it appears again.
                if self.items.get(&item).is_some_and(|known| known.is_shown) {
                    self.full_event("willDisappear", &item, json!({}));
                }
                let known = self.items.entry(item.clone());
                let known = known.or_insert_with(|| Item::new(action, place));
                if known.action != action || known.is_dial() != (place != Place::Key) {
                    *known = Item::new(action, place);
                }
                known.settings = object(settings);
                known.place = place;
                known.position = position;
                known.size = (width, height);
                known.is_shown = true;
                if known.is_dial() && known.layout.is_none() {
                    let encoder = self.manifest.actions[action].encoder.as_ref();
                    let name = encoder.map(|encoder| encoder.layout.clone());
                    let name = name.filter(|name| !name.is_empty());
                    self.set_layout(&item, name.as_deref().unwrap_or("$X1"));
                }
                self.draw(&item);
                self.appear(&item);
                self.check_need();
            }
            ToProvider::Hide { item } => {
                match self.items.get_mut(&item) {
                    Some(known) if known.is_shown => known.is_shown = false,
                    _ => return,
                }
                self.full_event("willDisappear", &item, json!({}));
                if self.items.len() > MAX_HIDDEN {
                    self.forget_hidden();
                }
                self.check_need();
            }
            ToProvider::Settings { item, settings } => {
                let settings = object(settings);
                match self.items.get_mut(&item) {
                    // Changes of the plugin come back here.
                    Some(known) if known.settings != settings => known.settings = settings,
                    _ => return,
                }
                self.full_event("didReceiveSettings", &item, json!({}));
                self.tell_pages_settings(&item, None);
            }
            ToProvider::KeyDown { item } => self.full_event("keyDown", &item, json!({})),
            ToProvider::KeyUp { item } => {
                self.next_state(&item);
                self.full_event("keyUp", &item, json!({}));
            }
            ToProvider::DialTurn {
                item,
                dial,
                steps,
                pressed,
            } => {
                self.set_dial(&item, dial);
                let more = json!({"ticks": steps, "pressed": pressed});
                self.full_event("dialRotate", &item, more);
            }
            ToProvider::DialDown { item, dial } => {
                self.set_dial(&item, dial);
                self.full_event("dialDown", &item, json!({}));
            }
            ToProvider::DialUp { item, dial } => {
                self.set_dial(&item, dial);
                self.full_event("dialUp", &item, json!({}));
            }
            ToProvider::Tap { item, x, y, long } => {
                if let Some(known) = self.items.get(&item) {
                    let (x, y) = Fit::new(known.size.0, known.size.1).back(x, y);
                    let more = json!({"tapPos": [x, y], "hold": long});
                    self.full_event("touchTap", &item, more);
                }
            }
            // The format has no swipes.
            ToProvider::Swipe { .. } => {}
            ToProvider::Page { item, message } => {
                self.item_event("sendToPlugin", &item, Some(message));
            }
            // The format does not know them.
            _ => {}
        }
    }

    fn set_dial(&mut self, id: &str, dial: u8) {
        if let Some(item) = self.items.get_mut(id) {
            item.position = dial;
        }
    }

    /// Keys with two states change them by themselves, unless the plugin does it.
    fn next_state(&mut self, id: &str) {
        let Some(item) = self.items.get_mut(id) else {
            return;
        };
        let action = &self.manifest.actions[item.action];
        if action.states.len() > 1 && !action.disable_automatic_states {
            item.state = (item.state + 1) % action.states.len();
            self.draw(id);
        }
    }

    fn forget_hidden(&mut self) {
        let pages = &self.pages;
        self.items
            .retain(|id, item| item.is_shown || pages.values().any(|page| &page.item == id));
    }

    // Messages of the plugin and its settings pages.

    /// `page` is the item of the settings page that sent it.
    fn receive(&mut self, message: &Value, page: Option<&str>) {
        let event = message["event"].as_str().unwrap_or_default();
        let context = page.or_else(|| message["context"].as_str());
        let id = context.unwrap_or_default().to_owned();
        let payload = &message["payload"];
        match event {
            "setGlobalSettings" => return self.set_globals(payload, page.is_some()),
            "getGlobalSettings" => {
                let mut answer = self.globals_message();
                if let Some(number) = message.get("id") {
                    answer["id"] = number.clone();
                }
                match page {
                    Some(item) => self.send_to_pages(Some(item), &answer),
                    None => self.send(&answer),
                }
                return;
            }
            "logMessage" => {
                let text = payload["message"].as_str().unwrap_or_default();
                return self.shared.log.add(text);
            }
            "openUrl" => return self.open_url(payload["url"].as_str().unwrap_or_default()),
            _ => {}
        }
        if !self.items.contains_key(&id) {
            return;
        }
        match event {
            "getSettings" => {
                let number = message.get("id");
                if page.is_some() {
                    self.tell_pages_settings(&id, number);
                } else {
                    self.tell_settings(&id, number);
                }
            }
            "setSettings" => self.set_settings(&id, object(payload.clone()), page.is_some()),
            "sendToPlugin" if page.is_some() => {
                self.item_event("sendToPlugin", &id, Some(payload.clone()));
            }
            _ if page.is_some() => self.unknown(event),
            "sendToPropertyInspector" => {
                let name = "sendToPropertyInspector";
                if let Some(message) = self.event(name, &id, Some(payload.clone())) {
                    self.send_to_pages(Some(&id), &message);
                }
            }
            "setTitle" => self.set_title(&id, payload),
            "setImage" => self.set_image(&id, payload),
            "setState" => self.set_state(&id, payload),
            "setFeedback" => {
                let layout = self
                    .items
                    .get_mut(&id)
                    .and_then(|item| item.layout.as_mut());
                if let (Some(layout), Some(feedback)) = (layout, payload.as_object()) {
                    layout.change(feedback);
                    self.draw(&id);
                }
            }
            "setFeedbackLayout" => {
                self.set_layout(&id, payload["layout"].as_str().unwrap_or_default());
                self.draw(&id);
            }
            "showOk" => self.shared.send(FromProvider::Done { item: id }),
            "showAlert" => self.shared.send(FromProvider::Failed {
                item: id,
                message: format!("{} reports a problem", self.manifest.name),
            }),
            // Only an explanation for the editor of Elgato.
            "setTriggerDescription" => {}
            _ => self.unknown(event),
        }
    }

    fn unknown(&self, event: &str) {
        let event: String = event.chars().take(60).collect();
        let log = &self.shared.log;
        log.add(&format!("usrdeck: {event} is not supported"));
    }

    fn tell_settings(&mut self, id: &str, number: Option<&Value>) {
        if let Some(message) = self.settings_message(id, number) {
            self.send(&message);
        }
    }

    fn tell_pages_settings(&self, id: &str, number: Option<&Value>) {
        if let Some(message) = self.settings_message(id, number) {
            self.send_to_pages(Some(id), &message);
        }
    }

    fn settings_message(&self, id: &str, number: Option<&Value>) -> Option<Value> {
        let payload = self.payload(self.items.get(id)?);
        let mut message = self.event("didReceiveSettings", id, Some(payload))?;
        if let Some(number) = number {
            message["id"] = number.clone();
        }
        Some(message)
    }

    /// The other side hears about it.
    fn set_settings(&mut self, id: &str, settings: Value, is_from_page: bool) {
        let Some(item) = self.items.get_mut(id) else {
            return;
        };
        if item.settings != settings {
            item.settings.clone_from(&settings);
            self.shared.send(FromProvider::Settings {
                item: id.into(),
                settings,
            });
        }
        if is_from_page {
            self.tell_settings(id, None);
        } else {
            self.tell_pages_settings(id, None);
        }
    }

    fn globals_message(&self) -> Value {
        json!({"event": "didReceiveGlobalSettings", "payload": {"settings": self.globals}})
    }

    fn set_globals(&mut self, settings: &Value, is_from_page: bool) {
        let settings = object(settings.clone());
        if settings != self.globals {
            self.globals = settings;
            if let Err(error) = write_globals(&self.shared.id, &self.globals) {
                let log = &self.shared.log;
                log.add(&format!("usrdeck: the settings are not saved: {error}"));
            }
        }
        let message = self.globals_message();
        if is_from_page {
            self.send(&message);
        } else {
            self.send_to_pages(None, &message);
        }
    }

    fn open_url(&mut self, url: &str) {
        let start = url.to_ascii_lowercase();
        let is_web = start.starts_with("https://") || start.starts_with("http://");
        let is_soon = self.last_url.is_some_and(|at| at.elapsed() < BETWEEN_URLS);
        if !is_web || url.len() > MAX_URL || is_soon {
            let log = &self.shared.log;
            return log.add("usrdeck: an address was not opened");
        }
        self.last_url = Some(Instant::now());
        let mut command = Command::new("xdg-open");
        command.arg(url).stdin(Stdio::null()).stdout(Stdio::null());
        match command.stderr(Stdio::null()).spawn() {
            Ok(mut child) => {
                thread::spawn(move || child.wait());
            }
            Err(error) => self.shared.log.add(&format!("usrdeck: xdg-open: {error}")),
        }
    }

    // What the items show.

    /// For which states a message is, or nothing if it is not for the deck.
    fn states(&self, id: &str, payload: &Value) -> Vec<usize> {
        let Some(item) = self.items.get(id) else {
            return Vec::new();
        };
        let count = self.action(item).states.len().max(1);
        match payload["state"].as_u64() {
            _ if payload["target"].as_u64() == Some(SOFTWARE) => Vec::new(),
            Some(state) if (state as usize) < count => vec![state as usize],
            Some(_) => Vec::new(),
            None => (0..count).collect(),
        }
    }

    fn set_title(&mut self, id: &str, payload: &Value) {
        let title = payload["title"].as_str().map(str::to_owned);
        let states = self.states(id, payload);
        let Some(item) = self.items.get_mut(id).filter(|_| !states.is_empty()) else {
            return;
        };
        for state in states {
            set(&mut item.titles, state, title.clone());
        }
        if let Some(layout) = &mut item.layout {
            let feedback = Map::from_iter([("title".into(), title.unwrap_or_default().into())]);
            if layout.has("title", Kind::Text) {
                layout.change(&feedback);
            }
        }
        self.draw(id);
    }

    fn set_image(&mut self, id: &str, payload: &Value) {
        let image = payload["image"].as_str().filter(|image| !image.is_empty());
        let states = self.states(id, payload);
        let Some(item) = self.items.get_mut(id).filter(|_| !states.is_empty()) else {
            return;
        };
        if let Some(layout) = &mut item.layout {
            let encoder = self.manifest.actions[item.action].encoder.as_ref();
            let usual = encoder.map(|encoder| encoder.icon.as_str());
            let image = image.or(usual).unwrap_or_default();
            if layout.has("icon", Kind::Pixmap) {
                layout.change(&Map::from_iter([("icon".into(), image.into())]));
            }
        }
        for state in states {
            set(&mut item.images, state, image.map(str::to_owned));
        }
        self.draw(id);
    }

    fn set_state(&mut self, id: &str, payload: &Value) {
        let Some(item) = self.items.get_mut(id) else {
            return;
        };
        let count = self.manifest.actions[item.action].states.len();
        let state = payload["state"].as_u64().map(|state| state as usize);
        if let Some(state) = state.filter(|state| *state < count && *state != item.state) {
            item.state = state;
            self.draw(id);
        }
    }

    /// Keeps what is shown when it is the same layout again.
    fn set_layout(&mut self, id: &str, name: &str) {
        let Some(item) = self.items.get(id) else {
            return;
        };
        if item
            .layout
            .as_ref()
            .is_some_and(|layout| layout.name == name)
        {
            return;
        }
        let mut layout = match Layout::load(&self.folder, name) {
            Ok(layout) => layout,
            Err(problem) => return self.shared.log.add(&format!("usrdeck: {problem}")),
        };
        let action = self.action(item);
        let mut first = Map::new();
        let is_empty = |key: &str| {
            let part = layout.parts.iter().find(|part| part.key == key);
            part.is_some_and(|part| part.values.get("value").is_none())
        };
        let title = self.title(item);
        if !title.is_empty() && layout.has("title", Kind::Text) {
            first.insert("title".into(), title.into());
        } else if is_empty("title") {
            first.insert("title".into(), action.name.as_str().into());
        }
        if is_empty("icon") {
            let own = item.images.get(item.state).cloned().flatten();
            let encoder = action.encoder.as_ref().map(|encoder| &encoder.icon);
            let usual = encoder.filter(|icon| !icon.is_empty()).map(String::as_str);
            let usual = usual.unwrap_or_else(|| action.icon(&self.manifest));
            first.insert("icon".into(), own.unwrap_or_else(|| usual.into()).into());
        }
        layout.change(&first);
        if let Some(item) = self.items.get_mut(id) {
            item.layout = Some(layout);
        }
    }

    fn title(&self, item: &Item) -> String {
        let own = item.titles.get(item.state).cloned().flatten();
        own.unwrap_or_else(|| {
            let state = self.action(item).states.get(item.state);
            state.map(|state| state.title.clone()).unwrap_or_default()
        })
    }

    fn draw(&self, id: &str) {
        let Some(item) = self.items.get(id) else {
            return;
        };
        let (width, height) = item.size;
        // A dial without a widget shows nothing.
        if !item.is_shown || width == 0 || height == 0 || item.place == Place::Dial {
            return;
        }
        let action = self.action(item);
        let drawing = match (&item.layout, item.is_dial()) {
            (Some(layout), true) => {
                let encoder = action.encoder.as_ref();
                let background =
                    encoder.and_then(|encoder| pictures::file(&self.folder, &encoder.background));
                drawing::strip(layout, background, Fit::new(width, height), &self.folder)
            }
            _ => {
                let state: Option<&State> = action.states.get(item.state);
                let own = item.images.get(item.state).cloned().flatten();
                let image = own
                    .and_then(|image| pictures::source(&self.folder, &image))
                    .or_else(|| pictures::file(&self.folder, &state?.image));
                drawing::key(image, &self.title(item), state, item.size)
            }
        };
        self.shared.send(FromProvider::Draw {
            item: id.into(),
            drawing,
        });
    }

    // Settings windows.

    fn open_page(&mut self, item: String, action: &str, settings: Value) {
        if let Some(page) = self.pages.values().find(|page| page.item == item) {
            page.program.send(r#"{"do":"present"}"#.into());
            return;
        }
        let failed = |plugin: &Self, item: String, message: String| {
            plugin.shared.log.add(&format!("usrdeck: {message}"));
            plugin.shared.send(FromProvider::Failed { item, message });
        };
        let Some(action) = self.find_action(action) else {
            let message = format!("The plugin has no action {action}");
            return failed(self, item, message);
        };
        let info = &self.manifest.actions[action];
        let Some(page) = info.page(&self.manifest, &self.folder) else {
            let message = "This action has no settings page".into();
            return failed(self, item, message);
        };
        let place = if info.is_for(Place::Key) {
            Place::Key
        } else {
            Place::Strip
        };
        // The item can be on a page of the deck that was not open yet.
        let known = self.items.entry(item.clone());
        let known = known.or_insert_with(|| Item::new(action, place));
        if !known.is_shown {
            known.settings = object(settings);
        }
        let (id, helper) = match (new_id(), web_helper()) {
            (Ok(id), Ok(helper)) => (id, helper),
            (Err(error), _) => return failed(self, item, error.to_string()),
            (_, Err(problem)) => return failed(self, item, problem),
        };
        let about = json!({
            "action": self.manifest.actions[action].uuid,
            "context": item,
            "device": messages::device_id(self.deck.as_ref()),
            "payload": self.payload(&self.items[&item]),
        });
        let version = &self.manifest.version;
        let info = messages::info(&self.shared.id, version, self.deck.as_ref(), false);
        let port = self.server.port.to_string();
        let start = json!({
            "mode": "settings",
            "folder": self.folder,
            "page": page,
            "title": self.manifest.actions[action].name,
            "size": self.manifest.window_size(),
            "connect": [port, id, REGISTER_PAGE, info.to_string(), about.to_string()],
        });
        let launch = Launch {
            program: helper,
            folder: self.folder.clone(),
            first_line: Some(start.to_string()),
            ..Launch::default()
        };
        let events = self.events.clone();
        self.server.expect(&id, REGISTER_PAGE, tell(&id, &events));
        let own = id.clone();
        let hear = move |heard| {
            if matches!(heard, Heard::Ended) {
                let _ = events.send(Event::PageEnded(own.clone()));
            }
        };
        match Program::start(&launch, &self.shared.log, hear) {
            Ok(program) => {
                let page = Page {
                    item,
                    program,
                    link: None,
                };
                self.pages.insert(id, page);
                self.check_need();
            }
            Err(error) => {
                self.server.forget(&id);
                let message = format!("{} does not start: {error}", launch.program.display());
                failed(self, item, message);
            }
        }
    }

    fn close_page(&mut self, id: &str) {
        self.server.forget(id);
        let Some(page) = self.pages.remove(id) else {
            return;
        };
        if page.link.is_some() {
            self.item_event("propertyInspectorDidDisappear", &page.item, None);
        }
        page.program.stop();
        self.check_need();
    }
}

fn tell(id: &str, events: &Sender<Event>) -> impl Fn(Told) + Send + 'static {
    let (id, events) = (id.to_owned(), events.clone());
    move |told| {
        let _ = events.send(Event::Socket(id.clone(), told));
    }
}

/// Global settings belong to the plugin and not to an item, so they are in no profile.
fn globals_path(id: &str) -> PathBuf {
    paths::config().join("plugins").join(format!("{id}.json"))
}

fn read_globals(id: &str) -> Value {
    let text = fs::read_to_string(globals_path(id)).unwrap_or_default();
    object(serde_json::from_str(&text).unwrap_or_default())
}

/// Plugins keep passwords in it, so nobody else may read it.
fn write_globals(id: &str, settings: &Value) -> std::io::Result<()> {
    let path = globals_path(id);
    let new = path.with_extension("json.new");
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut options = fs::OpenOptions::new();
    let options = options.write(true).create(true).truncate(true).mode(0o600);
    options
        .open(&new)?
        .write_all(settings.to_string().as_bytes())?;
    fs::rename(new, path)
}
