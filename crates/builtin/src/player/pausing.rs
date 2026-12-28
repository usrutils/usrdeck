// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What is to be seen when a player pauses or goes on, whoever did that: a sign over the cover,
//! and what moves runs down softly. It follows what the player reports, never the press.

use std::time::{Duration, Instant};

use usrdeck_core::draw::{Area, Shape};

use super::scene::{FRAME, between, soft_end};
use super::state::Player;
use crate::pen::{Pen, TEXT, area, faded};

/// Some players pause for a moment between two songs or while they seek.
pub const SETTLE: Duration = Duration::from_millis(250);
/// The answer to a press on the deck needs no such wait if it comes within this time.
const ANSWER: Duration = Duration::from_secs(1);
/// A pause this close to another song belongs to the change.
const NEAR: Duration = Duration::from_millis(500);
/// Until everything stands still, or moves as fast as always.
pub const SOFT: Duration = Duration::from_millis(600);

const COMES: Duration = Duration::from_millis(130);
const STAYS: Duration = Duration::from_millis(520);
/// All of it, with the time in which the sign goes.
pub const SIGN: Duration = Duration::from_millis(850);

/// A time that can run slower. Everything that moves with the music follows it.
#[derive(Default)]
struct Flow {
    passed: Duration,
    /// Speeds from 0 to 1. It goes from one to the other in the time `over`.
    from: f32,
    to: f32,
    since: Option<Instant>,
    over: Duration,
}

impl Flow {
    fn part(&self, now: Instant) -> f32 {
        let gone = self
            .since
            .map_or(Duration::MAX, |since| now.saturating_duration_since(since));
        if gone >= self.over {
            return 1.0;
        }
        gone.as_secs_f32() / self.over.as_secs_f32()
    }

    fn speed(&self, now: Instant) -> f32 {
        between(self.from, self.to, self.part(now))
    }

    fn passed(&self, now: Instant) -> Duration {
        let Some(since) = self.since else {
            return self.passed;
        };
        let part = self.part(now);
        let change = self.over.mul_f32(part);
        // The average speed until now.
        let on_the_way = change.mul_f32((self.from + between(self.from, self.to, part)) / 2.0);
        let rest = now.saturating_duration_since(since).saturating_sub(change);
        let after = if self.to > 0.0 { rest } else { Duration::ZERO };
        self.passed + on_the_way + after
    }

    fn go(&mut self, to: f32, over: Duration, now: Instant) {
        *self = Self {
            passed: self.passed(now),
            from: self.speed(now),
            to,
            since: Some(now),
            over,
        };
    }
}

struct Sign {
    plays: bool,
    at: Instant,
    /// How much of the sign before was still there.
    from: f32,
}

#[derive(Default)]
pub struct Pausing {
    /// None until the first news, which are nothing to announce.
    player: Option<String>,
    /// The id and the title.
    track: (String, String),
    changed: Option<Instant>,
    plays: bool,
    /// The player says something else since then.
    differs: Option<Instant>,
    asked: Option<Instant>,
    sign: Option<Sign>,
    flow: Flow,
}

impl Pausing {
    /// Somebody pressed play or pause on the deck.
    pub fn ask(&mut self, now: Instant) {
        self.asked = Some(now);
    }

    pub fn update(&mut self, player: &Player, is_on: bool, now: Instant) {
        if self.sign.is_some() && self.sign(now).is_none() {
            self.sign = None;
        }
        let track = &player.track;
        if self.player.as_ref() != Some(&player.name) {
            *self = Self {
                player: Some(player.name.clone()),
                track: (track.id.clone(), track.title.clone()),
                plays: player.plays(),
                ..Self::default()
            };
            self.flow.go(speed(self.plays), Duration::ZERO, now);
            return;
        }
        if self.track.0 != track.id || self.track.1 != track.title {
            self.track = (track.id.clone(), track.title.clone());
            self.changed = Some(now);
            self.sign = None;
        }
        if !is_on {
            self.sign = None;
        }
        if player.plays() == self.plays {
            self.differs = None;
            return;
        }
        let since = *self.differs.get_or_insert(now);
        let is_answer = self.asked.is_some_and(|asked| now < asked + ANSWER);
        if is_on && !is_answer && now < since + SETTLE {
            return;
        }
        let is_new_song = self.changed.is_some_and(|changed| now < changed + NEAR);
        let from = self.sign(now).map_or(0.0, |(_, seen, _)| seen);
        self.plays = player.plays();
        self.differs = None;
        self.asked = None;
        let is_seen = is_on && (is_answer || !is_new_song);
        self.sign = is_seen.then_some(Sign {
            plays: self.plays,
            at: now,
            from,
        });
        let over = if is_on { SOFT } else { Duration::ZERO };
        self.flow.go(speed(self.plays), over, now);
    }

    /// What is shown. It may be a moment behind the player.
    pub fn plays(&self) -> bool {
        self.plays
    }

    /// From 0 for a pause to 1.
    pub fn speed(&self, now: Instant) -> f32 {
        self.flow.speed(now)
    }

    /// The time in which it played.
    pub fn passed(&self, now: Instant) -> Duration {
        self.flow.passed(now)
    }

    /// Whether it says "play", how much of it is there and how large it is.
    fn sign(&self, now: Instant) -> Option<(bool, f32, f32)> {
        let sign = self.sign.as_ref()?;
        let gone = now.saturating_duration_since(sign.at);
        if gone >= SIGN {
            return None;
        }
        let comes = soft_end(gone.as_secs_f32() / COMES.as_secs_f32());
        let goes = leaves(gone);
        let size = between(0.7, 1.0, comes) + 0.15 * goes;
        Some((
            sign.plays,
            between(sign.from, 1.0, comes) * (1.0 - goes),
            size,
        ))
    }

    /// The icon that stands where the sign comes: whether it is the one for a player that plays,
    /// and how much of it is there. The old one goes, and the new one comes when the sign goes.
    pub fn beside(&self, now: Instant) -> (bool, f32) {
        let Some(sign) = self.sign.as_ref().filter(|_| self.sign(now).is_some()) else {
            return (self.plays, 1.0);
        };
        let gone = now.saturating_duration_since(sign.at);
        if gone < COMES {
            let comes = soft_end(gone.as_secs_f32() / COMES.as_secs_f32());
            return (!sign.plays, 1.0 - between(sign.from, 1.0, comes));
        }
        (sign.plays, leaves(gone))
    }

    /// The pause sign that stays on a cover while the player pauses.
    pub fn resting(&self, now: Instant) -> f32 {
        match self.beside(now) {
            (true, _) => 0.0,
            (false, seen) => seen,
        }
    }

    pub fn next(&self, now: Instant) -> Option<Duration> {
        if self.sign(now).is_some() || self.flow.part(now) < 1.0 {
            return Some(FRAME);
        }
        self.differs
            .map(|since| (since + SETTLE).saturating_duration_since(now))
    }

    /// Over the cover at `place`.
    pub fn draw(&self, pen: &mut Pen, place: Area, now: Instant) {
        let Some((plays, seen, size)) = self.sign(now) else {
            return;
        };
        let middle = |side: f32| {
            let side = side * size * place.width.min(place.height);
            let x = place.x + (place.width - side) / 2.0;
            area(x, place.y + (place.height - side) / 2.0, side, side)
        };
        let mut only = Pen::new(pen.width as u32, pen.height as u32);
        let disc = middle(0.64);
        only.fill(disc, &faded("#000000", 0.62 * seen), disc.width / 2.0);
        let icon = if plays { "play" } else { "pause" };
        only.icon(middle(0.36), icon, &faded(TEXT, seen));
        // In a group, so that an icon of the user does not take its place.
        pen.drawing.shapes.push(Shape::Group {
            area: area(0.0, 0.0, pen.width, pen.height),
            shapes: only.finish().shapes,
            stretch: 1.0,
            middle: 0.0,
        });
    }
}

/// How far the sign is gone, from 0 to 1.
fn leaves(gone: Duration) -> f32 {
    gone.saturating_sub(STAYS).as_secs_f32() / (SIGN - STAYS).as_secs_f32()
}

fn speed(plays: bool) -> f32 {
    if plays { 1.0 } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::bus::{Change, News, Track};
    use crate::player::state::{Players, Status};

    struct Stage {
        players: Players,
        pausing: Pausing,
        start: Instant,
    }

    impl Stage {
        fn new() -> Self {
            let mut stage = Self {
                players: Players::default(),
                pausing: Pausing::default(),
                start: Instant::now(),
            };
            stage.hear(0, Some(Status::Plays), Some("one"));
            stage
        }

        fn hear(&mut self, at: u64, status: Option<Status>, title: Option<&str>) {
            let track = title.map(|title| Track {
                id: format!("/{title}"),
                title: title.into(),
                ..Track::default()
            });
            let change = Change {
                status,
                track,
                ..Change::default()
            };
            let now = self.start + Duration::from_millis(at);
            self.players
                .hear(News::Changed("spotify".into(), change), now);
            self.sign(at);
        }

        /// What the sign says at this time.
        fn sign(&mut self, at: u64) -> Option<bool> {
            let now = self.start + Duration::from_millis(at);
            let player = self.players.find("spotify").unwrap();
            self.pausing.update(player, true, now);
            self.pausing.sign(now).map(|(plays, ..)| plays)
        }

        fn next(&self, at: u64) -> Option<Duration> {
            self.pausing.next(self.start + Duration::from_millis(at))
        }
    }

    const PAUSED: Option<Status> = Some(Status::Paused);
    const PLAYS: Option<Status> = Some(Status::Plays);

    #[test]
    fn one_sign_for_each_change() {
        let mut stage = Stage::new();
        assert_eq!((stage.sign(0), stage.next(0)), (None, None));
        stage.hear(5000, PAUSED, None);
        assert_eq!(stage.sign(5100), None);
        assert_eq!(stage.next(5100), Some(Duration::from_millis(150)));
        assert_eq!(stage.sign(5250), Some(false));
        let beside = |at| {
            stage
                .pausing
                .beside(stage.start + Duration::from_millis(at))
        };
        assert_eq!(beside(5250), (true, 1.0), "the old icon goes first");
        assert_eq!(beside(5500), (false, 0.0));
        assert!(beside(6050).1 > 0.5);
        assert_eq!(stage.next(5300), Some(FRAME));
        assert_eq!((stage.sign(6100), stage.next(6100)), (None, None));
        // The same once more is no news.
        stage.hear(7000, PAUSED, None);
        assert_eq!((stage.sign(7300), stage.next(7300)), (None, None));
        stage.hear(8000, PLAYS, None);
        assert_eq!(stage.sign(8260), Some(true));
        assert_eq!((stage.sign(9200), stage.next(9200)), (None, None));
    }

    #[test]
    fn an_answer_to_the_deck_comes_at_once() {
        let mut stage = Stage::new();
        stage.pausing.ask(stage.start + Duration::from_secs(5));
        assert_eq!(stage.sign(5010), None, "nothing before the player says so");
        stage.hear(5030, PAUSED, None);
        assert_eq!(stage.sign(5030), Some(false));
        // The press counts once.
        stage.hear(5500, PLAYS, None);
        assert_eq!(stage.sign(5510), Some(false));
        assert_eq!(stage.sign(5750), Some(true));
    }

    #[test]
    fn songs_and_short_gaps_are_no_pause() {
        let mut stage = Stage::new();
        stage.hear(5000, PAUSED, None);
        stage.hear(5200, PLAYS, None);
        assert_eq!((stage.sign(5600), stage.next(5600)), (None, None));
        // Paused, and then the next song is chosen, which plays.
        stage.hear(6000, PAUSED, None);
        assert_eq!(stage.sign(6300), Some(false));
        stage.hear(9000, None, Some("two"));
        stage.hear(9050, PLAYS, None);
        assert_eq!(stage.sign(9310), None);
        assert!(stage.pausing.plays());
        // The end of the list.
        stage.hear(12_000, Some(Status::Stopped), Some(""));
        assert_eq!(stage.sign(12_300), None);
    }

    #[test]
    fn quick_changes_do_not_pile_up() {
        let mut stage = Stage::new();
        for count in 0..10 {
            let status = if count % 2 == 0 { PAUSED } else { PLAYS };
            stage.hear(5000 + count * 100, status, None);
        }
        assert_eq!(stage.sign(6500), None);
        assert_eq!(stage.next(6500), None);
    }

    #[test]
    fn it_runs_down_and_starts_softly() {
        let start = Instant::now();
        let at = |millis| start + Duration::from_millis(millis);
        let mut flow = Flow::default();
        flow.go(1.0, Duration::ZERO, start);
        assert_eq!(
            (flow.speed(start), flow.passed(at(1000))),
            (1.0, at(1000) - start)
        );
        flow.go(0.0, SOFT, at(1000));
        assert!((flow.speed(at(1300)) - 0.5).abs() < 0.01);
        let end = flow.passed(at(1600)).as_millis();
        assert!((1299..=1301).contains(&end), "{end}");
        assert_eq!(flow.passed(at(9000)).as_millis(), end);
        flow.go(1.0, SOFT, at(9000));
        let more = flow.passed(at(10_000)).as_millis() - end;
        assert!((699..=701).contains(&more), "{more}");
    }
}
