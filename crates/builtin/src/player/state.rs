// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What the players do now. The position is counted here between two messages.

use std::time::{Duration, Instant};

use super::Service;
use super::bus::{Change, News, Order, Track};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    Plays,
    Paused,
    #[default]
    Stopped,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

impl Repeat {
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }
}

/// A player may still tell its volume from before the last step for this long.
const SETTLE: Duration = Duration::from_millis(600);
/// Some players tell no position for a new track, or one from before. It is asked for once
/// when the track has settled.
const CHECK: Duration = Duration::from_millis(1500);
/// While somebody turns quickly, the player gets one call in this time.
const PACE: Duration = Duration::from_millis(250);
/// Steps that follow each other faster than this are meant to go far.
const QUICK: Duration = Duration::from_millis(100);
/// So much of the track is left at least, in microseconds. At its very end the next one would start.
const END: i64 = 3_000_000;

/// The steps of a dial through the track.
#[derive(Clone, Debug)]
struct Steps {
    last: Instant,
    is_forward: bool,
    /// Quick steps in a row.
    run: u32,
    /// In microseconds, not sent yet.
    by: i64,
    sent: Option<Instant>,
}

impl Steps {
    /// When to send them. None when the player knows everything.
    fn due(&self) -> Option<Instant> {
        let due = self.sent.map_or(self.last, |sent| sent + PACE);
        (self.by != 0).then_some(due)
    }

    /// The player may still tell a position from before them.
    fn is_ahead(&self, now: Instant) -> bool {
        self.by != 0 || self.sent.is_some_and(|sent| now < sent + SETTLE)
    }
}

#[derive(Clone, Debug)]
pub struct Player {
    /// The end of the bus name.
    pub name: String,
    /// See `Change::title`.
    pub title: Option<String>,
    /// See `Change::sounds`. Empty when nobody knows them.
    pub sounds: Vec<String>,
    pub status: Status,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// None for a player without a volume.
    volume: Option<f64>,
    wanted: Option<(f64, Instant)>,
    rate: f64,
    pub track: Track,
    position: (i64, Instant),
    can_seek: bool,
    steps: Option<Steps>,
    check: Option<Instant>,
    /// When it last started or changed something, to find the one that matters.
    active: Instant,
}

impl Player {
    fn new(name: &str, now: Instant) -> Self {
        Self {
            name: name.into(),
            title: None,
            sounds: Vec::new(),
            status: Status::Stopped,
            shuffle: false,
            repeat: Repeat::Off,
            volume: None,
            wanted: None,
            rate: 1.0,
            track: Track::default(),
            position: (0, now),
            can_seek: true,
            steps: None,
            check: None,
            active: now,
        }
    }

    pub fn plays(&self) -> bool {
        self.status == Status::Plays
    }

    /// In microseconds.
    pub fn position(&self, now: Instant) -> i64 {
        let (from, since) = self.position;
        let passed = if self.plays() {
            let passed = now.saturating_duration_since(since).as_micros() as f64;
            (passed * self.rate) as i64
        } else {
            0
        };
        let position = (from + passed).max(0);
        if self.track.length > 0 {
            position.min(self.track.length)
        } else {
            position
        }
    }

    pub fn volume(&self) -> Option<f64> {
        self.wanted.map(|(volume, _)| volume).or(self.volume)
    }

    /// False for ads and live streams, for example.
    pub fn can_seek(&self) -> bool {
        self.can_seek && self.track.length > 0
    }

    /// To a place in microseconds.
    pub fn seek(&self, to: i64, now: Instant) -> Order {
        Order::Seek {
            track: self.track.id.clone(),
            to,
            by: to - self.position(now),
        }
    }

    /// Shows the new place at once. The player hears of it from `Players::sent`.
    fn step(&mut self, steps: i32, size: i64, now: Instant) {
        let from = self.position(now);
        let is_forward = steps > 0;
        let old = self.steps.take();
        let is_quick = old.as_ref().is_some_and(|old| {
            old.is_forward == is_forward && now.saturating_duration_since(old.last) < QUICK
        });
        let old = old.map(|old| (old.run, old.by, old.sent));
        let (run, by, sent) = old.unwrap_or_default();
        let run = if is_quick {
            run.saturating_add(steps.unsigned_abs())
        } else {
            0
        };
        let size = size * i64::from(1 + (run / 3).min(5));
        let last = (self.track.length - END).max(from);
        let to = (from + i64::from(steps) * size).clamp(0, last);
        self.position = (to, now);
        self.steps = Some(Steps {
            last: now,
            is_forward,
            run,
            by: by + to - from,
            sent,
        });
    }

    fn change(&mut self, change: Change, now: Instant) {
        // Before the status changes, because the position runs only while it plays.
        let position = self.position(now);
        self.position = (position, now);
        if let Some(rate) = change.rate.filter(|rate| *rate > 0.0) {
            self.rate = rate;
        }
        if let Some(status) = change.status.filter(|status| *status != self.status) {
            self.status = status;
            self.active = now;
            self.check = Some(now + CHECK);
        }
        if let Some(track) = change.track.filter(|track| *track != self.track) {
            if track.id != self.track.id || track.title != self.track.title {
                self.position = (0, now);
                self.steps = None;
                self.check = Some(now + CHECK);
            }
            self.track = track;
            self.active = now;
        }
        self.title = change.title.or(self.title.take());
        if let Some(sounds) = change.sounds {
            self.sounds = sounds;
        }
        self.shuffle = change.shuffle.unwrap_or(self.shuffle);
        self.repeat = change.repeat.unwrap_or(self.repeat);
        self.volume = change.volume.or(self.volume);
        self.can_seek = change.can_seek.unwrap_or(self.can_seek);
    }
}

#[derive(Default)]
pub struct Players {
    list: Vec<Player>,
    /// Its id stands for all programs that play it.
    service: Option<&'static Service>,
}

impl Players {
    pub fn of(service: &'static Service) -> Self {
        Self {
            list: Vec::new(),
            service: Some(service),
        }
    }

    pub fn hear(&mut self, news: News, now: Instant) {
        match news {
            News::Changed(name, change) => self.entry(&name, now).change(change, now),
            News::Position(name, position) => {
                let player = self.entry(&name, now);
                if !player
                    .steps
                    .as_ref()
                    .is_some_and(|steps| steps.is_ahead(now))
                {
                    player.position = (position, now);
                }
            }
            News::Gone(name) => self.list.retain(|player| player.name != name),
            News::Lost => self.list.clear(),
            News::Ready => {}
        }
    }

    fn entry(&mut self, name: &str, now: Instant) -> &mut Player {
        let place = self.list.iter().position(|player| player.name == name);
        let place = place.unwrap_or_else(|| {
            self.list.push(Player::new(name, now));
            self.list.len() - 1
        });
        &mut self.list[place]
    }

    /// `any` is the one that plays, or did last. A browser adds `.instance123` to its name.
    pub fn find(&self, wanted: &str) -> Option<&Player> {
        let service = self.service.filter(|service| service.id == wanted);
        let fits = |player: &&Player| {
            let name = base(&player.name);
            wanted == "any" || name == wanted || service.is_some_and(|service| service.owns(name))
        };
        let fitting = self.list.iter().filter(fits);
        fitting.max_by_key(|player| (player.plays(), player.active))
    }

    /// Changes what is shown at once, before the player confirms it. None without a player.
    pub fn order(&mut self, wanted: &str, order: &Order, now: Instant) -> Option<String> {
        let name = self.find(wanted)?.name.clone();
        let player = self.entry(&name, now);
        match order {
            Order::Volume(volume) => player.wanted = Some((*volume, now + SETTLE)),
            Order::Seek { to, .. } => {
                player.position = (*to, now);
                player.steps = None;
                player.check = Some(now + CHECK);
            }
            _ => {}
        }
        Some(name)
    }

    /// Moves in the track of a player, `size` microseconds for each step.
    pub fn step(&mut self, name: &str, steps: i32, size: i64, now: Instant) {
        self.entry(name, now).step(steps, size, now);
    }

    /// What the players have to hear about these steps now. Quick ones are sent together.
    pub fn sent(&mut self, now: Instant) -> Vec<(String, Order)> {
        let mut orders = Vec::new();
        for player in &mut self.list {
            let to = player.position(now);
            let Some(steps) = &mut player.steps else {
                continue;
            };
            if steps.due().is_none_or(|due| now < due) {
                continue;
            }
            let by = std::mem::take(&mut steps.by);
            steps.sent = Some(now);
            player.check = Some(now + CHECK);
            let track = player.track.id.clone();
            orders.push((player.name.clone(), Order::Seek { track, to, by }));
        }
        orders
    }

    /// Players whose position has to be asked for now.
    pub fn due(&mut self, now: Instant) -> Vec<String> {
        let mut due = Vec::new();
        for player in &mut self.list {
            if player.wanted.is_some_and(|(_, until)| now >= until) {
                player.wanted = None;
            }
            if player.check.is_some_and(|check| now >= check) {
                player.check = None;
                due.push(player.name.clone());
            }
        }
        due
    }

    pub fn next(&self) -> Option<Instant> {
        let volumes = self.list.iter().filter_map(|player| Some(player.wanted?.1));
        let checks = self.list.iter().filter_map(|player| player.check);
        let steps = self
            .list
            .iter()
            .filter_map(|player| player.steps.as_ref()?.due());
        volumes.chain(checks).chain(steps).min()
    }

    /// For the choices in the settings.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.list.iter().map(|player| base(&player.name))
    }

    /// The one that makes the sound of this app.
    pub fn of_sound(&self, app: &str) -> Option<&Player> {
        let mut list = self.list.iter();
        list.find(|player| player.sounds.iter().any(|sound| sound == app))
    }

    /// With the same order as `names`.
    pub fn titles(&self) -> impl Iterator<Item = Option<&str>> {
        self.list.iter().map(|player| player.title.as_deref())
    }
}

pub fn base(name: &str) -> &str {
    name.split_once(".instance").map_or(name, |(base, _)| base)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: &str, seconds: i64) -> Track {
        Track {
            id: id.into(),
            title: id.into(),
            length: seconds * 1_000_000,
            ..Track::default()
        }
    }

    fn plays(id: &str) -> Change {
        Change {
            status: Some(Status::Plays),
            track: Some(track(id, 100)),
            ..Change::default()
        }
    }

    fn seconds(count: u64) -> Duration {
        Duration::from_secs(count)
    }

    #[test]
    fn the_position_runs_between_messages() {
        let start = Instant::now();
        let mut players = Players::default();
        players.hear(News::Changed("a".into(), plays("one")), start);
        players.hear(News::Position("a".into(), 10_000_000), start);
        let position = |players: &Players, at| players.find("a").unwrap().position(at) / 1_000_000;
        assert_eq!(position(&players, start + seconds(5)), 15);
        assert_eq!(position(&players, start + seconds(500)), 100);
        let paused = Change {
            status: Some(Status::Paused),
            ..Change::default()
        };
        players.hear(News::Changed("a".into(), paused), start + seconds(5));
        assert_eq!(position(&players, start + seconds(50)), 15);
        players.hear(News::Changed("a".into(), plays("two")), start + seconds(60));
        assert_eq!(position(&players, start + seconds(63)), 3);
    }

    #[test]
    fn the_position_is_checked_once_after_a_new_track() {
        let start = Instant::now();
        let mut players = Players::default();
        players.hear(News::Changed("a".into(), plays("one")), start);
        assert_eq!(players.next(), Some(start + CHECK));
        assert!(players.due(start).is_empty());
        assert_eq!(players.due(start + CHECK), ["a"]);
        assert_eq!(players.next(), None);
    }

    #[test]
    fn any_is_the_one_that_plays() {
        let start = Instant::now();
        let mut players = Players::default();
        players.hear(News::Changed("a".into(), plays("one")), start);
        let paused = Change {
            status: Some(Status::Paused),
            ..plays("two")
        };
        let name = "firefox.instance_1_2".to_string();
        players.hear(News::Changed(name.clone(), paused), start + seconds(1));
        assert_eq!(players.find("any").unwrap().name, "a");
        assert_eq!(players.find("firefox").unwrap().name, name);
        assert!(players.find("spotify").is_none());
        players.hear(News::Gone("a".into()), start);
        assert_eq!(players.find("any").unwrap().name, name);
    }

    /// Ten seconds into a track of 100, which pauses.
    fn paused() -> (Players, Instant) {
        let start = Instant::now();
        let mut players = Players::default();
        let change = Change {
            status: Some(Status::Paused),
            ..plays("/one")
        };
        players.hear(News::Changed("a".into(), change), start);
        players.hear(News::Position("a".into(), 10_000_000), start);
        (players, start)
    }

    const FIVE: i64 = 5_000_000;

    fn place(players: &Players, at: Instant) -> i64 {
        players.find("a").unwrap().position(at) / 1_000_000
    }

    #[test]
    fn steps_are_shown_at_once_and_sent_together() {
        let (mut players, start) = paused();
        players.step("a", 1, FIVE, start);
        assert_eq!(place(&players, start), 15);
        let seek = |to: i64, by: i64| {
            let track = "/one".into();
            let (to, by) = (to * 1_000_000, by * 1_000_000);
            [("a".to_string(), Order::Seek { track, to, by })]
        };
        assert_eq!(players.sent(start), seek(15, 5));
        let mut now = start;
        for _ in 0..2 {
            now += QUICK;
            players.step("a", 1, FIVE, now);
            assert!(players.sent(now).is_empty());
        }
        assert_eq!(place(&players, now), 25);
        // The answer to the first call comes late.
        players.hear(News::Position("a".into(), 15_000_000), now);
        assert_eq!(place(&players, now), 25);
        assert_eq!(players.next(), Some(start + PACE));
        assert_eq!(players.sent(start + PACE), seek(25, 10));
        assert!(players.sent(start + PACE * 2).is_empty());
        // Later the player is right again.
        let later = start + PACE + SETTLE;
        players.hear(News::Position("a".into(), 24_000_000), later);
        assert_eq!(place(&players, later), 24);
    }

    #[test]
    fn quick_steps_go_further() {
        let (mut players, start) = paused();
        let mut now = start;
        for _ in 0..6 {
            players.step("a", 1, 1_000_000, now);
            now += Duration::from_millis(30);
        }
        // 3 of one second, 3 of two.
        assert_eq!(place(&players, now), 19);
        players.step("a", -1, 1_000_000, now);
        assert_eq!(place(&players, now), 18, "the other way starts slowly");
    }

    #[test]
    fn steps_stay_in_the_track() {
        let (mut players, start) = paused();
        players.step("a", -9, FIVE, start);
        assert_eq!(place(&players, start), 0);
        players.step("a", 90, FIVE, start);
        assert_eq!(place(&players, start), 97);
        // Someone who is already closer to the end does not go back.
        let later = start + seconds(9);
        players.sent(start);
        players.hear(News::Position("a".into(), 99_000_000), later);
        players.step("a", 1, FIVE, later);
        assert_eq!(place(&players, later), 99);
        assert!(players.sent(later).is_empty());
    }

    #[test]
    fn a_new_track_forgets_the_steps() {
        let (mut players, start) = paused();
        players.step("a", 3, FIVE, start);
        players.hear(News::Changed("a".into(), plays("/two")), start);
        assert!(players.sent(start + PACE).is_empty());
        assert_eq!(place(&players, start), 0);
    }

    #[test]
    fn an_old_volume_does_not_jump_back() {
        let start = Instant::now();
        let mut players = Players::default();
        let volume = |volume| Change {
            volume: Some(volume),
            ..Change::default()
        };
        players.hear(News::Changed("a".into(), volume(0.4)), start);
        players.order("a", &Order::Volume(0.5), start);
        players.hear(News::Changed("a".into(), volume(0.45)), start);
        assert_eq!(players.find("a").unwrap().volume(), Some(0.5));
        players.due(start + SETTLE);
        assert_eq!(players.find("a").unwrap().volume(), Some(0.45));
    }
}
