// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What the players do now. The position is counted here between two messages.

use std::time::{Duration, Instant};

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
    /// As MPRIS calls them.
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "None",
            Self::All => "Playlist",
            Self::One => "Track",
        }
    }

    pub fn from_name(name: &str) -> Self {
        match name {
            "Playlist" => Self::All,
            "Track" => Self::One,
            _ => Self::Off,
        }
    }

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

#[derive(Clone, Debug)]
pub struct Player {
    /// The end of the bus name.
    pub name: String,
    pub status: Status,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// None for a player without a volume.
    volume: Option<f64>,
    wanted: Option<(f64, Instant)>,
    rate: f64,
    pub track: Track,
    position: (i64, Instant),
    check: Option<Instant>,
    /// When it last started or changed something, to find the one that matters.
    active: Instant,
}

impl Player {
    fn new(name: &str, now: Instant) -> Self {
        Self {
            name: name.into(),
            status: Status::Stopped,
            shuffle: false,
            repeat: Repeat::Off,
            volume: None,
            wanted: None,
            rate: 1.0,
            track: Track::default(),
            position: (0, now),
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
                self.check = Some(now + CHECK);
            }
            self.track = track;
            self.active = now;
        }
        self.shuffle = change.shuffle.unwrap_or(self.shuffle);
        self.repeat = change.repeat.unwrap_or(self.repeat);
        self.volume = change.volume.or(self.volume);
    }
}

#[derive(Default)]
pub struct Players {
    list: Vec<Player>,
}

impl Players {
    pub fn hear(&mut self, news: News, now: Instant) {
        match news {
            News::Changed(name, change) => self.entry(&name, now).change(change, now),
            News::Position(name, position) => {
                self.entry(&name, now).position = (position, now);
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
        let fits = |player: &&Player| wanted == "any" || base(&player.name) == wanted;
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
                player.check = Some(now + CHECK);
            }
            _ => {}
        }
        Some(name)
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
        volumes.chain(checks).min()
    }

    /// For the choices in the settings.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.list.iter().map(|player| base(&player.name))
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
