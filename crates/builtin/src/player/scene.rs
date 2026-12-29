// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What a widget remembers to get smoothly from one picture to the next. Everything is worked
//! out from the time, so nothing runs while nothing moves.

use std::time::{Duration, Instant};

use super::dj;
use super::pausing::Pausing;
use super::state::Player;
use super::tones::{Glide, Tones};

/// About what the daemon draws at most.
pub const FRAME: Duration = Duration::from_millis(33);
/// From one track to the next.
pub const ANIMATION: Duration = Duration::from_millis(450);
/// The volume stays for this long after the last turn.
pub const STAY: Duration = Duration::from_secs(3);
/// From the volume back to the track.
pub const FADE: Duration = Duration::from_millis(300);
/// Long enough to notice that nothing happens.
const SHORT: Duration = Duration::from_millis(1200);
const APPEAR: Duration = Duration::from_millis(130);
/// For so long the cover of the last track stands in for one that is still loading.
const PATIENCE: Duration = Duration::from_secs(3);

/// The old title is gone after this part of the animation, and then the new one comes.
pub const LEAVES: f32 = 0.35;

/// The place in the track, from 0 to 1.
pub fn progress(player: &Player, now: Instant) -> f32 {
    match player.track.length {
        ..=0 => 0.0,
        length => player.position(now) as f32 / length as f32,
    }
}

/// How much of a time is over, from 0 to 1.
fn part(since: Instant, whole: Duration, now: Instant) -> f32 {
    let passed = now.saturating_duration_since(since).as_secs_f32();
    (passed / whole.as_secs_f32()).min(1.0)
}

/// Starts fast and stops softly.
pub fn soft_end(part: f32) -> f32 {
    1.0 - (1.0 - part.clamp(0.0, 1.0)).powi(3)
}

/// Soft at both ends.
fn soft(part: f32) -> f32 {
    let part = part.clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}

pub fn between(from: f32, to: f32, part: f32) -> f32 {
    from + (to - from) * part
}

/// What a dial shows in place of the track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Volume,
    /// The place in the track where it goes.
    Place,
    /// One cannot move in this track.
    Stuck,
}

impl Shown {
    fn stay(self) -> Duration {
        match self {
            Self::Stuck => SHORT,
            _ => STAY,
        }
    }
}

struct Turn {
    what: Shown,
    /// How much of it was visible at the last turn.
    from: f32,
    at: Instant,
}

/// What is known about the cover of a track.
#[derive(Clone, Copy, Debug)]
pub enum Art<'a> {
    Ready(&'a str),
    Missing,
    Waiting,
}

/// How the next track comes.
pub struct Change {
    pub animate: bool,
    pub scroll: bool,
    /// From the left, because one went back to it.
    pub back: bool,
    /// The cover of the DJ moves.
    pub drift: bool,
    /// Play and pause are to be seen.
    pub pauses: bool,
}

/// Paths. None is the placeholder.
#[derive(Default)]
pub struct Cover {
    pub now: Option<String>,
    before: Option<(Option<String>, Instant)>,
}

/// The track that leaves.
pub struct Before {
    since: Instant,
    pub title: String,
    pub artist: String,
    /// How long its title had been there, None if it stood still.
    pub moved: Option<Duration>,
    /// The bar runs from here to the new position.
    pub progress: f32,
    pub back: bool,
}

struct Song {
    id: String,
    title: String,
    artist: String,
    since: Instant,
}

#[derive(Default)]
pub struct Scene {
    song: Option<Song>,
    before: Option<Before>,
    pub cover: Cover,
    turn: Option<Turn>,
    scroll: bool,
    waits: bool,
    /// The place in the track, from 0 to 1.
    progress: f32,
    /// The cover of the DJ moves while the player plays, see `dj`.
    drifts: bool,
    pub pausing: Pausing,
    /// For the bars of a visualizer, see `tones`.
    pub tones: Glide,
}

impl Scene {
    /// After `update`, with the colors of the cover that it was given. Those of the last track stay
    /// as long as its cover does.
    pub fn tint(&mut self, tones: Option<Tones>, now: Instant) {
        if !self.waits {
            self.tones.update(tones, now);
        }
    }

    /// Which picture of the moving cover is due. None when the cover of the DJ stands still.
    pub fn moment(&self, now: Instant) -> Option<u32> {
        self.drifts.then(|| dj::moment(self.pausing.passed(now)))
    }

    pub fn drifts(&self) -> bool {
        self.drifts && self.pausing.plays()
    }

    pub fn turn(&mut self, what: Shown, now: Instant) {
        let from = self.shown(now).1;
        self.turn = Some(Turn {
            what,
            from,
            at: now,
        });
    }

    /// What a dial shows, and how much of it is to be seen instead of the track, from 0 to 1.
    pub fn shown(&self, now: Instant) -> (Shown, f32) {
        let Some(turn) = &self.turn else {
            return (Shown::Volume, 0.0);
        };
        let end = turn.at + turn.what.stay();
        let seen = if now < end {
            between(turn.from, 1.0, soft_end(part(turn.at, APPEAR, now)))
        } else {
            1.0 - soft(part(end, FADE, now))
        };
        (turn.what, seen)
    }

    /// Takes over what the player says.
    pub fn update(&mut self, player: &Player, art: Art, how: &Change, now: Instant) {
        if self
            .turn
            .as_ref()
            .is_some_and(|turn| now >= turn.at + turn.what.stay() + FADE)
        {
            self.turn = None;
        }
        self.scroll = how.scroll;
        self.drifts = how.drift;
        self.pausing.update(player, how.pauses, now);
        let track = &player.track;
        let is_new = match &self.song {
            Some(song) => song.id != track.id || song.title != track.title,
            None => true,
        };
        if is_new {
            let old = self.song.take();
            // While somebody skips quickly, the first track goes on leaving, and the last one
            // comes instead of those between.
            let busy = self.change(now).is_some_and(|part| part < LEAVES);
            if !how.animate {
                self.before = None;
            } else if let Some(old) = old.filter(|_| !busy) {
                let moves = how.scroll && player.plays();
                self.before = Some(Before {
                    since: now,
                    title: old.title,
                    artist: old.artist,
                    moved: moves.then(|| now.saturating_duration_since(old.since)),
                    progress: self.progress,
                    back: how.back,
                });
            }
            self.song = Some(Song {
                id: track.id.clone(),
                title: track.title.clone(),
                artist: track.artist.clone(),
                since: now,
            });
        } else if let Some(song) = &mut self.song {
            song.artist.clone_from(&track.artist);
        }
        if self.change(now).is_none() {
            self.before = None;
        }
        self.progress = progress(player, now);

        let is_first = is_new && self.before.is_none() && self.cover.now.is_none();
        let since = self.song.as_ref().map_or(now, |song| song.since);
        self.waits = matches!(art, Art::Waiting) && !is_first && now < since + PATIENCE;
        let cover = match art {
            _ if self.waits => return self.settle(now),
            Art::Ready(cover) => Some(cover),
            Art::Missing | Art::Waiting => None,
        };
        if cover != self.cover.now.as_deref() {
            let old = std::mem::replace(&mut self.cover.now, cover.map(Into::into));
            let busy = self.cover.before.as_ref();
            let busy = busy.is_some_and(|(_, since)| part(*since, ANIMATION, now) < 0.5);
            if !how.animate || is_first {
                self.cover.before = None;
            } else if !busy {
                self.cover.before = Some((old, now));
            }
        }
        self.settle(now);
    }

    /// Forgets the old cover when it is gone.
    fn settle(&mut self, now: Instant) {
        if self.old_cover(now).is_none() {
            self.cover.before = None;
        }
    }

    /// The track that leaves, and how far the change is, from 0 to 1.
    pub fn leaving(&self, now: Instant) -> Option<(&Before, f32)> {
        Some((self.before.as_ref()?, self.change(now)?))
    }

    fn change(&self, now: Instant) -> Option<f32> {
        let since = self.before.as_ref()?.since;
        Some(part(since, ANIMATION, now)).filter(|part| *part < 1.0)
    }

    /// The cover under the new one, and how much of the new one is there.
    pub fn old_cover(&self, now: Instant) -> Option<(Option<&str>, f32)> {
        let (old, since) = self.cover.before.as_ref()?;
        let part = part(*since, ANIMATION, now);
        (part < 1.0).then(|| (old.as_deref(), soft(part)))
    }

    /// How long the title has been there. None if titles stand still.
    pub fn title_since(&self) -> Option<Instant> {
        self.song
            .as_ref()
            .map(|song| song.since)
            .filter(|_| self.scroll)
    }

    /// When to stop waiting for the cover.
    pub fn waits(&self, now: Instant) -> Option<Instant> {
        let until = self.song.as_ref()?.since + PATIENCE;
        (self.waits && now < until).then_some(until)
    }

    /// When the next picture is due, as far as this is about the volume, the
    /// change, a pause and covers.
    pub fn next(&self, now: Instant) -> Option<Duration> {
        if self.change(now).is_some() || self.old_cover(now).is_some() {
            return Some(FRAME);
        }
        let pausing = self.pausing.next(now);
        let turning = self.turning(now);
        pausing.into_iter().chain(turning).min()
    }

    fn turning(&self, now: Instant) -> Option<Duration> {
        let turn = self.turn.as_ref()?;
        let end = turn.at + turn.what.stay();
        match self.shown(now).1 {
            _ if now >= end + FADE => None,
            seen if seen > 0.999 && now < end => Some(end - now + FRAME),
            _ => Some(FRAME),
        }
    }
}
