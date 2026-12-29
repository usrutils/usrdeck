// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What pages and other plugins can do with the service, such as Spotify. Only its own app, never another player: the
//! permission for those has another name.

use serde_json::json;

use super::state::Repeat;
use super::*;
use crate::Apis;

macro_rules! apis {
    ($name:literal) => {
        &[
            (
                "state",
                concat!("What plays, or null when ", $name, " is not running"),
            ),
            ("cover", "The cover as a data: address, or null"),
            ("play", "Goes on playing"),
            ("pause", "Pauses"),
            ("toggle", "Plays or pauses"),
            ("next", "Skips to the next track"),
            ("previous", "Goes back to the start or to the track before"),
            ("seek", "Goes to this second of the track"),
            ("shuffle", "Turns shuffle on (true) or off (false)"),
            ("repeat", "Repeats \"off\", \"all\" or \"one\""),
            (
                "volume",
                concat!("Sets the volume in ", $name, ", from 0 to 1"),
            ),
            ("change", "Event: what plays has changed. It has the state"),
        ]
    };
}

pub const SPOTIFY_APIS: Apis = apis!("Spotify");
pub const TIDAL_APIS: Apis = apis!("Tidal");

/// The connection stays this long after a question. A page may ask every few seconds.
const LINGER: Duration = Duration::from_secs(10);
/// Between two events the position runs by itself. More than this is a jump.
const JUMP: f64 = 1.5;

#[derive(Default)]
pub(super) struct Pages {
    /// Somebody wants to hear about changes.
    listened: bool,
    /// All players are known. Before that nobody can say that the app is not running.
    pub(super) is_ready: bool,
    /// Questions that wait until then.
    waiting: Vec<(u64, String, Value)>,
    /// Questions for a cover that is loading.
    covers: Vec<(u64, String)>,
    pub(super) linger: Option<Instant>,
    /// What was told last, and when.
    told: Option<(Value, Instant)>,
}

fn seconds(micros: i64) -> f64 {
    (micros as f64 / 1000.0).round() / 1000.0
}

fn describe(player: &Player, now: Instant) -> Value {
    let track = &player.track;
    let volume = player.volume();
    json!({
        "title": track.title,
        "artist": track.artist,
        "album": track.album,
        "is_playing": player.plays(),
        "position": seconds(player.position(now)),
        "length": seconds(track.length),
        "volume": volume.map(|volume| (volume * 1000.0).round() / 1000.0),
        "shuffle": player.shuffle,
        "repeat": match player.repeat {
            Repeat::Off => "off",
            Repeat::All => "all",
            Repeat::One => "one",
        },
    })
}

fn is_news(old: &Value, new: &Value, passed: Duration) -> bool {
    let (Some(from), Some(to)) = (old["position"].as_f64(), new["position"].as_f64()) else {
        return old != new;
    };
    let runs = match old["is_playing"] == true {
        true => passed.as_secs_f64(),
        false => 0.0,
    };
    let mut same = old.clone();
    same["position"] = new["position"].clone();
    same != *new || (to - from - runs).abs() > JUMP
}

impl Engine {
    /// Something is shown, or somebody listens.
    pub(super) fn is_used(&self) -> bool {
        self.pages.listened || !self.items.is_empty()
    }

    /// Ends the connection when nobody needs it any more.
    pub(super) fn rest(&mut self) {
        if self.is_used() || self.pages.linger.is_some() {
            return;
        }
        self.bus = None;
        self.retry = None;
        self.players = Players::of(self.service);
        self.covers.clear();
        self.pages.is_ready = false;
        self.pages.told = None;
    }

    pub(super) fn listened(&mut self, is_on: bool) {
        self.pages.listened = is_on;
        self.pages.told = None;
        if is_on && self.bus.is_none() && self.retry.is_none() {
            self.connect();
        }
        self.rest();
    }

    pub(super) fn asked(&mut self, id: u64, name: String, with: Value, now: Instant) {
        self.pages.linger = Some(now + LINGER);
        if self.bus.is_none() && self.retry.is_none() {
            self.connect();
        }
        if self.pages.is_ready || self.bus.is_none() {
            self.serve(id, &name, &with, now);
        } else {
            self.pages.waiting.push((id, name, with));
        }
    }

    /// All players are known now, or there will be none.
    pub(super) fn serve_waiting(&mut self, now: Instant) {
        for (id, name, with) in std::mem::take(&mut self.pages.waiting) {
            self.serve(id, &name, &with, now);
        }
    }

    fn serve(&mut self, id: u64, name: &str, with: &Value, now: Instant) {
        let result = match name {
            "state" => {
                let player = self.players.find(self.service.id);
                Ok(player.map_or(Value::Null, |player| describe(player, now)))
            }
            "cover" => {
                self.send_cover(id);
                return;
            }
            _ => self.obey(name, with, now),
        };
        self.out.answer(id, result);
    }

    fn away(&self) -> String {
        format!("{} is not running", self.service.name)
    }

    fn obey(&mut self, name: &str, with: &Value, now: Instant) -> Result<Value, String> {
        let player = self.players.find(self.service.id);
        // A page does not start programs, so it cannot start the app either.
        let player = player.ok_or_else(|| self.away())?;
        let order = match name {
            "play" => Order::Play,
            "pause" => Order::Pause,
            "toggle" => Order::PlayPause,
            "next" => Order::Next,
            "previous" => Order::Previous,
            "seek" => {
                let to = with.as_f64().ok_or("seek takes a number of seconds")?;
                if player.track.length <= 0 {
                    return Err("The length of this track is unknown".into());
                }
                if !player.can_seek() {
                    return Err("One cannot move in what plays now".into());
                }
                player.seek(((to.max(0.0) * 1e6) as i64).min(player.track.length), now)
            }
            "shuffle" => Order::Shuffle(with.as_bool().ok_or("shuffle takes true or false")?),
            "repeat" => Order::Repeat(match with.as_str() {
                Some("off") => Repeat::Off,
                Some("all") => Repeat::All,
                Some("one") => Repeat::One,
                _ => return Err("repeat takes \"off\", \"all\" or \"one\"".into()),
            }),
            "volume" => {
                let level = with.as_f64().filter(|level| (0.0..=1.0).contains(level));
                let level = level.ok_or("volume takes a number from 0 to 1")?;
                if player.volume().is_none() {
                    return Err(format!("{} has no volume now", self.service.name));
                }
                Order::Volume(level)
            }
            _ => return Err(format!("{} does not offer {name}", self.service.name)),
        };
        match self.pass_on(self.service.id, order, now) {
            true => Ok(Value::Null),
            false => Err(self.away()),
        }
    }

    fn send_cover(&mut self, id: u64) {
        let track = self
            .players
            .find(self.service.id)
            .map(|player| &player.track);
        let Some(track) = track else {
            self.out.answer(id, Ok(Value::Null));
            return;
        };
        if let Some(own) = cover::own(track) {
            self.out.answer(id, Ok(own.into()));
            return;
        }
        let art = track.art.clone();
        if art.is_empty() {
            self.out.answer(id, Ok(Value::Null));
            return;
        }
        self.load_cover(&art);
        self.pages.covers.push((id, art));
        self.send_covers();
    }

    /// Those that have been loaded, and those that nothing loads any more.
    pub(super) fn send_covers(&mut self) {
        let covers = &self.covers;
        let is_loading = |art: &String| matches!(covers.get(art), Some(Cover::Loading));
        let waiting = std::mem::take(&mut self.pages.covers).into_iter();
        let (waiting, ready): (Vec<_>, Vec<_>) = waiting.partition(|(_, art)| is_loading(art));
        self.pages.covers = waiting;
        for (id, art) in ready {
            let picture = match self.covers.get(&art) {
                Some(Cover::Ready(path, _)) => cover::as_address(path.as_ref()),
                _ => None,
            };
            self.out.answer(id, Ok(picture.into()));
        }
    }

    pub(super) fn tell_pages(&mut self, now: Instant) {
        if !self.pages.listened || !self.pages.is_ready {
            return;
        }
        let player = self.players.find(self.service.id);
        let state = player.map_or(Value::Null, |player| describe(player, now));
        let told = self.pages.told.as_ref();
        let passed = |at: Instant| now.saturating_duration_since(at);
        if told.is_none_or(|(old, at)| is_news(old, &state, passed(*at))) {
            self.out.emit("change", state.clone());
            self.pages.told = Some((state, now));
        }
    }
}

#[cfg(test)]
#[path = "page_tests.rs"]
mod tests;
