// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The providers `spotify` and `tidal`. They work with every player that knows MPRIS, and each
//! starts with the one of its service.

pub mod bus;
pub mod cover;
mod dj;
mod page;
mod pausing;
mod scene;
mod service;
pub mod state;
pub mod tones;
mod view;
mod watch;

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use serde_json::Value;
use usrdeck_core::action::{ActionInfo, Field, MenuHint, Place, Suggestion};
use usrdeck_core::model::Look;
use usrdeck_core::provider::{Outbox, Provider, ToProvider};

use crate::builtin::run;
use crate::builtin::volume::{level_fields, stepped};
use crate::dress::{self, Dress, Level, Long};
use crate::equalizer::{self, Paint};
use crate::fields;
use crate::known::Known;
use crate::listen::{self, Ear, Source};
use crate::pen::{ACCENT, FAINT, Pen, TEXT};
use crate::worker::{Event, Number, Out, Worker, number, spawn, switch, text};
use bus::{Bus, News, Order};
use page::Pages;
pub use scene::Scene as Song;
use scene::{Art, Change, Scene, Shown};
pub use service::{SPOTIFY, Service, TIDAL};
use state::{Player, Players};
use tones::Tones;
use view::Touch;
pub use view::cover_behind;
pub use watch::Watch;

pub use page::{SPOTIFY_APIS, TIDAL_APIS};

/// A new track belongs to an order to go back for this long.
const BACK: Duration = Duration::from_secs(3);
/// Until the next try when the bus is gone.
const AGAIN: Duration = Duration::from_secs(5);
/// A shorter swipe was meant as a tap.
const SWIPE: u32 = 30;
/// Bars of a player that pauses need no more time to fall.
const FALLS: Duration = Duration::from_millis(900);

pub enum Own {
    News(Number, News),
    Cover(String, Option<(String, Option<Tones>)>),
    /// It is loud again, so the bars behind this item move.
    Heard(String),
}

fn infos(service: &Service, known: &Known) -> Vec<ActionInfo> {
    let name = service.name;
    let mut options = known.options(&[]);
    // The other plugin or a condition may have seen them.
    options.retain(|(value, _)| !service.owns(value) && value != "any");
    let first = [(service.id, name), ("any", "The one that plays")];
    options.splice(
        0..0,
        first.map(|(value, label)| (value.into(), label.into())),
    );
    let player = || fields::choice("player", "Player", &options);
    let action = |id: &str, title, icon, places: &[Place], note, more: Vec<Field>| {
        let mut settings = vec![player()];
        settings.extend(more);
        fields::action(
            &format!("{}/{id}", service.id),
            title,
            name,
            icon,
            places,
            note,
            settings,
        )
    };
    let step = || {
        fields::note(
            fields::number("step", "Volume step", 5, (1, 25, 1)),
            "In percent, for each step of the dial",
        )
    };
    let mut settings = dial_fields();
    settings.extend([
        fields::switch("animate", "Animate song changes", false),
        pauses(),
        fields::switch("left", "Show time left", false),
        dress::scrolling_field(),
    ]);
    let behind = [
        ("none", "None"),
        ("cover", "Cover"),
        ("equalizer", "Visualizer"),
        ("both", "Cover and visualizer"),
    ];
    settings.push(fields::note(
        fields::choice("behind", "Background", &behind),
        "The visualizer moves with the sound of this player",
    ));
    let one = ("progress", "Like the progress");
    settings.extend(equalizer::color_fields(one, true).map(|field| {
        // The shape and the strength are under Advanced, but this is what most people look for.
        match field.only {
            None => fields::only_any(field, "behind", &["equalizer", "both"]),
            Some(_) => field,
        }
    }));
    let drift = || service.has_dj.then(drift);
    settings.extend(dress::progress_fields());
    settings.extend(equalizer::fields().map(fields::advanced));
    settings.extend(drift());
    settings.push(fields::advanced(step()));
    let mut now = action(
        "now",
        "Now playing",
        "music-notes",
        &[Place::Strip, Place::Dial],
        "Tap to pause, swipe for another track, tap the bar to seek. A dial changes the volume. Turned while pressed, it moves in the track.",
        settings,
    );
    now.width = 400;
    now.turns_pressed = true;
    let button = |id: &str, title: &str, icon: &str| Suggestion {
        action: format!("{}/{id}", service.id),
        settings: Value::Null,
        title: title.into(),
        icon: format!("ph-bold:{icon}"),
    };
    now.menu = Some(MenuHint {
        left: button("previous", "Previous", "skip-back"),
        right: button("next", "Next", "skip-forward"),
        is_on: true,
    });
    let mut cover_fields = dial_fields();
    cover_fields.push(pauses());
    cover_fields.extend(drift());
    let mut cover = action(
        "cover",
        "Cover",
        "vinyl-record",
        fields::PICTURES,
        "Shows the cover. Press to play or pause. A dial changes the volume. Turned while pressed, it moves in the track.",
        cover_fields,
    );
    cover.turns_pressed = true;
    let mut play_fields = vec![
        fields::switch("cover", "Cover behind the icon", true),
        pauses(),
    ];
    play_fields.extend(drift());
    let starts = format!("Starts {name} when it is not running");
    let presses = [("up", "Louder"), ("down", "Quieter")];
    vec![
        now,
        action(
            "play",
            "Play or pause",
            "play-pause",
            fields::ALL,
            &starts,
            play_fields,
        ),
        action(
            "next",
            "Next track",
            "skip-forward",
            fields::ALL,
            "Skips to the next track",
            vec![],
        ),
        action(
            "previous",
            "Previous track",
            "skip-back",
            fields::ALL,
            "Goes back to the start or the track before",
            vec![],
        ),
        action(
            "shuffle",
            "Shuffle",
            "shuffle",
            fields::ALL,
            "Green when it is on",
            vec![],
        ),
        action(
            "repeat",
            "Repeat",
            "repeat",
            fields::ALL,
            "Goes from off to all tracks to one track",
            vec![],
        ),
        action(
            "volume",
            "Volume of the player",
            "speaker-high",
            fields::ALL,
            "The volume in the player, not the one of the system",
            level_fields(&presses),
        ),
        cover,
    ]
}

/// What a dial does, for the actions that show the track.
fn dial_fields() -> Vec<Field> {
    let turns = [
        ("volume", "Volume"),
        ("track", "Next or previous track"),
        ("seek", "Place in the track"),
    ];
    let pressed = [
        ("seek", "Place in the track"),
        ("same", "The same as without pressing"),
    ];
    vec![
        fields::choice("turn", "Turning the dial", &turns),
        fields::advanced(fields::choice(
            "pressed",
            "Turning it while pressed",
            &pressed,
        )),
        fields::advanced(fields::note(
            fields::number("seconds", "Seconds for each step", 5, (1, 60, 1)),
            "For the place in the track. Quick turns go further",
        )),
    ]
}

/// The dial below an item is down.
struct Held {
    is_turned: bool,
}

struct Item {
    /// Whose player it means at first.
    service: &'static Service,
    /// The part after the slash.
    action: String,
    settings: Value,
    place: Place,
    width: u32,
    height: u32,
    /// What it showed before, and how it moves on from there.
    scene: Scene,
    ear: Option<Hearing>,
    held: Option<Held>,
    look: Look,
    /// Shown, or changed by the user.
    since: Instant,
    /// When it looks different without any news.
    due: Option<Instant>,
}

impl Item {
    fn player(&self) -> &str {
        text(&self.settings, "player", self.service.id)
    }

    fn dress(&self) -> Dress {
        let mut dress = Dress::new(&self.settings, &self.look);
        if self.action == "now" && self.settings.get("long").is_none() {
            // The switch from before, which was on.
            dress.long = match switch(&self.settings, "scroll", true) {
                true => Long::Scroll,
                false => Long::Shorten,
            };
        }
        dress
    }
}

impl Item {
    /// A dial can turn while it is pressed, so its press counts when it is let go.
    fn waits_for_release(&self) -> bool {
        matches!(self.action.as_str(), "now" | "cover")
    }

    fn shows_cover(&self) -> bool {
        self.place != Place::Dial
            && match self.action.as_str() {
                "now" | "cover" => true,
                "play" => switch(&self.settings, "cover", true),
                _ => false,
            }
    }
}

/// While Spotify's DJ speaks.
pub fn drift() -> Field {
    fields::advanced(fields::switch("dj", "Move the DJ background", true))
}

/// For the actions that show whether it plays.
fn pauses() -> Field {
    fields::switch("pauses", "Animate play and pause", true)
}

/// The sound of a player, for the bars behind its widget.
struct Hearing {
    source: Source,
    ear: Ear,
    /// The bars may still fall for a moment.
    paused: Option<Instant>,
}

impl Hearing {
    /// False when the recording has to end, because the player pauses.
    fn update(&mut self, plays: bool, now: Instant) -> bool {
        self.paused = match plays {
            true => None,
            false => self.paused.or(Some(now)),
        };
        self.paused.is_none_or(|paused| now < paused + FALLS)
    }
}

enum Cover {
    Loading,
    Ready(String, Option<Tones>),
    Missing,
}

struct Engine {
    service: &'static Service,
    out: Out,
    own: Sender<Event<Own>>,
    items: HashMap<String, Item>,
    players: Players,
    known: Known,
    bus: Option<Bus>,
    retry: Option<Instant>,
    covers: HashMap<String, Cover>,
    /// The player that was asked for the track before, and when.
    back: Option<(String, Instant)>,
    pages: Pages,
}

pub fn start(service: &'static Service, outbox: Outbox) -> Box<dyn Provider> {
    Box::new(Worker::start(service.id, move |inbox, own| {
        let known = Known::load("players");
        Engine::new(service, Out::new(service.id, outbox), own, known).run(inbox);
    }))
}

impl Engine {
    fn new(service: &'static Service, out: Out, own: Sender<Event<Own>>, known: Known) -> Self {
        Self {
            service,
            out,
            own,
            items: HashMap::new(),
            players: Players::of(service),
            known,
            bus: None,
            retry: None,
            covers: HashMap::new(),
            back: None,
            pages: Pages::default(),
        }
    }

    fn run(mut self, inbox: Receiver<Event<Own>>) {
        self.out.actions(infos(self.service, &self.known));
        loop {
            let event = match self.next() {
                Some(next) => inbox.recv_timeout(next.saturating_duration_since(Instant::now())),
                None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match event {
                Ok(Event::Host(message)) => self.host(*message, Instant::now()),
                Ok(Event::Own(Own::News(number, news))) => self.told(number, news, Instant::now()),
                Ok(Event::Own(Own::Cover(address, path))) => {
                    let cover =
                        path.map_or(Cover::Missing, |(path, tones)| Cover::Ready(path, tones));
                    self.covers.insert(address, cover);
                    self.send_covers();
                    self.draw_all(Instant::now());
                }
                Ok(Event::Own(Own::Heard(item))) => self.draw(&item, Instant::now()),
                Err(RecvTimeoutError::Timeout) => self.wake(Instant::now()),
                Ok(Event::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn next(&self) -> Option<Instant> {
        let due = self.items.values().filter_map(|item| item.due);
        let due = due.chain(self.players.next()).chain(self.retry);
        due.chain(self.pages.linger).min()
    }

    fn wake(&mut self, now: Instant) {
        self.send_steps(now);
        for name in self.players.due(now) {
            if let Some(bus) = &self.bus {
                bus.order(&name, Order::Position);
            }
        }
        if self.pages.linger.is_some_and(|linger| now >= linger) {
            self.pages.linger = None;
            self.rest();
        }
        if self.retry.is_some_and(|retry| now >= retry) {
            self.retry = None;
            self.connect();
        }
        let due: Vec<String> = self
            .items
            .iter()
            .filter(|(_, item)| item.due.is_some_and(|due| now >= due))
            .map(|(id, _)| id.clone())
            .collect();
        for id in due {
            self.draw(&id, now);
        }
    }

    fn connect(&mut self) {
        let own = self.own.clone();
        self.bus = Some(Bus::connect(move |number, news| {
            own.send(Event::Own(Own::News(number, news))).is_ok()
        }));
    }

    fn told(&mut self, number: Number, news: News, now: Instant) {
        // Otherwise these are the last words of a connection that was given up.
        if self.bus.as_ref().is_some_and(|bus| bus.number == number) {
            self.hear(news, now);
        }
    }

    fn hear(&mut self, news: News, now: Instant) {
        if news == News::Lost {
            self.bus = None;
            self.retry = Some(now + AGAIN);
        }
        let is_ready = match news {
            News::Ready => true,
            // Nothing comes from this bus any more, but the next one may be a while.
            News::Lost => false,
            _ => self.pages.is_ready,
        };
        let is_over = is_ready || news == News::Lost;
        self.players.hear(news, now);
        self.pages.is_ready = is_ready;
        if is_over {
            self.serve_waiting(now);
        }
        self.tell_pages(now);
        let mut new = false;
        let players = self.players.names().zip(self.players.titles());
        for (name, title) in players.filter(|(name, _)| !self.service.owns(name)) {
            let label = title.map_or_else(|| label(name), Into::into);
            new |= self.known.add(name, &label);
        }
        if new {
            self.out.actions(infos(self.service, &self.known));
        }
        self.draw_all(now);
    }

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
                let known = infos(self.service, &Known::default());
                if !known.iter().any(|info| info.id == action) {
                    self.out.failed(&item, "There is no such action");
                    return;
                }
                let shown = Item {
                    service: self.service,
                    action: action.split_once('/').unwrap_or_default().1.into(),
                    settings,
                    place,
                    width,
                    height,
                    scene: Scene::default(),
                    ear: None,
                    held: None,
                    look,
                    since: now,
                    due: None,
                };
                self.items.insert(item.clone(), shown);
                self.out.forget(&item);
                if self.bus.is_none() && self.retry.is_none() {
                    self.connect();
                }
                self.draw(&item, now);
            }
            ToProvider::Hide { item } => {
                self.items.remove(&item);
                self.out.forget(&item);
                self.rest();
            }
            ToProvider::Settings { item, settings } => {
                if let Some(shown) = self.items.get_mut(&item) {
                    shown.settings = settings;
                    shown.since = now;
                    self.draw(&item, now);
                }
            }
            ToProvider::KeyDown { item } => self.press(&item, now),
            ToProvider::DialDown { item, .. } => match self.items.get_mut(&item) {
                Some(shown) if shown.waits_for_release() => {
                    shown.held = Some(Held { is_turned: false });
                }
                _ => self.press(&item, now),
            },
            ToProvider::DialUp { item, .. } => {
                let held = self.items.get_mut(&item).and_then(|item| item.held.take());
                if held.is_some_and(|held| !held.is_turned) {
                    self.press(&item, now);
                }
            }
            ToProvider::DialTurn {
                item,
                steps,
                pressed,
                ..
            } => {
                if let Some(shown) = self.items.get_mut(&item)
                    && let Some(held) = &mut shown.held
                {
                    held.is_turned = true;
                }
                self.turn(&item, steps, pressed, now);
            }
            ToProvider::Tap { item, x, y, .. } => self.tap(&item, x, y, now),
            ToProvider::Swipe { item, from, to } => {
                if from.0.abs_diff(to.0) < SWIPE {
                    self.tap(&item, to.0, to.1, now);
                } else if to.0 < from.0 {
                    self.order(&item, Order::Next, now);
                } else {
                    self.order(&item, Order::Previous, now);
                }
            }
            ToProvider::Ask { id, name, with, .. } => self.asked(id, name, with, now),
            ToProvider::Listened { is_on } => self.listened(is_on),
            _ => {}
        }
    }

    fn find(&self, item: &str) -> Option<&Player> {
        self.players.find(self.items.get(item)?.player())
    }

    fn press(&mut self, id: &str, now: Instant) {
        let Some(item) = self.items.get(id) else {
            return;
        };
        let player = self.players.find(item.player());
        let order = match (item.action.as_str(), player) {
            ("next", _) => Order::Next,
            ("previous", _) => Order::Previous,
            ("shuffle", Some(player)) => Order::Shuffle(!player.shuffle),
            ("repeat", Some(player)) => Order::Repeat(player.repeat.next()),
            ("volume", _) => {
                let up = text(&item.settings, "press", "up") != "down";
                self.turn(id, if up { 1 } else { -1 }, false, now);
                return;
            }
            _ => Order::PlayPause,
        };
        self.order(id, order, now);
    }

    fn turn(&mut self, id: &str, steps: i32, pressed: bool, now: Instant) {
        let Some(item) = self.items.get(id) else {
            return;
        };
        let what = match item.action.as_str() {
            "next" | "previous" | "play" => "track",
            "volume" => "volume",
            "now" | "cover" => {
                if pressed && text(&item.settings, "pressed", "seek") == "seek" {
                    "seek"
                } else {
                    text(&item.settings, "turn", "volume")
                }
            }
            _ => return,
        };
        match what {
            "track" => {
                let order = if steps > 0 {
                    Order::Next
                } else {
                    Order::Previous
                };
                self.order(id, order, now);
                return;
            }
            "seek" => {
                self.seek(id, steps, now);
                return;
            }
            _ => {}
        }
        let step = (number(&item.settings, "step", 5.0) / 100.0).clamp(0.01, 0.25);
        let Some(player) = self.players.find(item.player()) else {
            self.missing(id);
            return;
        };
        let Some(volume) = player.volume() else {
            self.out.failed(id, "This player has no volume");
            return;
        };
        let to = stepped(volume as f32, steps, step as f32, 1.0);
        // Not 0.45000002, which some players would show.
        let to = (f64::from(to) * 1000.0).round() / 1000.0;
        let name = player.name.clone();
        self.show(&name, Shown::Volume, now);
        self.order(id, Order::Volume(to), now);
    }

    /// Every widget of this player shows it, whichever dial was turned.
    fn show(&mut self, name: &str, what: Shown, now: Instant) {
        for item in self.items.values_mut() {
            let player = self.players.find(item.player());
            if player.is_some_and(|player| player.name == name) {
                item.scene.turn(what, now);
            }
        }
    }

    /// Moves in the track with a dial.
    fn seek(&mut self, id: &str, steps: i32, now: Instant) {
        let Some(item) = self.items.get(id) else {
            return;
        };
        let size = number(&item.settings, "seconds", 5.0).clamp(1.0, 60.0);
        let Some(player) = self.players.find(item.player()) else {
            self.missing(id);
            return;
        };
        let name = player.name.clone();
        if player.can_seek() {
            self.players.step(&name, steps, (size * 1e6) as i64, now);
            self.show(&name, Shown::Place, now);
            self.send_steps(now);
        } else {
            self.show(&name, Shown::Stuck, now);
        }
        self.draw_all(now);
    }

    fn send_steps(&mut self, now: Instant) {
        let orders = self.players.sent(now);
        let Some(bus) = self.bus.as_ref().filter(|_| !orders.is_empty()) else {
            return;
        };
        for (name, order) in orders {
            bus.order(&name, order);
        }
        self.tell_pages(now);
    }

    fn tap(&mut self, id: &str, x: u32, y: u32, now: Instant) {
        let Some(item) = self.items.get(id) else {
            return;
        };
        if item.action != "now" {
            self.press(id, now);
            return;
        }
        let left = switch(&item.settings, "left", false);
        let track = self.players.find(item.player()).map(|player| &player.track);
        let length = track.map_or(0, |track| track.length);
        let order = match view::touch(item.width, (x, y), item.dress().progress, left, length) {
            Touch::Toggle => Order::PlayPause,
            Touch::Previous => Order::Previous,
            Touch::Next => Order::Next,
            Touch::Seek(part) => {
                let Some(player) = self.players.find(item.player()) else {
                    self.missing(id);
                    return;
                };
                if !player.can_seek() {
                    let name = player.name.clone();
                    self.show(&name, Shown::Stuck, now);
                    self.draw_all(now);
                    return;
                }
                player.seek((player.track.length as f64 * f64::from(part)) as i64, now)
            }
        };
        self.order(id, order, now);
    }

    fn order(&mut self, id: &str, order: Order, now: Instant) {
        let Some(wanted) = self.items.get(id).map(|item| item.player().to_string()) else {
            return;
        };
        let is_start = order == Order::PlayPause && wanted == self.service.id;
        if self.pass_on(&wanted, order, now) {
            return;
        }
        if is_start {
            run::open_app(self.service.address, self.service.name, id, &self.out);
        } else {
            self.missing(id);
        }
    }

    /// False when there is no such player.
    fn pass_on(&mut self, wanted: &str, order: Order, now: Instant) -> bool {
        let name = self.players.order(wanted, &order, now);
        let (Some(name), Some(bus)) = (name, &self.bus) else {
            return false;
        };
        match order {
            Order::Previous => self.back = Some((name.clone(), now)),
            Order::Next => self.back = None,
            _ => {}
        }
        if order == Order::PlayPause {
            for item in self.items.values_mut() {
                let player = self.players.find(item.player());
                if player.is_some_and(|player| player.name == name) {
                    item.scene.pausing.ask(now);
                }
            }
        }
        bus.order(&name, order);
        self.tell_pages(now);
        self.draw_all(now);
        true
    }

    fn missing(&self, id: &str) {
        let wanted = self.items.get(id).map_or("", Item::player);
        let message = match wanted {
            "any" => "No player is running".into(),
            wanted => format!(
                "{} is not running",
                label_of(self.service, &self.known, wanted)
            ),
        };
        self.out.failed(id, message);
    }

    fn draw_all(&mut self, now: Instant) {
        let items: Vec<String> = self.items.keys().cloned().collect();
        for item in items {
            self.draw(&item, now);
        }
    }

    fn draw(&mut self, id: &str, now: Instant) {
        self.want_cover(id);
        let Some(item) = self.items.get_mut(id) else {
            return;
        };
        item.due = None;
        if item.place == Place::Dial || item.width == 0 || item.height == 0 {
            return;
        }
        // A new connection tells in a moment what runs. Before that, "Not running" would be a guess.
        let is_early = self.bus.is_some() && !self.pages.is_ready;
        if is_early && self.players.find(item.player()).is_none() {
            return;
        }
        let dress = item.dress();
        let mut pen = Pen::at(item.place, item.width, item.height).dressed(dress);
        pen.passed = now.saturating_duration_since(item.since);
        let player = self.players.find(item.player());
        if let Some(player) = player {
            let (art, tones) = match (
                cover::own(&player.track),
                self.covers.get(&player.track.art),
            ) {
                (Some(own), _) => (Art::Ready(own), Some(Tones::of_dj())),
                (None, Some(Cover::Ready(path, tones))) => (Art::Ready(path), tones.clone()),
                (None, Some(Cover::Missing)) => (Art::Missing, None),
                (None, Some(Cover::Loading) | None) => (Art::Waiting, None),
            };
            let back = self.back.as_ref();
            let back = back.is_some_and(|(name, at)| *name == player.name && now < *at + BACK);
            let is_now = item.action == "now";
            let how = Change {
                animate: is_now && switch(&item.settings, "animate", false),
                scroll: is_now && pen.dress.long == Long::Scroll,
                back,
                drift: switch(&item.settings, "dj", true),
                pauses: matches!(item.action.as_str(), "now" | "play" | "cover")
                    && switch(&item.settings, "pauses", true),
            };
            item.scene.update(player, art, &how, now);
            item.scene.tint(tones, now);
            if item.shows_cover() {
                item.due = item.scene.waits(now);
            }
        } else {
            item.scene = Scene::default();
        }
        let own = &self.own;
        let hears = |id: &str| {
            let (own, item) = (own.clone(), id.to_string());
            move || {
                let _ = own.send(Event::Own(Own::Heard(item.clone())));
            }
        };
        behind(&mut pen, item, player, now, || hears(id));
        let scene = &item.scene;
        let color = if player.is_some() { TEXT } else { FAINT };
        match (item.action.as_str(), player) {
            ("now", Some(player)) => {
                let left = switch(&item.settings, "left", false);
                let next = view::draw(&mut pen, player, &item.scene, left, now);
                item.due = next
                    .map(|after| now + after)
                    .into_iter()
                    .chain(item.due)
                    .min();
            }
            ("now", None) => view::away(
                &mut pen,
                &label_of(self.service, &self.known, item.player()),
            ),
            ("play", _) => {
                let pausing = &scene.pausing;
                let side = pen.height.min(pen.width);
                // The cover is square, and a widget on the strip may be wider.
                let place = crate::pen::area((pen.width - side) / 2.0, 0.0, side, side);
                if scene.cover.now.is_some() && switch(&item.settings, "cover", true) {
                    view::cover_now(&mut pen, place, scene, 0.0, 1.0, now);
                    pen.fill(place, "#00000080", 0.0);
                }
                let (plays, beside) = pausing.beside(now);
                let icon = if plays { "pause" } else { "play" };
                if beside < 1.0 {
                    pen.button(icon, &crate::pen::faded(color, beside), "");
                } else {
                    pen.button(icon, color, "");
                }
                pausing.draw(&mut pen, place, now);
                if let Some(after) = pausing.next(now) {
                    pen.wake(after);
                }
            }
            ("shuffle", player) => {
                let on = player.is_some_and(|player| player.shuffle);
                pen.button("shuffle", if on { ACCENT } else { color }, "");
            }
            ("repeat", Some(player)) => {
                let (icon, color) = view::repeat_icon(player.repeat);
                pen.button(icon, color, "");
            }
            ("repeat", None) => pen.button("repeat", color, ""),
            ("volume", player) => {
                let volume = player.and_then(Player::volume);
                let value = volume.map(|volume| format!("{:.0}%", volume * 100.0));
                let name = match player {
                    Some(player) if self.service.owns(state::base(&player.name)) => {
                        self.service.name.into()
                    }
                    Some(player) => {
                        let title = player.title.clone();
                        title.unwrap_or_else(|| label(state::base(&player.name)))
                    }
                    None => label_of(self.service, &self.known, item.player()),
                };
                pen.level(&Level {
                    icon: if volume == Some(0.0) {
                        "speaker-none"
                    } else {
                        "speaker-high"
                    },
                    name: &name,
                    value: value.as_deref().unwrap_or("-"),
                    part: volume.unwrap_or(0.0) as f32,
                    off: volume.is_none(),
                    ..Level::default()
                });
            }
            ("cover", _) => {
                let side = pen.height.min(pen.width);
                let place = crate::pen::area((pen.width - side) / 2.0, 0.0, side, side);
                view::cover_now(&mut pen, place, scene, 0.0, 1.0, now);
                scene.pausing.draw(&mut pen, place, now);
                if let Some(after) = scene.pausing.next(now) {
                    pen.wake(after);
                }
                if let Some(player) = player {
                    view::on_cover(&mut pen, place, player, scene, now);
                }
                // A cover does not show the volume.
                if scene.shown(now).0 != Shown::Volume {
                    let next = scene.next(now).map(|after| now + after);
                    item.due = item.due.into_iter().chain(next).min();
                }
            }
            ("next", _) => pen.button("skip-forward", color, ""),
            _ => pen.button("skip-back", color, ""),
        }
        let moves = pen.next.map(|after| now + after);
        item.due = item.due.into_iter().chain(moves).min();
        self.out.draw(id, pen.finish());
    }

    /// Loads the cover for an item that shows it, on a thread of its own.
    fn want_cover(&mut self, id: &str) {
        let Some(item) = self.items.get(id) else {
            return;
        };
        let Some(player) = self.find(id).filter(|_| item.shows_cover()) else {
            return;
        };
        if cover::own(&player.track).is_some() {
            return;
        }
        let art = player.track.art.clone();
        if !art.is_empty() {
            self.load_cover(&art);
        }
    }

    fn load_cover(&mut self, art: &str) {
        if self.covers.contains_key(art) {
            return;
        }
        let art = art.to_owned();
        // Only what plays now is needed. The files stay in the cache.
        if self.covers.len() > 20 {
            self.covers
                .retain(|_, cover| matches!(cover, Cover::Loading));
        }
        self.covers.insert(art.clone(), Cover::Loading);
        let own = self.own.clone();
        spawn("cover", move || {
            let _ = own.send(Event::Own(Own::Cover(art.clone(), cover::with_tones(&art))));
        });
    }
}

/// What is under the text of the widget. The player tells when it pauses, so nothing is recorded
/// then.
fn behind<W: Fn() + Send + 'static>(
    pen: &mut Pen,
    item: &mut Item,
    player: Option<&Player>,
    now: Instant,
    wake: impl FnOnce() -> W,
) {
    let kind = match item.action.as_str() {
        "now" => text(&item.settings, "behind", "none"),
        _ => "none",
    };
    if matches!(kind, "cover" | "both") && player.is_some() {
        view::cover_behind(pen, &item.scene, now);
    }
    let Some(player) = player.filter(|_| matches!(kind, "equalizer" | "both")) else {
        item.ear = None;
        return;
    };
    let source = Source::App(match player.sounds.first() {
        Some(sound) => sound.clone(),
        None => state::base(&player.name).into(),
    });
    if player.plays() && item.ear.as_ref().is_none_or(|ear| ear.source != source) {
        item.ear = Some(Hearing {
            ear: listen::start(&source, wake()),
            source,
            paused: None,
        });
    }
    let Some(hearing) = &mut item.ear else {
        return;
    };
    if !hearing.update(player.plays(), now) {
        item.ear = None;
        return;
    }
    let bands = hearing.ear.bands(now);
    if let Some(bands) = bands {
        let at = crate::pen::area(0.0, 0.0, pen.width, pen.height);
        // They rise and fall softly, and are gone when they are low.
        let speed = item.scene.pausing.speed(now);
        let mut paint = Paint::new(&item.settings);
        if speed < 1.0 {
            paint = paint.weaker(speed * 3.0);
        }
        let bands = bands.map(|band| band * speed);
        paint.draw_with(pen, at, &bands, &item.scene.tones, true, now);
        pen.wake(equalizer::FRAME);
    } else if !player.plays() {
        item.ear = None;
    }
}

/// Also of a player that is not there now.
fn label_of(service: &Service, known: &Known, name: &str) -> String {
    if name == service.id {
        return service.name.into();
    }
    known.label(name).map_or_else(|| label(name), Into::into)
}

/// `spotify` becomes `Spotify`, and `io.github.nokse22.high-tide` becomes `High-tide`.
fn label(name: &str) -> String {
    let short = name.rsplit('.').find(|part| !part.is_empty());
    let mut letters = short.unwrap_or(name).chars();
    match letters.next() {
        _ if name == "any" => "Music".into(),
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pen::tests::check;
    use bus::{Change, Track};
    use scene::{ANIMATION, FADE, STAY};
    use serde_json::json;
    use state::{Repeat, Status};
    use std::sync::mpsc::channel;
    use usrdeck_core::draw::{Drawing, Shape};
    use usrdeck_core::provider::FromProvider;

    struct Stage {
        engine: Engine,
        orders: async_channel::Receiver<(String, Order)>,
        inbox: Receiver<(String, FromProvider)>,
        now: Instant,
    }

    impl Stage {
        /// One item, and Spotify that plays a track of 200 seconds.
        fn new(action: &str, place: Place, size: (u32, u32)) -> Self {
            Self::of(&SPOTIFY, "spotify", action, place, size)
        }

        fn of(
            service: &'static Service,
            player: &str,
            action: &str,
            place: Place,
            (width, height): (u32, u32),
        ) -> Self {
            let (outbox, inbox) = channel();
            let (own, _) = channel();
            let mut engine =
                Engine::new(service, Out::new(service.id, outbox), own, Known::default());
            let (bus, orders) = Bus::fake();
            engine.bus = Some(bus);
            let now = Instant::now();
            engine.host(
                ToProvider::Show {
                    item: "a".into(),
                    action: format!("{}/{action}", service.id),
                    settings: json!({}),
                    place,
                    position: 0,
                    width,
                    height,
                    look: Look::default(),
                },
                now,
            );
            let change = Change {
                status: Some(Status::Plays),
                volume: Some(0.4),
                track: Some(Track {
                    id: "/t".into(),
                    title: "Song".into(),
                    length: 200_000_000,
                    ..Track::default()
                }),
                ..Change::default()
            };
            engine.hear(News::Changed(player.into(), change), now);
            engine.hear(News::Ready, now);
            Self {
                engine,
                orders,
                inbox,
                now,
            }
        }

        fn does(&mut self, message: ToProvider) -> Vec<Order> {
            self.engine.host(message, self.now);
            let orders = std::iter::from_fn(|| self.orders.try_recv().ok());
            orders.map(|(_, order)| order).collect()
        }

        fn animate(&mut self) {
            self.does(ToProvider::Settings {
                item: item(),
                settings: json!({"animate": true}),
            });
        }

        fn last_drawing(&self) -> Option<Drawing> {
            let drawings = self
                .inbox
                .try_iter()
                .filter_map(|(_, message)| match message {
                    FromProvider::Draw { drawing, .. } => Some(drawing),
                    _ => None,
                });
            drawings.last()
        }
    }

    fn item() -> String {
        "a".into()
    }

    #[test]
    fn the_daemon_knows_who_uses_pressed_turns() {
        let infos = infos(&SPOTIFY, &Known::default());
        let with = infos.iter().filter(|info| info.turns_pressed);
        let with: Vec<_> = with.map(|info| info.id.as_str()).collect();
        assert_eq!(with, ["spotify/now", "spotify/cover"]);
    }

    #[test]
    fn a_service_controls_its_own_clients() {
        for client in ["tidal", "tidal-hifi", "io.github.nokse22.high-tide"] {
            let mut stage = Stage::of(&TIDAL, client, "now", Place::Strip, (800, 100));
            check(&stage.last_drawing().unwrap(), 800, 100);
            let turn = ToProvider::DialTurn {
                item: item(),
                dial: 0,
                steps: 1,
                pressed: false,
            };
            assert_eq!(stage.does(turn), [Order::Volume(0.45)]);
        }
        // Another player that runs is not taken for it.
        let mut stage = Stage::of(&TIDAL, "spotify", "next", Place::Key, (120, 120));
        assert!(stage.does(ToProvider::KeyDown { item: item() }).is_empty());
        let failed = stage.inbox.try_iter().find_map(|(name, message)| {
            assert_eq!(name, "tidal");
            match message {
                FromProvider::Failed { message, .. } => Some(message),
                _ => None,
            }
        });
        assert_eq!(failed.as_deref(), Some("Tidal is not running"));
        stage.does(ToProvider::Settings {
            item: item(),
            settings: json!({"player": "any"}),
        });
        let orders = stage.does(ToProvider::KeyDown { item: item() });
        assert_eq!(orders, [Order::Next]);
    }

    #[test]
    fn both_services_have_the_same_actions() {
        let mut known = Known::default();
        known.add("tidal-hifi", "Tidal-hifi");
        known.add("firefox", "Firefox");
        known.add("spotify", "Spotify");
        let ids = |service: &Service| {
            let infos = infos(service, &known);
            let ids = infos.iter().map(|info| info.id.split_once('/').unwrap());
            assert!(ids.clone().all(|(own, _)| own == service.id));
            let texts = format!("{infos:?}");
            assert_eq!(texts.contains("DJ"), service.has_dj);
            ids.map(|(_, id)| id.to_owned()).collect::<Vec<_>>()
        };
        assert_eq!(ids(&SPOTIFY), ids(&TIDAL));
        let infos = infos(&TIDAL, &known);
        let kind = &infos[0].fields[0].kind;
        let usrdeck_core::action::FieldKind::Choice { options, .. } = kind else {
            panic!("no choice of players");
        };
        let values: Vec<_> = options
            .iter()
            .filter_map(|one| one.value.as_str())
            .collect();
        assert_eq!(values, ["tidal", "any", "firefox", "spotify"]);
    }

    #[test]
    fn long_names_of_players_are_short_for_people() {
        assert_eq!(label("io.github.nokse22.high-tide"), "High-tide");
        assert_eq!(
            (label("spotify"), label("any")),
            ("Spotify".into(), "Music".into())
        );
    }

    #[test]
    fn keys_give_orders() {
        for (action, expected) in [
            ("play", Order::PlayPause),
            ("next", Order::Next),
            ("previous", Order::Previous),
            ("shuffle", Order::Shuffle(true)),
            ("repeat", Order::Repeat(Repeat::All)),
            ("volume", Order::Volume(0.45)),
            ("cover", Order::PlayPause),
        ] {
            let mut stage = Stage::new(action, Place::Key, (120, 120));
            check(&stage.last_drawing().unwrap(), 120, 120);
            assert_eq!(stage.does(ToProvider::KeyDown { item: item() }), [expected]);
        }
    }

    /// The menu of the widget starts them there, right after they are shown.
    #[test]
    fn next_and_previous_work_without_a_picture() {
        for (action, expected) in [("next", Order::Next), ("previous", Order::Previous)] {
            let mut stage = Stage::new(action, Place::Dial, (0, 0));
            let down = ToProvider::DialDown {
                item: item(),
                dial: 0,
            };
            assert_eq!(stage.does(down), [expected]);
            assert!(stage.last_drawing().is_none());
        }
    }

    #[test]
    fn the_widget_understands_fingers_and_dials() {
        let mut stage = Stage::new("now", Place::Strip, (800, 100));
        let tap = |x, y| ToProvider::Tap {
            item: item(),
            x,
            y,
            long: false,
        };
        let swipe = |from, to| ToProvider::Swipe {
            item: item(),
            from: (from, 50),
            to: (to, 50),
        };
        assert_eq!(stage.does(tap(50, 50)), [Order::PlayPause]);
        assert_eq!(stage.does(swipe(500, 300)), [Order::Next]);
        assert_eq!(stage.does(swipe(300, 500)), [Order::Previous]);
        assert_eq!(stage.does(swipe(300, 310)), [Order::PlayPause]);
        let [Order::Seek { track, to, .. }] = &stage.does(tap(451, 85))[..] else {
            panic!("it did not seek");
        };
        assert_eq!(track, "/t");
        assert!((to - 100_000_000).abs() < 2_000_000, "{to}");
        let turn = ToProvider::DialTurn {
            item: item(),
            dial: 0,
            steps: 2,
            pressed: false,
        };
        assert_eq!(stage.does(turn), [Order::Volume(0.5)]);
        let down = ToProvider::DialDown {
            item: item(),
            dial: 0,
        };
        assert_eq!(stage.does(down), []);
        assert_eq!(stage.does(up()), [Order::PlayPause]);
        assert_eq!(stage.does(up()), []);
    }

    fn up() -> ToProvider {
        ToProvider::DialUp {
            item: item(),
            dial: 0,
        }
    }

    fn down() -> ToProvider {
        ToProvider::DialDown {
            item: item(),
            dial: 0,
        }
    }

    fn pressed_turn(steps: i32) -> ToProvider {
        ToProvider::DialTurn {
            item: item(),
            dial: 0,
            steps,
            pressed: true,
        }
    }

    fn seek(to: i64) -> Order {
        Order::Seek {
            track: "/t".into(),
            to: to * 1_000_000,
            by: to * 1_000_000,
        }
    }

    #[test]
    fn a_pressed_dial_moves_in_the_track() {
        for (action, size) in [("now", (400, 100)), ("cover", (120, 120))] {
            let place = if action == "now" {
                Place::Strip
            } else {
                Place::Key
            };
            let mut stage = Stage::new(action, place, size);
            assert_eq!(stage.does(down()), []);
            assert_eq!(stage.does(pressed_turn(2)), [seek(10)]);
            // Nothing else happens when it is let go.
            assert_eq!(stage.does(up()), []);
            let at = stage.now + Duration::from_millis(500);
            stage.engine.draw_all(at);
            assert!(contains(&stage.last_drawing(), "0:10 / 3:20"), "{action}");
            stage.engine.draw_all(at + STAY + FADE);
            assert!(!contains(&stage.last_drawing(), "0:13 / 3:20"), "{action}");
            // The next press is a press again.
            stage.does(down());
            assert_eq!(stage.does(up()), [Order::PlayPause]);
        }
    }

    #[test]
    fn quick_turns_give_few_orders() {
        let mut stage = Stage::new("now", Place::Strip, (400, 100));
        stage.does(ToProvider::Settings {
            item: item(),
            settings: json!({"seconds": 1}),
        });
        stage.does(down());
        let mut count = 0;
        for _ in 0..25 {
            count += stage.does(pressed_turn(1)).len();
            stage.now += Duration::from_millis(20);
            stage.engine.wake(stage.now);
            count += std::iter::from_fn(|| stage.orders.try_recv().ok()).count();
        }
        assert!((2..=3).contains(&count), "{count}");
        // The last steps are not lost.
        let next = stage.engine.next().unwrap();
        assert!(next <= stage.now + Duration::from_millis(250));
    }

    #[test]
    fn the_settings_choose_what_a_dial_does() {
        for (settings, plain, pressed) in [
            (json!({}), Order::Volume(0.45), seek(5)),
            (json!({"seconds": 10}), Order::Volume(0.45), seek(10)),
            (json!({"turn": "track"}), Order::Next, seek(5)),
            (
                json!({"turn": "track", "pressed": "same"}),
                Order::Next,
                Order::Next,
            ),
            (json!({"turn": "seek"}), seek(5), seek(5)),
        ] {
            for (message, order) in [(turn(1), plain), (pressed_turn(1), pressed)] {
                let mut stage = Stage::new("now", Place::Dial, (0, 0));
                stage.does(ToProvider::Settings {
                    item: item(),
                    settings: settings.clone(),
                });
                stage.does(down());
                assert_eq!(stage.does(message), [order], "{settings}");
                assert_eq!(stage.does(up()), [], "{settings}");
            }
        }
    }

    #[test]
    fn a_sign_where_one_cannot_move() {
        let live = Track {
            id: "/live".into(),
            title: "Live".into(),
            ..Track::default()
        };
        let live = Change {
            track: Some(live),
            ..Change::default()
        };
        let ad = Change {
            can_seek: Some(false),
            ..Change::default()
        };
        for change in [live, ad] {
            for (action, size) in [
                ("now", (400, 100)),
                ("now", (100, 100)),
                ("cover", (100, 100)),
            ] {
                let mut stage = Stage::new(action, Place::Strip, size);
                let news = News::Changed("spotify".into(), change.clone());
                stage.engine.hear(news, stage.now);
                assert_eq!(stage.does(pressed_turn(1)), []);
                let at = stage.now + Duration::from_millis(500);
                stage.engine.draw_all(at);
                let messages: Vec<_> = stage.inbox.try_iter().map(|(_, one)| one).collect();
                let is_error = |one: &FromProvider| matches!(one, FromProvider::Failed { .. });
                assert!(!messages.iter().any(is_error));
                assert!(format!("{:?}", messages.last()).contains("prohibit"));
                stage.engine.draw_all(at + Duration::from_millis(1100));
                assert!(!contains(&stage.last_drawing(), "prohibit"), "{action}");
            }
        }
    }

    fn track(name: &str) -> News {
        let track = Track {
            id: format!("/{name}"),
            title: name.into(),
            artist: "Somebody".into(),
            length: 200_000_000,
            art: format!("https://example.com/{name}"),
            ..Track::default()
        };
        let change = Change {
            track: Some(track),
            ..Change::default()
        };
        News::Changed("spotify".into(), change)
    }

    fn turn(steps: i32) -> ToProvider {
        ToProvider::DialTurn {
            item: item(),
            dial: 0,
            steps,
            pressed: false,
        }
    }

    fn contains(drawing: &Option<Drawing>, text: &str) -> bool {
        format!("{drawing:?}").contains(text)
    }

    #[test]
    fn the_volume_stays_after_the_last_turn() {
        let mut stage = Stage::new("now", Place::Strip, (234, 100));
        let start = stage.now;
        stage.does(turn(2));
        let look = |stage: &mut Stage, at| {
            stage.last_drawing();
            // The same picture is not sent again.
            stage.engine.out.forget("a");
            stage.engine.draw_all(at);
            stage.last_drawing()
        };
        assert!(contains(&look(&mut stage, start + FADE), "50%"));
        // Another turn starts the time again.
        stage.now = start + STAY;
        stage.does(turn(1));
        let end = stage.now + STAY;
        assert!(contains(&look(&mut stage, start + STAY + FADE), "55%"));
        assert!(contains(&look(&mut stage, end), "55%"));
        assert!(stage.engine.items["a"].due.unwrap() <= end + FADE);
        assert!(!contains(&look(&mut stage, end + FADE), "55%"));
        // And then it draws only for the bar again.
        let due = stage.engine.items["a"].due.unwrap();
        assert!(due > end + FADE + Duration::from_millis(200));
    }

    #[test]
    fn a_new_track_waits_for_its_cover() {
        let mut stage = Stage::new("now", Place::Strip, (400, 100));
        stage.animate();
        let ready = |name: &str| Cover::Ready(format!("/{name}.png"), None);
        let covers = &mut stage.engine.covers;
        covers.insert("https://example.com/one".into(), ready("one"));
        covers.insert("https://example.com/two".into(), Cover::Loading);
        let start = stage.now;
        stage.engine.hear(track("one"), start);
        let later = start + Duration::from_secs(5);
        stage.engine.draw_all(later);
        stage.last_drawing();
        stage.engine.hear(track("two"), later);
        let at = later + ANIMATION;
        stage.engine.draw_all(at);
        let drawing = stage.last_drawing();
        assert!(contains(&drawing, "/one.png") && contains(&drawing, "two"));
        assert!(!contains(&drawing, "music-notes"), "no placeholder");
        stage
            .engine
            .covers
            .insert("https://example.com/two".into(), ready("two"));
        stage.engine.draw_all(at);
        stage.engine.draw_all(at + ANIMATION / 2);
        let drawing = stage.last_drawing();
        assert!(contains(&drawing, "/one.png") && contains(&drawing, "/two.png"));
        stage.engine.draw_all(at + ANIMATION);
        let drawing = stage.last_drawing();
        assert!(!contains(&drawing, "/one.png") && contains(&drawing, "/two.png"));
        // Nothing moves now, so only the second is waited for.
        let due = stage.engine.items["a"].due.unwrap();
        assert!(due > at + ANIMATION + Duration::from_millis(40));
    }

    #[test]
    fn a_cover_that_never_comes() {
        let mut stage = Stage::new("cover", Place::Key, (120, 120));
        let covers = &mut stage.engine.covers;
        covers.insert(
            "https://example.com/one".into(),
            Cover::Ready("/one.png".into(), None),
        );
        covers.insert("https://example.com/two".into(), Cover::Loading);
        stage.engine.hear(track("one"), stage.now);
        stage.last_drawing();
        stage.engine.hear(track("two"), stage.now);
        assert!(stage.last_drawing().is_none(), "it looks the same");
        let due = stage.engine.items["a"].due.unwrap();
        stage.engine.draw_all(due);
        assert!(contains(&stage.last_drawing(), "music-notes"));
        assert_eq!(stage.engine.items["a"].due, None);
    }

    #[test]
    fn the_animation_is_opt_in() {
        for (settings, moves) in [
            (json!({"animate": true}), true),
            (json!({"animate": false}), false),
            (json!({}), false),
        ] {
            let mut stage = Stage::new("now", Place::Strip, (400, 100));
            stage.does(ToProvider::Settings {
                item: item(),
                settings,
            });
            let later = stage.now + Duration::from_secs(5);
            stage.engine.draw_all(later);
            stage.last_drawing();
            stage.engine.hear(track("two"), later);
            assert_eq!(contains(&stage.last_drawing(), "Song"), moves);
            let due = stage.engine.items["a"].due.unwrap();
            assert_eq!(due <= later + Duration::from_millis(40), moves);
        }
    }

    fn status(status: Status) -> News {
        let change = Change {
            status: Some(status),
            ..Change::default()
        };
        News::Changed("spotify".into(), change)
    }

    /// The signs are in a group, so nothing else counts here.
    fn says(drawing: &Option<Drawing>, icon: &str) -> bool {
        let shapes = drawing.iter().flat_map(|drawing| &drawing.shapes);
        shapes.into_iter().any(|shape| {
            matches!(shape, Shape::Group { .. }) && format!("{shape:?}").contains(icon)
        })
    }

    #[test]
    fn a_sign_when_the_player_pauses_and_goes_on() {
        let cover = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/logo/png/usrdeck-icon-light-1024.png"
        );
        for (action, place, size) in [
            ("now", Place::Strip, (100, 100)),
            ("now", Place::Strip, (200, 100)),
            ("now", Place::Strip, (400, 100)),
            ("now", Place::Strip, (800, 100)),
            ("play", Place::Key, (120, 120)),
            ("play", Place::Strip, (200, 100)),
            ("cover", Place::Key, (120, 120)),
        ] {
            let mut stage = Stage::new(action, place, size);
            let address = "https://example.com/one".to_string();
            stage
                .engine
                .covers
                .insert(address, Cover::Ready(cover.into(), None));
            stage.engine.hear(track("one"), stage.now);
            let first = stage.last_drawing();
            assert!(!says(&first, "play") && !says(&first, "pause"), "{action}");
            let mut start = stage.now;
            for (to, icon) in [(Status::Paused, "pause"), (Status::Plays, "play")] {
                start += Duration::from_secs(5);
                stage.engine.hear(status(to), start);
                assert!(!says(&stage.last_drawing(), icon));
                for after in [250, 283, 350, 500, 800, 950, 1050, 1200] {
                    stage.engine.out.forget("a");
                    stage.engine.draw_all(start + Duration::from_millis(after));
                    let drawing = stage.last_drawing();
                    let is_there = (283..=1050).contains(&after);
                    if after != 250 {
                        assert_eq!(says(&drawing, icon), is_there, "{action} {after}");
                    }
                    let drawing = drawing.unwrap();
                    check(&drawing, size.0, size.1);
                    let name = format!("pausing-{action}-{icon}-{after:04}");
                    crate::pen::tests::save(&drawing, &name, size.0, size.1);
                }
                // Nothing is drawn for it any more.
                let due = stage.engine.items["a"].due;
                let soon = start + Duration::from_millis(1240);
                assert!(due.is_none_or(|due| due > soon), "{action} {icon}");
            }
        }
    }

    #[test]
    fn the_sign_can_be_switched_off() {
        for action in ["now", "play", "cover"] {
            let mut stage = Stage::new(action, Place::Strip, (400, 100));
            stage.does(ToProvider::Settings {
                item: item(),
                settings: json!({"pauses": false}),
            });
            stage.engine.hear(status(Status::Paused), stage.now);
            for after in [0, 250, 400] {
                stage
                    .engine
                    .draw_all(stage.now + Duration::from_millis(after));
                assert!(!says(&stage.last_drawing(), "pause"), "{action}");
            }
            let due = stage.engine.items["a"].due;
            let soon = stage.now + Duration::from_secs(2);
            assert!(due.is_none_or(|due| due > soon), "{action}");
        }
    }

    #[test]
    fn the_sign_waits_for_the_player_after_a_press() {
        let mut stage = Stage::new("cover", Place::Key, (120, 120));
        stage.last_drawing();
        let press = ToProvider::KeyDown { item: item() };
        assert_eq!(stage.does(press), [Order::PlayPause]);
        assert!(stage.last_drawing().is_none());
        let at = stage.now + Duration::from_millis(30);
        stage.engine.hear(status(Status::Paused), at);
        stage.engine.draw_all(at + Duration::from_millis(40));
        assert!(says(&stage.last_drawing(), "pause"));
        stage.engine.draw_all(at + Duration::from_secs(1));
        assert!(!says(&stage.last_drawing(), "pause"));
        // A page that opens now starts with what is there.
        stage.engine.items.get_mut("a").unwrap().scene = Scene::default();
        stage.engine.draw_all(at + Duration::from_secs(2));
        assert_eq!(stage.engine.items["a"].due, None);
        // The player goes and comes back.
        stage.engine.hear(News::Gone("spotify".into()), at);
        stage.engine.hear(status(Status::Plays), at);
        assert_eq!(stage.engine.items["a"].due, None);
    }

    #[test]
    fn going_back_moves_the_other_way() {
        // The title comes in, so it stands to the right or to the left of its place.
        let title_after = |order: Order| {
            let mut stage = Stage::new("now", Place::Strip, (400, 100));
            let now = stage.now;
            stage.animate();
            stage.engine.order("a", order, now);
            stage.engine.hear(track("two"), now);
            stage.last_drawing();
            stage.engine.draw_all(now + ANIMATION / 2);
            let shapes = stage.last_drawing().unwrap().shapes;
            let title = shapes.iter().find_map(|shape| match shape {
                Shape::Text { area, text, .. } if text == "two" => Some(area.x),
                _ => None,
            });
            title.unwrap()
        };
        let next = title_after(Order::Next);
        let back = title_after(Order::Previous);
        assert!(next > back + 5.0, "{next} {back}");
    }

    #[test]
    fn nothing_is_loaded_for_the_dj() {
        for action in ["now", "play", "cover"] {
            let mut stage = Stage::new(action, Place::Strip, (400, 100));
            stage.engine.hear(track("Up Next"), stage.now);
            assert!(stage.engine.covers.is_empty());
            stage.engine.draw_all(stage.now + ANIMATION);
            assert!(
                contains(&stage.last_drawing(), "data:image/svg"),
                "{action}"
            );
        }
    }

    #[test]
    fn nothing_runs_when_nothing_is_shown() {
        let mut stage = Stage::new("now", Place::Strip, (400, 100));
        assert!(stage.engine.next().is_some());
        stage
            .engine
            .host(ToProvider::Hide { item: item() }, stage.now);
        assert!(stage.engine.next().is_none());
        assert!(stage.engine.bus.is_none());
        assert!(stage.orders.is_closed());
    }

    /// As with another page, the standby or an if block, which exchange all items.
    #[test]
    fn the_last_words_of_an_old_connection_do_not_count() {
        let mut stage = Stage::new("now", Place::Strip, (400, 100));
        let song = |title: &str| {
            let track = Track {
                title: title.into(),
                ..Track::default()
            };
            let change = Change {
                track: Some(track),
                ..Change::default()
            };
            News::Changed("spotify".into(), change)
        };
        let old = stage.engine.bus.as_ref().unwrap().number;
        let hide = ToProvider::Hide { item: item() };
        stage.engine.host(hide, stage.now);
        assert!(stage.orders.is_closed());
        let (bus, _orders) = Bus::fake();
        let new = bus.number;
        stage.engine.bus = Some(bus);
        stage.engine.told(new, song("New"), stage.now);
        for news in [song("Old"), News::Gone("spotify".into()), News::Lost] {
            stage.engine.told(old, news, stage.now);
        }
        let player = stage.engine.players.find("spotify").unwrap();
        assert_eq!(player.track.title, "New");
        assert!(stage.engine.bus.is_some() && stage.engine.retry.is_none());
        stage.engine.told(new, News::Lost, stage.now);
        assert!(stage.engine.bus.is_none() && stage.engine.retry.is_some());
    }

    #[test]
    fn a_missing_player_is_shown_once_it_is_known() {
        let mut stage = Stage::new("now", Place::Strip, (400, 100));
        stage.engine.players = Players::default();
        stage.engine.pages.is_ready = false;
        stage.last_drawing();
        stage.engine.draw_all(stage.now);
        assert!(stage.last_drawing().is_none());
        stage.engine.hear(News::Ready, stage.now);
        assert!(contains(&stage.last_drawing(), "Not running"));
        // Without a bus there is nothing to wait for.
        let mut stage = Stage::new("now", Place::Strip, (400, 100));
        stage.engine.hear(News::Lost, stage.now);
        assert!(contains(&stage.last_drawing(), "Not running"));
    }

    #[test]
    fn a_player_can_have_another_name_for_people() {
        let mut stage = Stage::new("next", Place::Key, (120, 120));
        stage.inbox.try_iter().for_each(drop);
        let change = Change {
            title: Some("Music player".into()),
            ..Change::default()
        };
        let news = News::Changed("maker.music".into(), change);
        stage.engine.hear(news, stage.now);
        // What comes later does not name it again.
        let news = News::Changed("maker.music".into(), Change::default());
        stage.engine.hear(news, stage.now);
        let options = stage.engine.known.options(&[]);
        assert_eq!(options, [("maker.music".into(), "Music player".into())]);

        stage.does(ToProvider::Settings {
            item: item(),
            settings: json!({"player": "maker.music"}),
        });
        stage
            .engine
            .hear(News::Gone("maker.music".into()), stage.now);
        assert!(stage.does(ToProvider::KeyDown { item: item() }).is_empty());
        let failed = FromProvider::Failed {
            item: item(),
            message: "Music player is not running".into(),
        };
        assert!(stage.inbox.try_iter().any(|(_, message)| message == failed));
    }

    #[test]
    fn a_missing_player_is_reported() {
        let mut stage = Stage::new("next", Place::Key, (120, 120));
        stage.engine.hear(News::Gone("spotify".into()), stage.now);
        assert!(stage.does(ToProvider::KeyDown { item: item() }).is_empty());
        let failed = FromProvider::Failed {
            item: item(),
            message: "Spotify is not running".into(),
        };
        assert!(stage.inbox.try_iter().any(|(_, message)| message == failed));
    }

    #[test]
    fn icons_exist() {
        for info in infos(&SPOTIFY, &Known::default()) {
            assert!(
                usrdeck_render::icon_svg(&info.icon).is_some(),
                "{}",
                info.icon
            );
        }
    }

    /// Only reads. Shows what plays on this computer and how often it is drawn.
    #[test]
    #[ignore = "needs a session bus with a player"]
    fn the_widget_on_this_computer() {
        let (outbox, inbox) = channel();
        let mut provider = start(&SPOTIFY, outbox);
        for width in [200, 400, 800] {
            provider.handle(ToProvider::Show {
                item: width.to_string(),
                action: "spotify/now".into(),
                settings: json!({"player": "any"}),
                place: Place::Strip,
                position: 0,
                width,
                height: 100,
                look: Look::default(),
            });
        }
        let end = Instant::now() + Duration::from_secs(5);
        let mut last = HashMap::new();
        let mut count = 0;
        while let Ok((_, message)) =
            inbox.recv_timeout(end.saturating_duration_since(Instant::now()))
        {
            if let FromProvider::Draw { item, drawing } = message {
                last.insert(item, drawing);
                count += 1;
            }
        }
        println!("{count} pictures in 5 seconds");
        for (item, drawing) in last {
            crate::pen::tests::save(&drawing, "live", item.parse().unwrap(), 100);
        }
        provider.stop();
    }
}
