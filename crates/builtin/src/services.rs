// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Values of the computer, the player and the sound for others in the daemon, such as pages of
//! the user. Whoever asks has to check permissions. There is one thread for it, and no thread
//! and no connection while nobody asks or watches.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::audio::{self, Device, Link, Sound, lock};
use crate::builtin::monitor::Readings;
use crate::player::bus::{Bus, News, Order};
use crate::player::cover;
use crate::player::state::{Player, Players};
use crate::worker::{Number, spawn};

/// Somebody who asks once often asks again soon.
const IDLE: Duration = Duration::from_secs(10);
/// How long an answer may wait for a connection or a cover.
const PATIENCE: Duration = Duration::from_secs(3);
/// Between two messages about the same thing.
const EVERY: Duration = Duration::from_secs(1);
/// The load of the processor is the difference between two moments.
const MOMENT: Duration = Duration::from_millis(250);

#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// `cpu` and `memory` in percent, `memory_used` and `memory_all` in bytes, `temperature` in
    /// degrees Celsius, `download` and `upload` in bytes for each second. Null if unknown.
    System,
    /// Null without a player. `position` and `length` are seconds, `volume` is from 0 to 1.
    Player,
    PlayerDo(PlayerDo),
    /// `outputs` and `inputs`, each with `id`, `name`, `level` from 0 to 1, `muted` and
    /// `is_default`.
    Sound,
    SetSound {
        /// None is the default output.
        id: Option<String>,
        level: Option<f64>,
        muted: Option<bool>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlayerDo {
    Toggle,
    Next,
    Previous,
    /// In seconds from the start.
    Seek {
        to: f64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Topic {
    System,
    Player,
    Sound,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Reply {
        id: u64,
        result: Result<Value, String>,
    },
    Changed {
        topic: Topic,
        value: Value,
    },
}

enum Event {
    Ask(u64, Ask),
    Watch(Topic, bool),
    News(Number, News),
    Sound(Number, Option<Sound>),
    Cover(String, Option<String>),
    Stop,
}

type Tell = Arc<dyn Fn(Answer) + Send + Sync>;
/// The way to the thread, while there is one.
type Way = Arc<Mutex<Option<Sender<Event>>>>;

pub struct Services {
    way: Way,
    tell: Tell,
}

impl Services {
    /// `answer` is called on a thread of its own. It must return soon.
    pub fn start(answer: impl Fn(Answer) + Send + Sync + 'static) -> Self {
        Self {
            way: Way::default(),
            tell: Arc::new(answer),
        }
    }

    pub fn ask(&self, id: u64, ask: Ask) {
        self.send(Event::Ask(id, ask));
    }

    /// Tells the value at first and after each change, at most once a second.
    pub fn watch(&self, topic: Topic, is_on: bool) {
        self.send(Event::Watch(topic, is_on));
    }

    fn send(&self, event: Event) {
        let mut way = lock(&self.way);
        if way.is_none() {
            if matches!(event, Event::Watch(_, false)) {
                return;
            }
            let (events, inbox) = channel();
            let desk = Desk::new(events.clone(), self.tell.clone());
            let shared = self.way.clone();
            spawn("services", move || desk.run(&inbox, &shared));
            *way = Some(events);
        }
        if let Some(events) = way.as_ref() {
            let _ = events.send(event);
        }
    }
}

impl Drop for Services {
    fn drop(&mut self) {
        if let Some(events) = lock(&self.way).take() {
            let _ = events.send(Event::Stop);
        }
    }
}

/// What is told about one topic without being asked.
#[derive(Default)]
struct Watched {
    is_on: bool,
    /// The last value and when it was told.
    told: Option<(Value, Instant)>,
}

/// None of the connections exists before something needs it.
struct Desk {
    events: Sender<Event>,
    tell: Tell,
    waiting: Vec<(u64, Ask, Instant)>,
    watched: [Watched; 3],
    readings: Option<(Readings, Instant)>,
    bus: Option<Bus>,
    /// Not before this, when the bus is gone.
    retry: Instant,
    /// All players have been heard.
    is_ready: bool,
    players: Players,
    /// The address, and the picture once it is there.
    cover: Option<(String, Option<String>)>,
    is_loading: bool,
    link: Option<Link>,
    /// Some(None) means that there is no sound server.
    sound: Option<Option<Sound>>,
    used: Instant,
}

const TOPICS: [Topic; 3] = [Topic::System, Topic::Player, Topic::Sound];

impl Desk {
    fn new(events: Sender<Event>, tell: Tell) -> Self {
        Self {
            events,
            tell,
            waiting: Vec::new(),
            watched: Default::default(),
            readings: None,
            bus: None,
            retry: Instant::now(),
            is_ready: false,
            players: Players::default(),
            cover: None,
            is_loading: false,
            link: None,
            sound: None,
            used: Instant::now(),
        }
    }

    fn run(mut self, inbox: &Receiver<Event>, way: &Way) {
        loop {
            let now = Instant::now();
            let wait = self.next(now).saturating_duration_since(now);
            match inbox.recv_timeout(wait) {
                Ok(Event::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(event) => self.handle(event, Instant::now()),
                Err(RecvTimeoutError::Timeout) => {}
            }
            let now = Instant::now();
            for name in self.players.due(now) {
                if let Some(bus) = &self.bus {
                    bus.order(&name, Order::Position);
                }
            }
            self.serve(now);
            if self.is_idle(now) {
                // Nobody can send while this is locked, so nothing gets lost.
                let mut way = lock(way);
                match inbox.try_recv() {
                    Ok(Event::Stop) => return,
                    Ok(event) => {
                        drop(way);
                        self.handle(event, now);
                    }
                    Err(_) => {
                        *way = None;
                        return;
                    }
                }
            }
        }
    }

    fn is_idle(&self, now: Instant) -> bool {
        self.waiting.is_empty()
            && !self.watched.iter().any(|one| one.is_on)
            && now >= self.used + IDLE
    }

    fn next(&self, now: Instant) -> Instant {
        let mut next = self.used + IDLE;
        if self.watched.iter().any(|one| one.is_on) {
            next = now + Duration::from_secs(3600);
        }
        for (_, _, until) in &self.waiting {
            next = next.min(*until);
        }
        if let Some((readings, due)) = &self.readings
            && (self.is_wanted(Topic::System) || !readings.is_complete())
        {
            next = next.min(*due);
        }
        if self.bus.is_none() && self.is_wanted(Topic::Player) {
            next = next.min(self.retry);
        }
        for (place, one) in self.watched.iter().enumerate() {
            // The news that came too soon after the last.
            if let Some((_, at)) = one.told.as_ref().filter(|_| one.is_on && place > 0)
                && now < *at + EVERY
            {
                next = next.min(*at + EVERY);
            }
        }
        next.min(self.players.next().unwrap_or(next))
    }

    fn is_wanted(&self, topic: Topic) -> bool {
        let asks = |ask: &Ask| {
            topic
                == match ask {
                    Ask::System => Topic::System,
                    Ask::Player | Ask::PlayerDo(_) => Topic::Player,
                    Ask::Sound | Ask::SetSound { .. } => Topic::Sound,
                }
        };
        self.watched[topic as usize].is_on || self.waiting.iter().any(|(_, ask, _)| asks(ask))
    }

    fn handle(&mut self, event: Event, now: Instant) {
        match event {
            Event::Ask(id, ask) => {
                self.used = now;
                self.waiting.push((id, ask, now + PATIENCE));
            }
            Event::Watch(topic, is_on) => {
                self.used = now;
                self.watched[topic as usize] = Watched { is_on, told: None };
            }
            // The last words of a connection that was given up.
            Event::News(number, _) if self.bus.as_ref().is_none_or(|bus| bus.number != number) => {}
            Event::Sound(number, _)
                if self.link.as_ref().is_none_or(|link| link.number != number) => {}
            Event::News(_, news) => {
                match news {
                    News::Ready => self.is_ready = true,
                    News::Lost => {
                        // Without a bus there is no player, which is an answer, too.
                        self.is_ready = true;
                        self.bus = None;
                        self.retry = now + audio::AGAIN;
                    }
                    _ => {}
                }
                self.players.hear(news, now);
            }
            Event::Sound(_, sound) => self.sound = Some(sound),
            Event::Cover(address, picture) => {
                self.is_loading = false;
                self.cover = Some((address, picture));
            }
            Event::Stop => {}
        }
    }

    /// Connects to what is needed, and answers what can be answered.
    fn serve(&mut self, now: Instant) {
        if self.is_wanted(Topic::System) {
            let (readings, due) = self.readings.get_or_insert_with(|| (Readings::new(), now));
            if now >= *due {
                readings.read();
                let wait = if readings.is_complete() {
                    EVERY
                } else {
                    MOMENT
                };
                *due = now + wait;
            }
        } else {
            self.readings = None;
        }
        if self.is_wanted(Topic::Player) {
            if self.bus.is_none() && now >= self.retry {
                let events = self.events.clone();
                self.is_ready = false;
                self.bus = Some(Bus::connect(move |number, news| {
                    events.send(Event::News(number, news)).is_ok()
                }));
            }
            self.want_cover();
        }
        if self.is_wanted(Topic::Sound) && self.link.is_none() {
            let events = self.events.clone();
            self.link = Some(audio::connect(move |number, sound| {
                events.send(Event::Sound(number, sound)).is_ok()
            }));
        }
        for (id, ask, until) in std::mem::take(&mut self.waiting) {
            match self.answer(&ask, now >= until, now) {
                Some(result) => {
                    // Somebody who asks often keeps the connections.
                    self.used = now;
                    (self.tell)(Answer::Reply { id, result });
                }
                None => self.waiting.push((id, ask, until)),
            }
        }
        for topic in TOPICS {
            self.tell_changed(topic, now);
        }
        // Not used by anybody for a while.
        if now >= self.used + IDLE {
            if !self.is_wanted(Topic::Player) {
                self.bus = None;
                self.players = Players::default();
                self.cover = None;
            }
            if !self.is_wanted(Topic::Sound) {
                self.link = None;
                self.sound = None;
            }
        }
    }

    fn tell_changed(&mut self, topic: Topic, now: Instant) {
        let watched = &self.watched[topic as usize];
        let is_soon = |(_, at): &(Value, Instant)| now < *at + EVERY;
        if !watched.is_on || watched.told.as_ref().is_some_and(is_soon) {
            return;
        }
        let ask = match topic {
            Topic::System => Ask::System,
            Topic::Player => Ask::Player,
            Topic::Sound => Ask::Sound,
        };
        let Some(Ok(value)) = self.answer(&ask, false, now) else {
            return;
        };
        let told = self.watched[topic as usize].told.as_ref();
        let is_new = told.is_none_or(|(old, at)| is_other(old, &value, now - *at));
        if is_new {
            self.watched[topic as usize].told = Some((value.clone(), now));
            (self.tell)(Answer::Changed { topic, value });
        }
    }

    /// None while something is missing that may still come.
    fn answer(&mut self, ask: &Ask, is_late: bool, now: Instant) -> Option<Result<Value, String>> {
        match ask {
            Ask::System => {
                let (readings, _) = self.readings.as_ref()?;
                let is_there = readings.is_complete() || is_late;
                is_there.then(|| Ok(readings.values()))
            }
            Ask::Player => {
                if !self.is_ready && !is_late || self.is_loading && !is_late {
                    return None;
                }
                let player = self.players.find("any");
                Some(Ok(player.map_or(Value::Null, |player| {
                    describe(player, self.cover.as_ref(), now)
                })))
            }
            Ask::PlayerDo(what) => {
                if !self.is_ready && !is_late {
                    return None;
                }
                Some(self.order(*what, now))
            }
            Ask::Sound => match &self.sound {
                Some(Some(sound)) => Some(Ok(json!({
                    "outputs": sound.outputs.iter().map(device).collect::<Vec<_>>(),
                    "inputs": sound.inputs.iter().map(device).collect::<Vec<_>>(),
                }))),
                Some(None) => Some(Err(NO_SOUND.into())),
                None => is_late.then(|| Err(NO_SOUND.into())),
            },
            Ask::SetSound { id, level, muted } => match &self.sound {
                Some(Some(sound)) => {
                    let link = self.link.as_ref()?;
                    Some(set_sound(link, sound, id.as_deref(), *level, *muted))
                }
                Some(None) => Some(Err(NO_SOUND.into())),
                None => is_late.then(|| Err(NO_SOUND.into())),
            },
        }
    }

    fn order(&mut self, what: PlayerDo, now: Instant) -> Result<Value, String> {
        let player = self.players.find("any").ok_or("No player is running")?;
        let order = match what {
            PlayerDo::Toggle => Order::PlayPause,
            PlayerDo::Next => Order::Next,
            PlayerDo::Previous => Order::Previous,
            PlayerDo::Seek { to } => {
                if player.track.length <= 0 || !to.is_finite() {
                    return Err("The length of this track is unknown".into());
                }
                if !player.can_seek() {
                    return Err("One cannot move in what plays now".into());
                }
                let to = (to.max(0.0) * 1e6) as i64;
                player.seek(to.min(player.track.length), now)
            }
        };
        let name = self.players.order("any", &order, now);
        let (Some(name), Some(bus)) = (name, &self.bus) else {
            return Err("No player is running".into());
        };
        bus.order(&name, order);
        Ok(Value::Null)
    }

    /// Loads the picture on another thread, because it may come from the internet.
    fn want_cover(&mut self) {
        if self.is_loading {
            return;
        }
        let Some(player) = self.players.find("any") else {
            return;
        };
        let art = player.track.art.clone();
        if art.is_empty()
            || cover::own(&player.track).is_some()
            || self.cover.as_ref().is_some_and(|(known, _)| *known == art)
        {
            return;
        }
        self.is_loading = true;
        let events = self.events.clone();
        spawn("cover", move || {
            let picture = cover::load(&art).and_then(|path| cover::as_address(&path));
            let _ = events.send(Event::Cover(art, picture));
        });
    }
}

const NO_SOUND: &str = "The sound server is not running";

/// The position runs by itself, so only a jump is a change.
fn is_other(old: &Value, new: &Value, passed: Duration) -> bool {
    let (Some(from), Some(to)) = (old["position"].as_f64(), new["position"].as_f64()) else {
        return old != new;
    };
    let mut same = old.clone();
    same["position"] = new["position"].clone();
    let runs = if old["is_playing"] == true {
        passed.as_secs_f64()
    } else {
        0.0
    };
    same != *new || (to - from - runs).abs() > 1.5
}

fn describe(player: &Player, cover: Option<&(String, Option<String>)>, now: Instant) -> Value {
    let track = &player.track;
    let loaded = cover.filter(|(address, _)| *address == track.art);
    let loaded = loaded.and_then(|(_, picture)| picture.as_deref());
    let seconds = |micros: i64| (micros as f64 / 1000.0).round() / 1000.0;
    json!({
        "player": player.name,
        "title": track.title,
        "artist": track.artist,
        "album": track.album,
        "is_playing": player.plays(),
        "position": seconds(player.position(now)),
        "length": seconds(track.length),
        "volume": player.volume(),
        "cover": cover::own(track).or(loaded),
    })
}

fn device(device: &Device) -> Value {
    // 0.8, not 0.800003.
    let level = (f64::from(device.what.volume()) * 1000.0).round() / 1000.0;
    json!({
        "id": device.id,
        "name": device.what.name,
        "level": level,
        "muted": device.what.muted,
        "is_default": device.is_default,
    })
}

fn set_sound(
    link: &Link,
    sound: &Sound,
    id: Option<&str>,
    level: Option<f64>,
    muted: Option<bool>,
) -> Result<Value, String> {
    let target = find_device(sound, id).ok_or("There is no such device")?;
    if let Some(level) = level {
        if !level.is_finite() {
            return Err("The level is not a number".into());
        }
        link.set_volume(&target.what, level.clamp(0.0, 1.0) as f32)?;
    }
    if let Some(muted) = muted {
        link.set_mute(&target.what, muted)?;
    }
    Ok(Value::Null)
}

fn find_device<'a>(sound: &'a Sound, id: Option<&str>) -> Option<&'a Device> {
    match id {
        None => sound.outputs.iter().find(|device| device.is_default),
        Some(id) => {
            let mut all = sound.outputs.iter().chain(&sound.inputs);
            all.find(|device| device.id == id)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{Kind, Volumed};
    use crate::player::bus::{Change, Track};
    use crate::player::state::Status;

    fn desk() -> (Desk, Receiver<Answer>, Receiver<Event>) {
        let (events, inbox) = channel();
        let (sender, answers) = channel();
        let tell = Arc::new(move |answer| {
            let _ = sender.send(answer);
        });
        (Desk::new(events, tell), answers, inbox)
    }

    fn hear(desk: &mut Desk, news: News, now: Instant) {
        let number = desk.bus.as_ref().unwrap().number;
        desk.handle(Event::News(number, news), now);
    }

    fn song(title: &str) -> News {
        let track = Track {
            id: "/track/1".into(),
            title: title.into(),
            length: 200_000_000,
            ..Track::default()
        };
        News::Changed(
            "spotify".into(),
            Change {
                status: Some(Status::Plays),
                track: Some(track),
                volume: Some(0.5),
                ..Change::default()
            },
        )
    }

    #[test]
    fn a_player_answers_once_it_is_known() {
        let (mut desk, answers, _inbox) = desk();
        let (bus, orders) = Bus::fake();
        desk.bus = Some(bus);
        let now = Instant::now();
        desk.handle(Event::Ask(1, Ask::Player), now);
        desk.serve(now);
        assert!(answers.try_recv().is_err());
        hear(&mut desk, song("One"), now);
        hear(&mut desk, News::Ready, now);
        desk.serve(now + Duration::from_secs(2));
        let Ok(Answer::Reply { id: 1, result }) = answers.try_recv() else {
            panic!("no answer");
        };
        let value = result.unwrap();
        assert_eq!(value["title"], "One");
        assert_eq!(value["position"], 2.0);
        assert_eq!(value["length"], 200.0);
        assert_eq!(value["is_playing"], true);

        desk.handle(
            Event::Ask(2, Ask::PlayerDo(PlayerDo::Seek { to: 500.0 })),
            now,
        );
        desk.serve(now);
        assert_eq!(
            answers.try_recv(),
            Ok(Answer::Reply {
                id: 2,
                result: Ok(Value::Null)
            })
        );
        let (name, order) = orders.try_recv().unwrap();
        assert_eq!(name, "spotify");
        assert!(matches!(
            order,
            Order::Seek {
                to: 200_000_000,
                ..
            }
        ));
    }

    #[test]
    fn a_watched_player_tells_changes_but_not_the_time() {
        let (mut desk, answers, _inbox) = desk();
        let (bus, _orders) = Bus::fake();
        desk.bus = Some(bus);
        let start = Instant::now();
        let at = |millis| start + Duration::from_millis(millis);
        hear(&mut desk, song("One"), start);
        hear(&mut desk, News::Ready, start);
        desk.handle(Event::Watch(Topic::Player, true), start);
        desk.serve(start);
        assert_eq!(answers.try_iter().count(), 1);
        desk.serve(at(5000));
        assert_eq!(answers.try_iter().count(), 0);
        let jump = News::Position("spotify".into(), 90_000_000);
        hear(&mut desk, jump, at(6000));
        desk.serve(at(6000));
        assert_eq!(answers.try_iter().count(), 1);
        // Not twice in a second, but later for sure.
        hear(&mut desk, song("Two"), at(6200));
        desk.serve(at(6200));
        assert_eq!(answers.try_iter().count(), 0);
        assert!(desk.next(at(6200)) <= at(7000));
        desk.serve(at(7000));
        assert_eq!(answers.try_iter().count(), 1);
        desk.handle(Event::Watch(Topic::Player, false), at(7000));
        hear(&mut desk, song("Three"), at(9000));
        desk.serve(at(9000));
        assert_eq!(answers.try_iter().count(), 0);
        assert!(desk.bus.is_some() && !desk.is_idle(at(9000)));
        desk.serve(at(18_000));
        assert!(desk.bus.is_none() && desk.is_idle(at(18_000)));
    }

    #[test]
    fn the_last_words_of_an_old_connection_do_not_count() {
        let (mut desk, _answers, _inbox) = desk();
        let now = Instant::now();
        let (old, old_link) = (Bus::fake().0.number, Link::fake().number);
        let (bus, _orders) = Bus::fake();
        desk.bus = Some(bus);
        desk.link = Some(Link::fake());
        hear(&mut desk, song("New"), now);
        for news in [song("Old"), News::Ready, News::Lost] {
            desk.handle(Event::News(old, news), now);
        }
        desk.handle(Event::Sound(old_link, None), now);
        assert!(desk.bus.is_some() && !desk.is_ready && desk.sound.is_none());
        assert_eq!(desk.players.find("any").unwrap().track.title, "New");
        hear(&mut desk, News::Lost, now);
        assert!(desk.bus.is_none());
    }

    #[test]
    fn devices_have_names_and_levels() {
        let half = pulseaudio::protocol::ChannelVolume::norm(2);
        let speakers = Device {
            id: "output:speakers".into(),
            is_default: true,
            what: Volumed {
                kind: Kind::Output,
                name: "Speakers".into(),
                parts: vec![(3, half)],
                muted: false,
            },
        };
        let sound = Sound {
            outputs: vec![speakers],
            ..Sound::default()
        };
        let (mut desk, answers, _inbox) = desk();
        desk.link = Some(Link::fake());
        desk.sound = Some(Some(sound));
        let now = Instant::now();
        desk.handle(Event::Ask(1, Ask::Sound), now);
        let set = |id: Option<&str>| Ask::SetSound {
            id: id.map(Into::into),
            level: Some(0.4),
            muted: None,
        };
        desk.handle(Event::Ask(2, set(Some("output:none"))), now);
        desk.handle(Event::Ask(3, set(None)), now);
        desk.serve(now);
        let results: Vec<Result<Value, String>> = answers
            .try_iter()
            .map(|answer| match answer {
                Answer::Reply { result, .. } => result,
                Answer::Changed { .. } => panic!("nobody watches"),
            })
            .collect();
        let first = &results[0].as_ref().unwrap()["outputs"][0];
        assert_eq!(first["name"], "Speakers");
        assert_eq!(
            (&first["level"], &first["is_default"]),
            (&json!(1.0), &json!(true))
        );
        assert_eq!(results[1], Err("There is no such device".into()));
        // The device was found, but the fake has no server.
        assert_eq!(results[2], Err(NO_SOUND.into()));
    }

    #[test]
    fn the_thread_ends_when_nobody_needs_it() {
        let (sender, answers) = channel();
        let services = Services::start(move |answer| {
            let _ = sender.send(answer);
        });
        services.watch(Topic::System, false);
        assert!(lock(&services.way).is_none());
        services.ask(7, Ask::System);
        let Ok(Answer::Reply { id: 7, result }) = answers.recv_timeout(Duration::from_secs(5))
        else {
            panic!("no answer");
        };
        let value = result.unwrap();
        let memory = value["memory"].as_f64().unwrap();
        assert!(memory > 0.0 && memory <= 100.0);
        assert!(value["cpu"].is_number());
        assert!(value["memory_all"].as_f64().unwrap() > 1e8);
    }

    /// Only reads. `cargo test real_values -- --ignored --nocapture`
    #[test]
    #[ignore = "needs the session of a user"]
    fn real_values() {
        let (sender, answers) = channel();
        let services = Services::start(move |answer| {
            let _ = sender.send(answer);
        });
        for (id, ask) in [(1, Ask::System), (2, Ask::Player), (3, Ask::Sound)] {
            services.ask(id, ask);
        }
        for _ in 0..3 {
            let answer = answers.recv_timeout(Duration::from_secs(8)).unwrap();
            let Answer::Reply { id, result } = answer else {
                panic!("nobody watches");
            };
            // What the user plays is nobody's business.
            let keys = result.map(|value| match value {
                Value::Object(all) => all
                    .iter()
                    .map(|(key, value)| match value {
                        Value::Array(list) => format!("{key}: {}", list.len()),
                        Value::Null => format!("{key}: null"),
                        _ => key.clone(),
                    })
                    .collect(),
                other => vec![other.to_string()],
            });
            println!("{id}: {keys:?}");
        }
        let start = Instant::now();
        while lock(&services.way).is_some() {
            assert!(start.elapsed() < IDLE * 2);
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}
