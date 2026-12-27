// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The thread of the provider: when it asks the server, the search, and the items.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Map, Value};
use usrdeck_builtin::dress::Dress;
use usrdeck_builtin::pen::Pen;
use usrdeck_builtin::worker::{Event, Out, number, spawn, switch, text};
use usrdeck_builtin::{Apis, change, fields};
use usrdeck_core::action;
use usrdeck_core::model::Look;
use usrdeck_core::provider::{FromProvider, Options, ToProvider};
use usrdeck_core::units::{TimeStyle, Units};

use crate::place::Place;
use crate::report::{Report, Reports};
use crate::service::{self, Found, Problem, Server};
use crate::view::{self, Scene, VIEWS, View};

pub const APIS: Apis = &[
    (
        "now",
        "The weather at the place in the settings of the plugin: temperature, high and low of \
         today, rain and wind. In °C, mm and km/h. It does not say where the place is",
    ),
    (
        "hours",
        "The next hours, each with its time in seconds since 1970",
    ),
    ("days", "Today and the next days"),
    (
        "change",
        "Event: there is new weather. It has the same as now",
    ),
];

const NO_PLACE: &str = "Choose a place in the settings";
/// So many names that came with items are searched for at once.
const MOST_NAMES: usize = 5;
/// A sleeping computer does not count the time, so nothing waits longer than this in one go.
const LONGEST: i64 = 5 * 60;

/// How often it asks. Shorter in tests.
pub struct Pace {
    /// Seconds between two requests for a place.
    pub every: i64,
    /// Seconds until the next try, from the first to all later ones.
    pub again: [i64; 4],
    /// Seconds after the server had too many requests.
    pub busy: i64,
    /// Without a new letter, until a name is searched for.
    pub typing: Duration,
    /// Until a new address of the server is used, so no half address is.
    pub address: Duration,
    /// Until an item shows again what the user chose.
    pub back: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            every: 15 * 60,
            again: [60, 5 * 60, 15 * 60, 60 * 60],
            busy: 60 * 60,
            typing: Duration::from_millis(800),
            address: Duration::from_secs(3),
            back: Duration::from_secs(30),
        }
    }
}

/// From the threads that wait for the server. The number says whether anybody still wants it.
pub enum Own {
    Report(u64, String, Result<Report, Problem>),
    Found(u64, Result<Found, Problem>),
}

/// A place that somebody wants to see.
struct Source {
    /// When to ask, in seconds since 1970.
    due: i64,
    tries: usize,
    problem: Option<Problem>,
}

struct Turn {
    from: View,
    back: bool,
    at: Instant,
}

struct Item {
    settings: Value,
    place: action::Place,
    width: u32,
    height: u32,
    look: Look,
    shown: Instant,
    /// When something in it has moved.
    due: Option<Instant>,
    view: View,
    /// When it came to this view.
    since: Instant,
    turn: Option<Turn>,
}

pub struct Engine {
    out: Out,
    own: Sender<Event<Own>>,
    pace: Pace,
    reports: Reports,
    items: HashMap<String, Item>,
    units: Units,
    sources: HashMap<String, Source>,
    /// The place that is asked for now.
    asking: Option<String>,
    /// Answers with another number are from a server that is not used any more.
    round: u64,
    /// Nothing is asked before, in seconds since 1970.
    pause: i64,

    // The settings of the plugin.
    values: Map<String, Value>,
    has_values: bool,
    chosen: Option<Place>,
    server: Result<Server, Problem>,
    new_server: Option<Instant>,
    options: Options,

    // The search.
    /// The names to search for, and when.
    search: Option<(Instant, Vec<String>)>,
    /// The names that are searched for now or were the last ones. Empty after an answer.
    wanted: Vec<String>,
    /// Their places come after those in `found`, and do not replace them.
    is_more: bool,
    /// The names that `found` belongs to.
    listed: Vec<String>,
    /// All names that need no search until somebody opens the settings again.
    searched: Vec<String>,
    /// Somebody has the settings of the plugin or of an item open.
    is_looked_at: bool,
    searches: u64,
    found: Vec<(String, String)>,
    note: String,
    /// The long names of places, by their settings.
    labels: HashMap<String, String>,

    // Pages and other plugins.
    listened: bool,
    waiting: Vec<(u64, String)>,
    told: Option<Value>,
}

/// Seconds since 1970.
fn clock() -> i64 {
    let time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    time.map_or(0, |time| time.as_secs() as i64)
}

impl Item {
    fn is_turning(&self) -> bool {
        text(&self.settings, "show", "now") == "turns"
    }

    fn views(&self) -> Vec<View> {
        let is_on = |view: &View| {
            let key = format!("turn-{}", view.id());
            !self.is_turning() || switch(&self.settings, &key, true)
        };
        let views: Vec<View> = VIEWS.into_iter().filter(is_on).collect();
        if views.is_empty() {
            vec![View::Now]
        } else {
            views
        }
    }

    fn first(&self) -> View {
        let views = self.views();
        let show = text(&self.settings, "show", "now");
        let chosen = views.iter().find(|view| view.id() == show);
        *chosen.unwrap_or(&views[0])
    }

    fn go(&mut self, view: View, back: bool, now: Instant) {
        self.since = now;
        if view != self.view {
            self.turn = Some(Turn {
                from: self.view,
                back,
                at: now,
            });
            self.view = view;
        }
    }

    fn step(&mut self, steps: i32, now: Instant) {
        let views = self.views();
        let at = views.iter().position(|view| *view == self.view);
        let to = (at.unwrap_or(0) as i32 + steps).rem_euclid(views.len() as i32);
        self.go(views[to as usize], steps < 0, now);
    }

    /// When it goes to another view by itself.
    fn next_view(&self, pace: &Pace) -> Option<Instant> {
        if !self.is_turning() {
            return (self.view != self.first()).then(|| self.since + pace.back);
        }
        let seconds = number(&self.settings, "seconds", 10.0).clamp(0.0, 3600.0);
        let is_on = seconds >= 1.0 && self.views().len() > 1;
        is_on.then(|| self.since + Duration::from_secs_f64(seconds))
    }
}

impl Engine {
    pub fn new(out: Out, own: Sender<Event<Own>>, file: PathBuf, pace: Pace) -> Self {
        Self {
            out,
            own,
            pace,
            reports: Reports::load(file),
            items: HashMap::new(),
            units: Units::default().resolve(),
            sources: HashMap::new(),
            asking: None,
            round: 0,
            pause: 0,
            values: Map::new(),
            has_values: false,
            chosen: None,
            server: Server::read("", service::FORECAST),
            new_server: None,
            options: Options::default(),
            search: None,
            wanted: Vec::new(),
            is_more: false,
            listed: Vec::new(),
            searched: Vec::new(),
            is_looked_at: false,
            searches: 0,
            found: Vec::new(),
            note: String::new(),
            labels: HashMap::new(),
            listened: false,
            waiting: Vec::new(),
            told: None,
        }
    }

    pub fn run(mut self, inbox: Receiver<Event<Own>>) {
        self.tell();
        loop {
            let event = match self.next(Instant::now()) {
                Some(next) => inbox.recv_timeout(next.saturating_duration_since(Instant::now())),
                None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            let now = Instant::now();
            match event {
                Ok(Event::Host(message)) => self.host(*message, now),
                Ok(Event::Own(Own::Report(round, key, result))) => self.answer(round, key, result),
                Ok(Event::Own(Own::Found(search, result))) => self.finds(search, result),
                Err(RecvTimeoutError::Timeout) => self.wake(now),
                Ok(Event::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            }
            self.fetch();
            self.serve_pages();
            self.tell();
        }
    }

    fn next(&self, now: Instant) -> Option<Instant> {
        let items = self.items.values();
        let views = items.clone().filter_map(|item| item.next_view(&self.pace));
        let moves = items.filter_map(|item| item.due);
        let search = self.search.as_ref().map(|(at, _)| *at);
        let own = views.chain(moves).chain(search).chain(self.new_server);
        own.chain(self.next_request(now)).min()
    }

    /// When to look again whether it is time to ask, and whether an hour is over.
    fn next_request(&self, now: Instant) -> Option<Instant> {
        let wall = clock();
        let needed = self.needed();
        let dues = needed.iter().map(|place| {
            let source = self.sources.get(&place.key());
            source.map_or(0, |source| source.due.max(self.pause))
        });
        let wait = match dues.min()? {
            due if self.asking.is_none() && self.server.is_ok() => (due - wall).clamp(1, LONGEST),
            _ => LONGEST,
        };
        Some(now + Duration::from_secs(wait as u64))
    }

    fn wake(&mut self, now: Instant) {
        if self.search.as_ref().is_some_and(|(at, _)| now >= *at)
            && let Some((_, names)) = self.search.take()
        {
            self.start_search(names);
        }
        if self.new_server.is_some_and(|at| now >= at) {
            self.take_server();
        }
        for item in self.items.values_mut() {
            if item.next_view(&self.pace).is_some_and(|at| now >= at) {
                if item.is_turning() {
                    item.step(1, now);
                } else {
                    item.go(item.first(), true, now);
                }
            }
        }
        self.draw_all();
    }

    // The server.

    fn place_of(&self, item: &Item) -> Option<Place> {
        match text(&item.settings, "place", "") {
            "" => self.chosen.clone(),
            place => Place::read(place),
        }
    }

    /// The places that somebody sees or listens to now.
    fn needed(&self) -> Vec<Place> {
        let shown = self.items.values().filter_map(|item| self.place_of(item));
        let is_asked = self.listened || !self.waiting.is_empty();
        let asked = self.chosen.clone().filter(|_| is_asked);
        shown.chain(asked).collect()
    }

    fn fetch(&mut self) {
        let wall = clock();
        // Somebody has set the clock back.
        if self.pause > wall + self.pace.busy {
            self.pause = 0;
        }
        let longest = self.pace.again.into_iter().fold(self.pace.every, i64::max);
        let mut next: Option<(i64, Place)> = None;
        for place in self.needed() {
            let key = place.key();
            let last = self.reports.get(&key).map(|report| report.at);
            let source = self.sources.entry(key).or_insert(Source {
                due: last.map_or(0, |at| at + self.pace.every),
                tries: 0,
                problem: None,
            });
            if source.due > wall + longest {
                source.due = wall;
            }
            if source.due <= wall && next.as_ref().is_none_or(|(due, _)| source.due < *due) {
                next = Some((source.due, place));
            }
        }
        let Some((_, place)) = next else {
            return;
        };
        let Ok(server) = self.server.clone() else {
            return;
        };
        if self.asking.is_some() || self.pause > wall {
            return;
        }
        self.asking = Some(place.key());
        let (own, round) = (self.own.clone(), self.round);
        spawn("weather-request", move || {
            let result = service::forecast(&server, &place, clock());
            let _ = own.send(Event::Own(Own::Report(round, place.key(), result)));
        });
    }

    fn answer(&mut self, round: u64, key: String, result: Result<Report, Problem>) {
        if round != self.round {
            return;
        }
        self.asking = None;
        let wall = clock();
        let Some(source) = self.sources.get_mut(&key) else {
            return;
        };
        match result {
            Ok(report) => {
                source.due = wall + self.pace.every;
                source.tries = 0;
                source.problem = None;
                self.reports.put(key, report);
            }
            Err(problem) => {
                let last = self.pace.again.len() - 1;
                source.due = wall + self.pace.again[source.tries.min(last)];
                source.tries += 1;
                source.problem = Some(problem);
                if problem == Problem::Busy {
                    self.pause = wall + self.pace.busy;
                }
            }
        }
        self.draw_all();
    }

    fn setting(&self, key: &str) -> &str {
        let value = self.values.get(key).and_then(Value::as_str);
        value.unwrap_or_default().trim()
    }

    fn take_server(&mut self) {
        self.new_server = None;
        let server = Server::read(self.setting("server"), service::FORECAST);
        if server == self.server {
            return;
        }
        self.server = server;
        self.round += 1;
        self.asking = None;
        self.pause = 0;
        for source in self.sources.values_mut() {
            *source = Source {
                due: 0,
                tries: 0,
                problem: None,
            };
        }
    }

    // The search.

    fn look_for(&mut self, name: &str, now: Instant) {
        self.search = None;
        self.searches += 1;
        self.note.clear();
        self.wanted.clear();
        self.is_more = false;
        let name = name.trim();
        self.searched.push(name.into());
        if let Some(place) = Place::typed(name) {
            // Nobody has to be asked for this.
            self.listed = vec![name.into()];
            self.offer(vec![(place.clone(), place.name())]);
        } else if name.chars().count() >= 2 {
            self.search_soon(vec![name.into()], now);
        } else {
            self.listed.clear();
            self.found.clear();
        }
    }

    fn search_soon(&mut self, names: Vec<String>, now: Instant) {
        self.wanted.clone_from(&names);
        self.search = Some((now + self.pace.typing, names));
        self.note = "Searching".into();
    }

    /// Names that nobody typed here, but that came with an item: from `usrdeckctl`, an import or a
    /// copy. They are only searched for while somebody looks, so showing an item sends nothing.
    fn look_for_others(&mut self, now: Instant) {
        if !self.is_looked_at {
            return;
        }
        let items = self.items.values().map(|item| {
            let get = |key| text(&item.settings, key, "");
            (get("place"), get("search"))
        });
        let own = (self.setting("place"), self.setting("search"));
        let open = items.chain([own]).filter(|(place, search)| {
            Place::read(place).is_none() && search.trim().chars().count() >= 2
        });
        let mut names: Vec<String> = open.map(|(_, search)| search.trim().into()).collect();
        names.sort();
        names.dedup();
        names.retain(|name| !self.listed.contains(name));
        names.truncate(MOST_NAMES);
        if names.iter().all(|name| self.searched.contains(name)) {
            return;
        }
        self.searches += 1;
        self.is_more = true;
        self.searched.extend(names.iter().cloned());
        self.search_soon(names, now);
    }

    fn start_search(&mut self, names: Vec<String>) {
        let search = self.searches;
        let server = Server::read(self.setting("search_server"), service::SEARCH);
        let own = self.own.clone();
        spawn("weather-search", move || {
            let result = service::search_all(server, &names);
            let _ = own.send(Event::Own(Own::Found(search, result)));
        });
    }

    fn finds(&mut self, search: u64, result: Result<Found, Problem>) {
        if search != self.searches {
            return;
        }
        let names = std::mem::take(&mut self.wanted);
        match result {
            Ok(found) => {
                if !self.is_more {
                    self.listed.clear();
                }
                self.listed.extend(names);
                self.offer(found);
            }
            Err(problem) => self.note = problem.text().into(),
        }
    }

    fn offer(&mut self, found: Found) {
        if !self.is_more {
            self.found.clear();
        }
        for (place, name) in found {
            let one = (place.setting(), name);
            if !self.found.contains(&one) {
                self.found.push(one);
            }
        }
        let count = self.found.len();
        self.note = match count {
            0 => "No place has this name".into(),
            1 => "Found one place. Choose it here.".into(),
            count => format!("Found {count} places. Choose one here."),
        };
        self.labels.extend(self.found.iter().cloned());
    }

    /// For the settings: what was found, and the places in use.
    fn choices(&self) -> Vec<(String, String)> {
        let used = self.items.values().filter_map(|item| self.place_of(item));
        let used = used.chain(self.chosen.clone()).map(|place| {
            let setting = place.setting();
            let label = self.labels.get(&setting).cloned();
            (setting, label.unwrap_or_else(|| place.name()))
        });
        let mut used: Vec<_> = used.filter(|one| !self.found.contains(one)).collect();
        used.sort();
        used.dedup();
        self.found.iter().cloned().chain(used).collect()
    }

    // What the daemon says.

    fn host(&mut self, message: ToProvider, now: Instant) {
        match message {
            ToProvider::Show {
                item,
                action,
                settings,
                place,
                width,
                height,
                look,
                ..
            } => {
                if action != view::ACTION {
                    self.out.failed(&item, "There is no such action");
                    return;
                }
                let old = self.items.remove(&item);
                let mut shown = Item {
                    settings,
                    place,
                    width,
                    height,
                    look,
                    shown: now,
                    due: None,
                    view: View::Now,
                    since: now,
                    turn: None,
                };
                shown.view = shown.first();
                // It has only moved, or got another title.
                if let Some(old) = old.filter(|old| old.settings == shown.settings) {
                    (shown.view, shown.since) = (old.view, old.since);
                }
                self.items.insert(item.clone(), shown);
                self.look_for_others(now);
                self.out.forget(&item);
                self.draw(&item);
            }
            ToProvider::Hide { item } => {
                self.items.remove(&item);
                self.out.forget(&item);
            }
            ToProvider::Settings { item, settings } => {
                let Some(shown) = self.items.get_mut(&item) else {
                    return;
                };
                let old = std::mem::replace(&mut shown.settings, settings);
                let get = |settings: &Value, key| text(settings, key, "").to_string();
                let is_other = get(&old, "show") != get(&shown.settings, "show");
                if is_other || !shown.views().contains(&shown.view) {
                    shown.view = shown.first();
                    shown.turn = None;
                }
                (shown.since, shown.shown) = (now, now);
                let search = get(&shown.settings, "search");
                if search != get(&old, "search") {
                    self.look_for(&search, now);
                }
                self.draw(&item);
            }
            ToProvider::KeyDown { item }
            | ToProvider::DialDown { item, .. }
            | ToProvider::Tap { item, .. } => self.step(&item, 1, now),
            ToProvider::DialTurn { item, steps, .. } => self.step(&item, steps, now),
            ToProvider::Units(units) => {
                self.units = units.resolve();
                self.draw_all();
            }
            ToProvider::Options { values } => self.set(values, now),
            ToProvider::Ask { id, name, .. } => self.waiting.push((id, name)),
            ToProvider::Listened { is_on } => {
                self.listened = is_on;
                self.told = None;
            }
            ToProvider::LookedAt { is_on } => {
                self.is_looked_at = is_on;
                // The others failed, or the user has searched for something else since.
                if self.wanted.is_empty() {
                    self.searched.clone_from(&self.listed);
                }
                self.look_for_others(now);
            }
            _ => {}
        }
    }

    fn set(&mut self, values: Map<String, Value>, now: Instant) {
        let is_first = !std::mem::replace(&mut self.has_values, true);
        let old = std::mem::replace(&mut self.values, values);
        let is_new = |key: &str| {
            let get = |values: &Map<String, Value>| {
                let value = values.get(key).and_then(Value::as_str);
                value.unwrap_or_default().to_string()
            };
            get(&old) != get(&self.values)
        };
        let (new_server, new_search) = (is_new("server"), is_new("search"));
        self.chosen = Place::read(self.setting("place"));
        if is_first {
            self.take_server();
        } else {
            if new_server {
                self.new_server = Some(now + self.pace.address);
            }
            if new_search {
                let name = self.setting("search").to_string();
                self.look_for(&name, now);
            }
        }
        self.look_for_others(now);
        self.draw_all();
    }

    fn step(&mut self, id: &str, steps: i32, now: Instant) {
        let Some(item) = self.items.get(id) else {
            return;
        };
        let Some(place) = self.place_of(item) else {
            self.out.failed(id, NO_PLACE);
            return;
        };
        if self.report(&place).is_none() {
            if let Some(problem) = self.problem(&place) {
                self.out.failed(id, problem.text());
            }
            return;
        }
        if let Some(item) = self.items.get_mut(id) {
            item.step(steps, now);
        }
        self.draw(id);
    }

    // What people see.

    fn report(&self, place: &Place) -> Option<&Report> {
        let report = self.reports.get(&place.key());
        report.filter(|report| report.is_usable(clock()))
    }

    fn problem(&self, place: &Place) -> Option<Problem> {
        let source = self.sources.get(&place.key());
        let own = source.and_then(|source| source.problem);
        let paused = (self.pause > clock()).then_some(Problem::Busy);
        self.server.as_ref().err().copied().or(own).or(paused)
    }

    fn tell(&mut self) {
        let choices = self.choices();
        self.out.actions(vec![view::info(&choices, &self.note)]);
        let options = self.describe(&choices);
        if options != self.options {
            self.options = options.clone();
            self.out.send(FromProvider::Options(options));
        }
    }

    fn describe(&self, places: &[(String, String)]) -> Options {
        let problem = self.server.as_ref().err().copied();
        let problem = problem.or_else(|| self.sources.values().find_map(|one| one.problem));
        let status = match problem {
            Some(problem) => problem.text(),
            None if self.chosen.is_none() => "No place chosen",
            None => view::CREDIT,
        };
        let mut choices = vec![(String::new(), "None".to_string())];
        choices.extend_from_slice(places);
        let search = fields::text("search", "Find a place", "Name or coordinates");
        let place = fields::choice("place", "Place", &choices);
        let about = if self.note.is_empty() {
            "For all widgets without a place of their own, and for pages"
        } else {
            &self.note
        };
        let server = fields::text("server", "Weather server", service::FORECAST);
        let search_server = fields::text("search_server", "Server for the search", service::SEARCH);
        let credit = format!(
            "{} and names of places by GeoNames, both CC BY 4.0. Free for private use. Then choose \
             the place below.",
            view::CREDIT
        );
        Options {
            status: status.into(),
            is_searching: !self.wanted.is_empty(),
            fields: vec![
                fields::help(fields::note(search, &credit), "weather/#source"),
                fields::note(place, about),
                fields::help(
                    fields::advanced(fields::note(
                        server,
                        "Your own or a paid one. It gets the coordinates of your places. Every \
                         program that you run can read this, also a key in it.",
                    )),
                    "weather/#server",
                ),
                fields::advanced(fields::note(
                    search_server,
                    "It gets the names that you search for",
                )),
            ],
            ..Options::default()
        }
    }

    fn draw_all(&mut self) {
        let items: Vec<String> = self.items.keys().cloned().collect();
        for item in items {
            self.draw(&item);
        }
    }

    fn draw(&mut self, id: &str) {
        let Some(item) = self.items.get(id) else {
            return;
        };
        if item.place == action::Place::Dial || item.width == 0 || item.height == 0 {
            return;
        }
        let now = Instant::now();
        let place = self.place_of(item);
        let new_pen = || {
            let dress = Dress::new(&item.settings, &item.look);
            let mut pen = Pen::new(item.width, item.height).dressed(dress);
            (pen.units, pen.passed) = (self.units, now.saturating_duration_since(item.shown));
            pen
        };
        let mut pen = new_pen();
        let mut is_moving = false;
        match place.as_ref().map(|place| (place, self.report(place))) {
            None => view::notice(&mut pen, "map-pin", "Choose a place"),
            Some((place, None)) => match self.problem(place) {
                Some(problem) => view::notice(&mut pen, "cloud-slash", problem.text()),
                None => view::notice(&mut pen, "cloud", "Loading"),
            },
            Some((place, Some(report))) => {
                let scene = Scene {
                    place: &place.name(),
                    report,
                    time: clock(),
                    twelve: match text(&item.settings, "clock", "system") {
                        "12" => true,
                        "24" => false,
                        _ => TimeStyle::system().twelve,
                    },
                    unit: switch(&item.settings, "unit", false),
                    step: number(&item.settings, "step", 1.0).clamp(1.0, 6.0) as usize,
                };
                view::draw(&mut pen, item.view, &scene);
                let kind = change::kind(text(&item.settings, "change", "fade"));
                if let Some(turn) = &item.turn {
                    let passed = now.saturating_duration_since(turn.at);
                    let part = passed.as_secs_f32() / change::TIME.as_secs_f32();
                    if part < 1.0 && kind != change::kind("none") {
                        let mut old = new_pen();
                        view::draw(&mut old, turn.from, &scene);
                        let new = std::mem::take(&mut pen.drawing);
                        let whole = (pen.width, pen.height);
                        pen.drawing =
                            change::between(old.finish(), new, kind, turn.back, part, whole);
                        pen.wake(change::FRAME);
                        is_moving = true;
                    }
                }
            }
        }
        let next = pen.next;
        self.out.draw(id, pen.finish());
        if let Some(item) = self.items.get_mut(id) {
            item.due = next.map(|next| now + next);
            if !is_moving {
                item.turn = None;
            }
        }
    }

    // Pages and other plugins. They never get the place.

    fn serve_pages(&mut self) {
        if self.waiting.is_empty() && !self.listened {
            return;
        }
        let wall = clock();
        let place = self.chosen.clone();
        let is_near = place.as_ref().is_some_and(|place| {
            let source = self.sources.get(&place.key());
            let is_due = source.is_none_or(|source| source.due <= wall);
            self.server.is_ok() && is_due && self.pause <= wall
        });
        if is_near {
            // The answer of the server is on its way.
            return;
        }
        let report = place.as_ref().and_then(|place| self.report(place));
        for (id, name) in &self.waiting {
            let read = match name.as_str() {
                "now" => Report::now_for_pages,
                "hours" => Report::hours_for_pages,
                "days" => Report::days_for_pages,
                _ => {
                    let problem = format!("The weather plugin does not offer {name}");
                    self.out.answer(*id, Err(problem));
                    continue;
                }
            };
            let problem = || match &place {
                None => "Choose a place in the settings of the weather plugin",
                Some(place) => self.problem(place).unwrap_or(Problem::Odd).text(),
            };
            let result = report.map(|report| read(report, wall));
            self.out.answer(*id, result.ok_or_else(|| problem().into()));
        }
        let state = report.map(|report| report.now_for_pages(wall));
        if self.listened && state.is_some() && self.told != state {
            self.out.emit("change", state.clone().unwrap_or_default());
            self.told = state;
        }
        self.waiting.clear();
    }
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
