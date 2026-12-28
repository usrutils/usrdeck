// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! HTML widgets: one page for each item, drawn offscreen and sent when it changed.
//!
//! The pages of one widget with a folder share a process. The code of an item has a process, a
//! network session and files of its own, because every item can have another author.
//!
//! The code of a condition is a page as well, without a picture. Those that talk to no server
//! share one process, because each process takes much more memory than what runs in it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use usrdeck_core::api::MOST_PROFILE;
use usrdeck_core::grant::{DATA, Permission};
use usrdeck_core::ipc::Outcome;
use usrdeck_core::provider::ToProvider;
use webkit6::prelude::*;
use webkit6::{LoadEvent, WebProcessTerminationReason, WebView, glib};

use super::files::{self, Conditions, Files};
use super::frame::Frames;
use super::offscreen::Offscreen;
use super::storage::Storage;
use super::view::Room;
use super::{fetch, say};
use crate::{CustomStart, WidgetStart};

/// A page that did not change for this long is looked at less often.
const CALM: Duration = Duration::from_secs(1);
const LOOK_WHEN_CALM: Duration = Duration::from_millis(100);
/// A hidden page stays open, because people go back and forth between pages of the deck.
const KEEP: Duration = Duration::from_secs(60);
/// Events for a page that is still loading.
const MAX_EARLY: usize = 100;
/// Bytes of one message of a page. Larger ones are not even read.
const MOST_BYTES: usize = MOST_PROFILE + 1024;
/// Messages of one page in a second.
const MOST_MESSAGES: u32 = 200;
/// Bytes of the settings of an item with code. The daemon does not save more.
const MOST_DATA: usize = 256 * 1024;
/// Letters of the three texts together.
const MOST_CODE: usize = 512 * 1024;
/// A page that does not run anything for this long hangs.
const HANGS: Duration = Duration::from_secs(10);
const PING: Duration = Duration::from_secs(2);

pub struct Widgets {
    source: Source,
    storage: PathBuf,
    items: HashMap<String, Known>,
    /// The `Show` of what is on the deck.
    shows: HashMap<String, ToProvider>,
}

type Known = Rc<RefCell<Item>>;

/// Where the pages come from.
enum Source {
    Folder {
        start: WidgetStart,
        servers: Vec<String>,
        room: Room,
    },
    /// What the user allowed for the code of an item: its hash and the servers.
    Code {
        start: CustomStart,
        granted: HashMap<String, (String, Vec<String>)>,
        /// For the conditions without servers, while there are any.
        shared: Option<(Conditions, Room)>,
    },
}

struct Item {
    id: String,
    page: Offscreen,
    /// The page of an item with code has it for itself.
    _room: Option<Room>,
    /// With this hash the user allowed the code. Empty for a widget with a folder.
    hash: String,
    /// All settings of an item with code. The page only knows and changes `DATA`.
    code: Option<Value>,
    servers: Vec<String>,
    storage: Rc<RefCell<Storage>>,
    frames: Frames,
    /// It has no picture and only answers. This is what it said last.
    condition: Option<Option<Value>>,
    is_shown: bool,
    /// On a dial there is nothing to see.
    is_visible: bool,
    is_loaded: bool,
    /// It hung or took too much memory. The next `Show` starts it again.
    is_stopped: bool,
    /// Scripts that wait for the page.
    early: Vec<String>,
    /// The time between two frames.
    pause: Duration,
    last_change: Instant,
    /// When the page did something that we asked for.
    answered: Instant,
    messages: (Instant, u32),
    timer: Option<glib::SourceId>,
}

fn servers_of(permissions: &[Permission]) -> Vec<String> {
    let servers = permissions
        .iter()
        .filter_map(|permission| match permission {
            Permission::Network(server) => Some(server.clone()),
            _ => None,
        });
    servers.collect()
}

fn data_of(settings: &Value) -> Value {
    settings.get(DATA).cloned().unwrap_or_else(|| json!({}))
}

fn new_pause(frames: u32) -> Duration {
    Duration::from_secs(1) / frames.clamp(1, 60)
}

impl Widgets {
    pub fn folder(start: WidgetStart, storage: PathBuf) -> Self {
        let room = Room::new(Files::Folder(start.folder.clone()), &[]);
        Self::new(
            Source::Folder {
                start,
                servers: Vec::new(),
                room,
            },
            storage,
        )
    }

    pub fn code(start: CustomStart, storage: PathBuf) -> Self {
        let source = Source::Code {
            start,
            granted: HashMap::new(),
            shared: None,
        };
        Self::new(source, storage)
    }

    fn new(source: Source, storage: PathBuf) -> Self {
        // The size of a widget is in pixels of the deck, whatever the desktop uses.
        if let Some(settings) = webkit6::gtk::Settings::default() {
            settings.set_gtk_xft_dpi(96 * 1024);
        }
        Self {
            source,
            storage,
            items: HashMap::new(),
            shows: HashMap::new(),
        }
    }

    pub fn tell(&mut self, message: ToProvider) {
        match message {
            ToProvider::Granted {
                item,
                hash,
                permissions,
            } => self.granted(item, hash, &permissions),
            ToProvider::Show { ref item, .. } => {
                self.shows.insert(item.clone(), message.clone());
                self.show(&message);
            }
            ToProvider::Watch { id, settings, .. } => self.watch(&id, &settings),
            ToProvider::Unwatch { id } => {
                self.items.remove(&id);
                self.close_shared();
                if let Source::Code { granted, .. } = &mut self.source {
                    granted.remove(&id);
                }
            }
            ToProvider::Hide { item } => {
                self.shows.remove(&item);
                if let Some(known) = self.items.get(&item) {
                    known.borrow_mut().show(false);
                }
            }
            ToProvider::Settings { item, settings } => {
                if let Some(ToProvider::Show { settings: old, .. }) = self.shows.get_mut(&item) {
                    old.clone_from(&settings);
                }
                let shown = self.for_page(&settings);
                if let Some(known) = self.items.get(&item) {
                    let mut open = known.borrow_mut();
                    if let Some(code) = &mut open.code {
                        *code = settings;
                    }
                }
                self.event(&item, "settings", &shown);
            }
            ToProvider::KeyDown { item } => self.event(&item, "keydown", &json!({})),
            ToProvider::KeyUp { item } => self.event(&item, "keyup", &json!({})),
            ToProvider::DialTurn {
                item,
                dial,
                steps,
                pressed,
            } => {
                let event = json!({"dial": dial, "steps": steps, "pressed": pressed});
                self.event(&item, "turn", &event);
            }
            ToProvider::DialDown { item, dial } => {
                self.event(&item, "dialdown", &json!({"dial": dial}));
            }
            ToProvider::DialUp { item, dial } => {
                self.event(&item, "dialup", &json!({"dial": dial}));
            }
            ToProvider::Tap { item, x, y, long } => {
                self.event(&item, "tap", &json!({"x": x, "y": y, "long": long}));
            }
            ToProvider::Swipe { item, from, to } => {
                let place = |(x, y): (u32, u32)| json!({"x": x, "y": y});
                let event = json!({"from": place(from), "to": place(to)});
                self.event(&item, "swipe", &event);
            }
            ToProvider::Reply {
                id,
                item: Some(item),
                result,
            } => {
                let result = match result {
                    Outcome::Ok(value) => Ok(value),
                    Outcome::Error(error) => Err(error),
                };
                if let Some(known) = self.items.get(&item) {
                    known.borrow_mut().reply(id, result);
                }
            }
            ToProvider::Event {
                item: Some(item),
                topic,
                event,
            } => {
                let event = json!({"topic": topic, "event": event});
                self.event(&item, "topic", &event);
            }
            _ => {}
        }
        self.close_old();
    }

    fn granted(&mut self, item: Option<String>, hash: String, permissions: &[Permission]) {
        let new = servers_of(permissions);
        match (&mut self.source, item) {
            (Source::Code { granted, .. }, Some(item)) => {
                let is_same = |known: &Known| {
                    let known = known.borrow();
                    known.hash == hash && known.servers == new
                };
                // Other code, or other rules for it, means another page. `Show` comes after this.
                if self.items.get(&item).is_some_and(|known| !is_same(known)) {
                    self.items.remove(&item);
                }
                granted.insert(item, (hash, new));
            }
            (
                Source::Folder {
                    start,
                    servers,
                    room,
                },
                None,
            ) if *servers != new => {
                *room = Room::new(Files::Folder(start.folder.clone()), &new);
                *servers = new;
                self.items.clear();
                for show in self.shows.values().cloned().collect::<Vec<_>>() {
                    self.show(&show);
                }
            }
            _ => {}
        }
    }

    fn show(&mut self, message: &ToProvider) {
        let ToProvider::Show {
            item,
            settings,
            place,
            width,
            height,
            ..
        } = message
        else {
            return;
        };
        let (width, height) = (*width, *height);
        let shown = self.for_page(settings);
        let is_visible = width > 0 && height > 0;
        if self
            .items
            .get(item)
            .is_some_and(|known| known.borrow().is_stopped)
        {
            self.items.remove(item);
        }
        if let Some(known) = self.items.get(item) {
            let mut open = known.borrow_mut();
            open.page.resize(width, height);
            open.is_visible = is_visible;
            if let Some(code) = &mut open.code {
                code.clone_from(settings);
            }
            open.run("size", &json!({"width": width, "height": height}));
            open.run("settings", &shown);
            open.show(true);
            drop(open);
            look_again(known);
            return;
        }
        let about = json!({"place": place, "width": width, "height": height, "settings": shown});
        let slot: Rc<RefCell<Weak<RefCell<Item>>>> = Rc::default();
        let own = slot.clone();
        let hear = move |text: &str| {
            let item = own.borrow().upgrade();
            if let Some(item) = item {
                receive(&item, text);
            }
        };
        let (room, view, servers, hash, code, frames) = match &self.source {
            Source::Folder {
                start,
                servers,
                room,
            } => {
                let mut others = self
                    .items
                    .values()
                    .filter(|other| !other.borrow().is_stopped);
                let other = others.next().map(|other| other.borrow().page.view.clone());
                let view = room.open(&about, other.as_ref(), files::HOST, hear);
                let frames = start.frames_per_second;
                (None, view, servers.clone(), String::new(), None, frames)
            }
            Source::Code { start, granted, .. } => {
                // The daemon never shows code without it, but this must not depend on that.
                let Some((hash, servers)) = granted.get(item).cloned() else {
                    eprintln!("{item} is not allowed to run");
                    return;
                };
                // Like all settings, a text that nobody changed is not in there.
                let text = |key: &str, usual: &str| {
                    let text = settings.get(key).and_then(Value::as_str);
                    text.unwrap_or(usual).to_owned()
                };
                let html = text("html", &start.html);
                let (css, js) = (text("css", &start.css), text("js", &start.js));
                if html.len() + css.len() + js.len() > MOST_CODE {
                    fail(item, "The code is longer than 512 KiB");
                    return;
                }
                let room = Room::new(Files::Code { html, css, js }, &servers);
                let view = room.open(&about, None, files::HOST, hear);
                let code = Some(settings.clone());
                (Some(room), view, servers, hash, code, 30)
            }
        };
        let page = Offscreen::new(view, width, height);
        let now = Instant::now();
        let known = Rc::new(RefCell::new(Item {
            id: item.clone(),
            page,
            _room: room,
            hash,
            code,
            servers,
            storage: Rc::new(RefCell::new(Storage::new(&self.storage, item))),
            frames: Frames::default(),
            condition: None,
            is_shown: true,
            is_visible,
            is_loaded: false,
            is_stopped: false,
            early: Vec::new(),
            pause: new_pause(frames),
            last_change: now,
            answered: now,
            messages: (now, 0),
            timer: None,
        }));
        *slot.borrow_mut() = Rc::downgrade(&known);
        follow(&known);
        watch(&known);
        let start = files::root(files::HOST) + "index.html";
        known.borrow().page.view.load_uri(&start);
        self.items.insert(item.clone(), known);
    }

    /// Starts the code of a condition.
    fn watch(&mut self, id: &str, settings: &Value) {
        self.items.remove(id);
        let data = data_of(settings);
        let Source::Code {
            start,
            granted,
            shared,
        } = &mut self.source
        else {
            return;
        };
        let Some((hash, servers)) = granted.get(id).cloned() else {
            return tell_state(id, &Value::Null, Some("nobody allowed this code yet"));
        };
        let js = settings.get("js").and_then(Value::as_str);
        let js = js.unwrap_or(&start.condition).to_owned();
        if js.len() > MOST_CODE {
            return tell_state(id, &Value::Null, Some("the code is longer than 512 KiB"));
        }
        let about = json!({"place": "condition", "width": 0, "height": 0, "settings": data});
        let slot: Rc<RefCell<Weak<RefCell<Item>>>> = Rc::default();
        let own = slot.clone();
        let hear = move |text: &str| {
            let item = own.borrow().upgrade();
            if let Some(item) = item {
                receive(&item, text);
            }
        };
        let (room, view, host) = if servers.is_empty() {
            let (scripts, room) = shared.get_or_insert_with(|| {
                let scripts = Conditions::default();
                let room = Room::new(Files::Conditions(scripts.clone()), &[]);
                (scripts, room)
            });
            let host = scripts.add(js);
            let mut others = self.items.values().filter(|other| {
                let other = other.borrow();
                other.condition.is_some() && other._room.is_none() && !other.is_stopped
            });
            let other = others.next().map(|other| other.borrow().page.view.clone());
            let view = room.open(&about, other.as_ref(), &host, hear);
            scripts.allow(&host, &view);
            (None, view, host)
        } else {
            let (html, css) = (String::new(), String::new());
            let room = Room::new(Files::Code { html, css, js }, &servers);
            let view = room.open(&about, None, files::HOST, hear);
            (Some(room), view, files::HOST.to_owned())
        };
        let page = Offscreen::new(view, 1, 1);
        let now = Instant::now();
        let known = Rc::new(RefCell::new(Item {
            id: id.into(),
            page,
            _room: room,
            hash,
            code: Some(settings.clone()),
            servers,
            storage: Rc::new(RefCell::new(Storage::new(&self.storage, id))),
            frames: Frames::default(),
            condition: Some(None),
            is_shown: true,
            is_visible: false,
            is_loaded: false,
            is_stopped: false,
            early: Vec::new(),
            pause: CALM,
            last_change: now,
            answered: now,
            messages: (now, 0),
            timer: None,
        }));
        *slot.borrow_mut() = Rc::downgrade(&known);
        follow(&known);
        watch(&known);
        let start = files::root(&host) + "index.html";
        known.borrow().page.view.load_uri(&start);
        self.items.insert(id.into(), known);
    }

    /// The process ends with its last condition.
    fn close_shared(&mut self) {
        let is_shared = |item: &Known| {
            let item = item.borrow();
            item.condition.is_some() && item._room.is_none()
        };
        if !self.items.values().any(is_shared)
            && let Source::Code { shared, .. } = &mut self.source
        {
            *shared = None;
        }
    }

    fn event(&self, item: &str, name: &str, event: &Value) {
        if let Some(known) = self.items.get(item) {
            known.borrow_mut().run(name, event);
            look_again(known);
        }
    }

    /// What `usrdeck.settings` is: with the defaults, or only the part that belongs to the page.
    fn for_page(&self, settings: &Value) -> Value {
        match &self.source {
            Source::Folder { start, .. } => {
                let mut all: Map<String, Value> = start.defaults.clone();
                if let Value::Object(settings) = settings {
                    all.extend(settings.clone());
                }
                Value::Object(all)
            }
            Source::Code { .. } => data_of(settings),
        }
    }

    /// Closes pages that were hidden long ago.
    pub fn close_old(&mut self) {
        let is_needed = |item: &Known| {
            let item = item.borrow();
            item.is_shown || item.last_change.elapsed() < KEEP
        };
        let old = self.items.iter().filter(|(_, item)| !is_needed(item));
        for id in old.map(|(id, _)| id.clone()).collect::<Vec<_>>() {
            self.items.remove(&id);
            // The daemon sends it again before the next `Show`.
            if let Source::Code { granted, .. } = &mut self.source {
                granted.remove(&id);
            }
        }
    }
}

fn tell_state(id: &str, value: &Value, message: Option<&str>) {
    say(&json!({"type": "state", "id": id, "value": value, "message": message}));
}

fn fail(item: &str, message: &str) {
    say(&json!({"type": "failed", "item": item, "message": message}));
    say(&json!({"type": "console", "item": item, "level": "error", "text": message}));
}

/// A message of the script in the page. The page can send anything here, so nothing in it is
/// trusted, and who sent it comes from us.
fn receive(item: &Known, text: &str) {
    let id = item.borrow().id.clone();
    {
        let mut open = item.borrow_mut();
        if open.messages.0.elapsed() >= Duration::from_secs(1) {
            open.messages = (Instant::now(), 0);
        }
        open.messages.1 += 1;
        if open.messages.1 > MOST_MESSAGES {
            if open.messages.1 == MOST_MESSAGES + 1 {
                let text = "The page sends too much, some of it is left out";
                say(&json!({"type": "console", "item": id, "level": "warning", "text": text}));
            }
            return;
        }
    }
    if text.len() > MOST_BYTES {
        let text = "A message of the page was larger than 1 MiB and is left out";
        say(&json!({"type": "console", "item": id, "level": "error", "text": text}));
        return;
    }
    let Ok(Value::Object(mut message)) = serde_json::from_str::<Value>(text) else {
        return;
    };
    let number = message.get("id").and_then(Value::as_u64);
    let kind = message.remove("type");
    let kind = kind.as_ref().and_then(Value::as_str);
    let is_condition = item.borrow().condition.is_some();
    match (kind, number) {
        (Some("state"), _) if is_condition => {
            let value = message.remove("value").filter(Value::is_boolean);
            let value = value.unwrap_or_default();
            let text = message.get("message").and_then(Value::as_str);
            let state = Some(json!([value, text]));
            let mut open = item.borrow_mut();
            // Many ask again and again, and only changes matter.
            if open.condition.as_ref() != Some(&state) {
                open.condition = Some(state);
                tell_state(&id, &value, text);
            }
        }
        // There is nothing on the deck that could show it, and nothing to save it in.
        (Some("state" | "settings" | "done" | "failed"), _) if is_condition => {}
        (Some("console"), _) => {
            let level = message.get("level").and_then(Value::as_str);
            let level = level
                .filter(|level| ["warning", "error"].contains(level))
                .unwrap_or("log");
            let text = message.get("text").and_then(Value::as_str);
            let mut text = text.unwrap_or_default().to_owned();
            // The other two files have lines as well.
            if let Some(file) = message.get("file").and_then(Value::as_str)
                && !["", "script.js"].contains(&file)
            {
                text = format!("{file}: {text}");
            }
            let place = |key: &str| {
                let number = message.get(key).and_then(Value::as_u64);
                number.and_then(|number| u32::try_from(number).ok())
            };
            say(&json!({
                "type": "console", "item": id, "level": level, "text": text,
                "line": place("line"), "column": place("column"),
            }));
        }
        (Some("settings"), _) => {
            let new = message.remove("settings").unwrap_or_default();
            let mut open = item.borrow_mut();
            let settings = match &mut open.code {
                // Never the code, whatever the page calls it.
                Some(code) => {
                    // Nobody changed anything yet.
                    if code.is_null() {
                        *code = json!({});
                    }
                    if !code.is_object() {
                        return;
                    }
                    if new.to_string().len() > MOST_DATA {
                        let text = "The settings are larger than 256 KiB and are not saved";
                        say(&json!({
                            "type": "console", "item": id, "level": "error", "text": text,
                        }));
                        return;
                    }
                    code[DATA] = new;
                    code.clone()
                }
                None => new,
            };
            say(&json!({"type": "settings", "item": id, "settings": settings}));
        }
        (Some("done"), _) => say(&json!({"type": "done", "item": id})),
        (Some("failed"), _) => {
            let text = message.get("message").and_then(Value::as_str);
            let text = text.unwrap_or_default();
            say(&json!({"type": "failed", "item": id, "message": text}));
        }
        (Some("call"), Some(number)) => {
            let call = message.remove("call").unwrap_or_default();
            say(&json!({"type": "call", "id": number, "item": id, "call": call}));
        }
        (Some("storage"), Some(number)) => {
            let storage = item.borrow().storage.clone();
            let result = storage.borrow_mut().answer(&message);
            item.borrow_mut().reply(number, result);
        }
        (Some("fetch"), Some(number)) => {
            let servers = item.borrow().servers.clone();
            let weak = Rc::downgrade(item);
            glib::spawn_future_local(async move {
                let result = fetch::answer(message, servers).await;
                if let Some(item) = weak.upgrade() {
                    item.borrow_mut().reply(number, result);
                }
            });
        }
        _ => {}
    }
}

fn follow(item: &Known) {
    let view = item.borrow().page.view.clone();
    let weak = Rc::downgrade(item);
    view.connect_load_changed(move |_, event| {
        let Some(item) = weak.upgrade() else {
            return;
        };
        if event == LoadEvent::Finished {
            let mut open = item.borrow_mut();
            open.is_loaded = true;
            for script in std::mem::take(&mut open.early) {
                open.evaluate(&script);
            }
            drop(open);
            look_again(&item);
        }
    });
    let weak = Rc::downgrade(item);
    view.connect_web_process_terminated(move |_, reason| {
        let Some(item) = weak.upgrade() else {
            return;
        };
        let is_folder = item.borrow().code.is_none();
        match reason {
            WebProcessTerminationReason::TerminatedByApi => {}
            WebProcessTerminationReason::ExceededMemoryLimit => {
                stop(&item, "The page took too much memory and was stopped");
            }
            _ if is_folder => {
                // The plugin host starts all of it again.
                eprintln!("the page crashed");
                std::process::exit(1);
            }
            _ => stop(&item, "The page crashed"),
        }
    });
}

/// Asks the page again and again whether it still runs.
fn watch(item: &Known) {
    let weak = Rc::downgrade(item);
    glib::timeout_add_local(PING, move || {
        let Some(item) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        if item.borrow().is_stopped {
            return glib::ControlFlow::Break;
        }
        if item.borrow().answered.elapsed() > HANGS {
            let view = item.borrow().page.view.clone();
            stop(
                &item,
                "The page did not respond for 10 seconds and was stopped",
            );
            view.terminate_web_process();
            return glib::ControlFlow::Break;
        }
        let weak = weak.clone();
        let view: WebView = item.borrow().page.view.clone();
        let cancel = webkit6::gio::Cancellable::NONE;
        view.evaluate_javascript("0", None, None, cancel, move |_| {
            if let Some(item) = weak.upgrade() {
                item.borrow_mut().answered = Instant::now();
            }
        });
        glib::ControlFlow::Continue
    });
}

/// Ends a page that cannot go on, and says so on the deck.
fn stop(item: &Known, why: &str) {
    let mut open = item.borrow_mut();
    if std::mem::replace(&mut open.is_stopped, true) {
        return;
    }
    if let Some(timer) = open.timer.take() {
        timer.remove();
    }
    if open.condition.is_some() {
        let text = why;
        say(&json!({"type": "console", "item": open.id, "level": "error", "text": text}));
        return tell_state(&open.id, &Value::Null, Some(why));
    }
    let (width, height) = open.page.size();
    let area = json!({"x": 4, "y": 0, "width": width - 8, "height": height});
    say(
        &json!({"type": "draw", "item": open.id, "drawing": {"shapes": [{
            "type": "text", "area": area, "text": "Stopped", "size": 22,
            "color": "#ff6b6b", "align": "center",
        }]}}),
    );
    fail(&open.id, why);
}

/// Looks for a new frame soon, and goes on with it.
fn look_again(item: &Known) {
    let mut open = item.borrow_mut();
    open.last_change = Instant::now();
    if let Some(timer) = open.timer.take() {
        timer.remove();
    }
    plan(item, &mut open);
}

fn plan(item: &Known, open: &mut Item) {
    if !open.is_shown || !open.is_visible || !open.is_loaded || open.is_stopped {
        return;
    }
    let is_calm = open.last_change.elapsed() > CALM;
    let pause = if is_calm {
        open.pause.max(LOOK_WHEN_CALM)
    } else {
        open.pause
    };
    let weak = Rc::downgrade(item);
    open.timer = Some(glib::timeout_add_local_once(pause, move || {
        let Some(item) = weak.upgrade() else {
            return;
        };
        let mut open = item.borrow_mut();
        open.timer = None;
        open.send_frame();
        plan(&item, &mut open);
    }));
}

impl Item {
    fn run(&mut self, name: &str, event: &Value) {
        let script = format!("__usrdeck({name:?}, {event})");
        if self.is_loaded {
            self.evaluate(&script);
        } else if self.early.len() < MAX_EARLY {
            self.early.push(script);
        }
    }

    /// The answer to a question with this number.
    fn reply(&mut self, id: u64, result: Result<Value, String>) {
        let reply = match result {
            Ok(value) => json!({"id": id, "ok": value}),
            Err(error) => json!({"id": id, "error": error}),
        };
        self.evaluate(&format!("__usrdeck(\"reply\", {reply})"));
    }

    fn evaluate(&self, script: &str) {
        let done = |result: Result<_, glib::Error>| {
            if let Err(error) = result {
                eprintln!("{error}");
            }
        };
        let view = &self.page.view;
        view.evaluate_javascript(script, None, None, webkit6::gio::Cancellable::NONE, done);
    }

    fn show(&mut self, is_shown: bool) {
        self.is_shown = is_shown;
        self.page.show(is_shown);
        self.last_change = Instant::now();
        if is_shown {
            self.frames.forget();
        } else if let Some(timer) = self.timer.take() {
            timer.remove();
        }
    }

    fn send_frame(&mut self) {
        let texture = self.page.picture();
        let Some(source) = texture.and_then(|texture| self.frames.next(texture)) else {
            return;
        };
        self.last_change = Instant::now();
        let (width, height) = self.page.size();
        say(&json!({
            "type": "draw",
            "item": self.id,
            "drawing": {"shapes": [{
                "type": "image",
                "area": {"x": 0, "y": 0, "width": width, "height": height},
                "source": source,
            }]},
        }));
    }
}

impl Drop for Item {
    fn drop(&mut self) {
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
    }
}
