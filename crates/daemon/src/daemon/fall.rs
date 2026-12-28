// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Snow and rain over the whole deck: the weather that the Weather plugin tells about, or snow by
//! the settings.
//!
//! It is the least important thing on a deck. It has fewer pictures than everything else, waits
//! for the deck when that has something to do, and sends the keys in small groups, so that the
//! picture of a pressed key never waits for all of them.

use usrdeck_core::closed::{Front, Place};
use usrdeck_core::sky::{Amount, Half, Kind, SnowWhen, Weather, Winter};
use usrdeck_render::fall::{Fall, Mark};

use super::standby::has_pictures;
use super::*;

/// The most pictures of a key in a second, on a deck with one group of keys and on a larger one.
/// Each one is encoded and sent, see `examples/fall.rs` of usrdeck-render for what that costs.
const PICTURES: [u8; 2] = [8, 6];
/// The most keys that are sent in one go. The strip counts as one.
const GROUP: usize = 12;
/// How long it takes to come and to go.
const FADE: Duration = Duration::from_millis(1200);
/// For somebody who tries it out.
const TRIAL: Duration = Duration::from_secs(8);
/// Until it looks again whether the deck has everything.
const WAIT: Duration = Duration::from_millis(20);
/// How often it looks whether the weather is too old or the winter over.
const LOOK: Duration = Duration::from_secs(60);

type What = (Kind, Amount);

/// The same for all decks.
#[derive(Default)]
pub(super) struct Sky {
    /// The plugin that said the rest.
    from: Option<String>,
    half: Option<Half>,
    weather: Option<Weather>,
    /// What falls now.
    wanted: Option<What>,
    /// None: at once.
    looked: Option<Instant>,
    /// What the plugins know, see `ToProvider::Awake`.
    is_awake: bool,
}

/// What falls over one deck.
pub(super) struct Falling {
    what: What,
    fall: Fall,
    /// Where the parts are on the deck.
    places: Vec<(Part, Place)>,
    starts: Instant,
    leaves: Option<Instant>,
    trial_until: Option<Instant>,
    groups: Vec<Group>,
    /// The next one that moves.
    turn: usize,
    /// When the last one did.
    moved: Instant,
    next: Instant,
    /// The deck was still busy when the next one should have moved.
    is_late: bool,
}

/// What some of the parts show of it.
#[derive(Default)]
struct Group {
    marks: Vec<Mark>,
    level: f32,
}

impl Falling {
    fn new(what: What, deck: &DeckInfo, now: Instant) -> Self {
        let front = Front::new(deck);
        let strip = front.strip.map(|place| (Part::Strip, place));
        let with_picture = usize::from(deck.columns) * usize::from(deck.rows);
        let keys = (0..).map(Part::Key).zip(front.keys.iter().copied());
        let places: Vec<_> = strip.into_iter().chain(keys.take(with_picture)).collect();
        let groups = places.len().div_ceil(GROUP).max(1);
        Self {
            what,
            fall: Fall::new(what.0, what.1, &front),
            places,
            starts: now,
            leaves: None,
            trial_until: None,
            groups: std::iter::repeat_with(Group::default)
                .take(groups)
                .collect(),
            turn: 0,
            moved: now,
            next: now,
            is_late: false,
        }
    }

    fn is_trial(&self, now: Instant) -> bool {
        self.trial_until.is_some_and(|until| now < until)
    }

    fn is_over(&self, now: Instant) -> bool {
        self.leaves.is_some_and(|leaves| now >= leaves + FADE)
    }

    fn level(&self, now: Instant) -> f32 {
        let part = |since| {
            let passed = now.saturating_duration_since(since).as_secs_f32();
            (passed / FADE.as_secs_f32()).min(1.)
        };
        part(self.starts) * (1. - self.leaves.map_or(0., part))
    }

    /// The parts that show something of it.
    fn covered(&self, group: usize) -> impl Iterator<Item = Part> {
        let count = self.groups.len();
        let shown = self.groups.get(group).filter(|group| group.level > 0.);
        let places = self.places.iter().skip(group).step_by(count);
        let is_covered = move |place: &Place| {
            shown.is_some_and(|group| group.marks.iter().any(|mark| mark.is_over(*place)))
        };
        places
            .filter(move |(_, place)| is_covered(place))
            .map(|(part, _)| *part)
    }

    /// Moves the next group, and says what has to be put together again.
    fn step(&mut self, now: Instant, rate: u8) -> Vec<Part> {
        let turn = self.turn;
        let most = PICTURES[usize::from(self.groups.len() > 1)];
        let frame = Duration::from_secs(1) / u32::from(rate.clamp(1, most));
        let mut parts: Vec<Part> = self.covered(turn).collect();
        let time = now.saturating_duration_since(self.starts).as_secs_f64();
        self.groups[turn] = Group {
            marks: self.fall.marks(time),
            level: self.level(now),
        };
        parts.extend(self.covered(turn));
        let count = self.groups.len();
        self.turn = (turn + 1) % count;
        self.moved = now;
        self.next = now + frame / count as u32;
        self.is_late = false;
        parts
    }

    /// The deck still has something to do. When it is done, it gets as much time without snow as
    /// it has needed.
    fn wait(&mut self, is_busy: bool, now: Instant) -> bool {
        if is_busy {
            self.is_late = true;
            self.next = now + WAIT;
        } else if self.is_late {
            self.is_late = false;
            self.next = now + now.saturating_duration_since(self.moved);
        } else {
            return false;
        }
        true
    }
}

impl Daemon {
    pub(super) fn sky_from(
        &mut self,
        provider: &str,
        half: Option<Half>,
        weather: Option<Weather>,
    ) {
        self.sky.from = Some(provider.into());
        (self.sky.half, self.sky.weather) = (half, weather);
        self.sky.looked = None;
    }

    /// It does not run any more, so nobody says when the rain ends.
    pub(super) fn forget_sky(&mut self, provider: &str) {
        if self.sky.from.as_deref() == Some(provider) {
            self.sky = Sky {
                is_awake: self.sky.is_awake,
                ..Sky::default()
            };
        }
    }

    pub(super) fn settings_of_sky_changed(&mut self) {
        self.sky.looked = None;
    }

    pub(super) fn due_for_sky(&self) -> Option<Instant> {
        let is_open = self.sky.weather.is_some() || self.settings.snow.when == SnowWhen::InWinter;
        let looked = self.sky.looked.unwrap_or_else(Instant::now);
        is_open.then_some(looked + LOOK)
    }

    pub(super) fn look_at_sky(&mut self, now: Instant) {
        self.tell_awake();
        let looked = self.sky.looked;
        if looked.is_none_or(|looked| now >= looked + LOOK) {
            self.sky.looked = Some(now);
            let clock = ZonedDateTime::now().with_time_zone(self.time.local.zone());
            self.sky.wanted = self.falls(&clock);
        }
    }

    pub(super) fn is_awake(&self) -> bool {
        self.sky.is_awake
    }

    /// Without a deck that somebody sees, no plugin has to get anything for it.
    fn tell_awake(&mut self) {
        let is_awake = self.is_a_deck_awake();
        if std::mem::replace(&mut self.sky.is_awake, is_awake) == is_awake {
            return;
        }
        for id in self.bundled() {
            self.send_as_is(&id, ToProvider::Awake { is_on: is_awake });
        }
    }

    pub(super) fn falls(&self, clock: &ZonedDateTime) -> Option<What> {
        let second = clock.timestamp().as_second();
        let weather = self.sky.weather.filter(|weather| second < weather.until);
        let snow = self.settings.snow;
        let by_season = || {
            snow.falls(&self.winter(clock))
                .then_some((Kind::Snow, snow.amount))
        };
        let real = weather.map(|weather| (weather.kind, weather.amount));
        real.or_else(by_season)
    }

    pub(super) fn winter(&self, clock: &ZonedDateTime) -> Winter {
        let zone = clock.time_zone().iana_name();
        let chosen = self.settings.snow.half;
        Winter::new(chosen, self.sky.half, zone, clock.month())
    }

    pub(super) fn winter_now(&mut self) -> Winter {
        let clock = ZonedDateTime::now().with_time_zone(self.time.local.zone());
        self.winter(&clock)
    }

    /// For somebody who tries it out, also on the deck of the editor.
    pub(super) fn show_fall(&mut self, kind: Kind) -> Result<(), String> {
        let what = (kind, self.settings.snow.amount);
        let now = Instant::now();
        let mut result = Err("no deck is connected");
        self.on_all(|daemon| {
            if daemon.desk.is_for_standby() || !(daemon.is_visible() || daemon.is_resting()) {
                return;
            }
            let one = match daemon.problem_with_fall() {
                Some(problem) => Err(problem),
                None => {
                    daemon.drop_fall();
                    let mut falling = Falling::new(what, &daemon.layout_deck(), now);
                    falling.trial_until = Some(now + TRIAL);
                    daemon.desk.fall = Some(falling);
                    Ok(())
                }
            };
            if result.is_err() {
                result = one;
            }
        });
        result.map_err(Into::into)
    }

    fn problem_with_fall(&self) -> Option<&'static str> {
        if !has_pictures(&self.layout_deck()) {
            return Some("the deck has no pictures");
        }
        if self.desk.preview.due().is_some() {
            return Some("something else is over the deck");
        }
        self.problem_with_signal()
    }

    pub(super) fn due_for_fall(&self) -> Option<Instant> {
        self.desk.fall.as_ref().map(|falling| falling.next)
    }

    pub(super) fn do_what_is_due_for_fall(&mut self, now: Instant) {
        if self.desk.is_for_standby() {
            return;
        }
        let is_free = self.problem_with_fall().is_none();
        let is_on_deck = self.desk.screen.is_some();
        let wanted = self.sky.wanted.filter(|_| is_free && is_on_deck);
        if let Some(falling) = &mut self.desk.fall {
            let stays = falling.is_trial(now) || wanted == Some(falling.what);
            if !stays && falling.leaves.is_none() {
                falling.leaves = Some(now);
            }
            if !is_free || falling.is_over(now) {
                self.drop_fall();
            }
        }
        if let (None, Some(what)) = (&self.desk.fall, wanted) {
            self.desk.fall = Some(Falling::new(what, &self.layout_deck(), now));
        }
        let rate = self.rate();
        let screen = self.desk.screen.as_ref();
        let is_busy = screen.is_some_and(|screen| screen.is_busy());
        let Some(falling) = &mut self.desk.fall else {
            return;
        };
        if now >= falling.next && !falling.wait(is_busy, now) {
            for part in falling.step(now, rate) {
                self.redraw(part);
            }
        }
    }

    fn covered_by_fall(&self) -> Vec<Part> {
        let falling = self.desk.fall.iter();
        let parts = falling.flat_map(|falling| {
            let groups = 0..falling.groups.len();
            groups.flat_map(|group| falling.covered(group))
        });
        parts.collect()
    }

    fn drop_fall(&mut self) {
        for part in self.covered_by_fall() {
            self.redraw(part);
        }
        self.desk.fall = None;
    }

    /// For what stays on the deck, where nothing falls any more.
    pub(super) fn pictures_without_fall(&self) -> HashMap<Part, Arc<RgbaImage>> {
        let deck = self.layout_deck();
        let mut pictures = self.desk.pictures.clone();
        for part in self.covered_by_fall() {
            let picture = match part {
                Part::Key(key) => self.key(key),
                Part::Strip => self.strip(&deck),
            };
            pictures.insert(part, Arc::new(picture));
        }
        pictures
    }

    pub(super) fn lay_fall_over(&self, part: Part, picture: &mut RgbaImage) {
        let Some(falling) = &self.desk.fall else {
            return;
        };
        let mut places = falling.places.iter().enumerate();
        let Some((ix, (_, place))) = places.find(|(_, (one, _))| *one == part) else {
            return;
        };
        let group = &falling.groups[ix % falling.groups.len()];
        if picture.dimensions() == (place.width, place.height) && group.level > 0. {
            falling
                .fall
                .lay_over(picture, *place, &group.marks, group.level);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn begin(columns: u8, rows: u8, now: Instant) -> Falling {
        let deck = DeckInfo {
            columns,
            rows,
            ..Simulated::info()
        };
        Falling::new((Kind::Snow, Amount::Much), &deck, now)
    }

    #[test]
    fn large_decks_get_their_keys_in_groups() {
        let start = Instant::now();
        let ms = Duration::from_millis;
        let mut small = begin(4, 2, start);
        assert_eq!(small.groups.len(), 1);
        small.step(start, 30);
        assert_eq!(small.next, start + ms(125));

        let mut large = begin(8, 4, start);
        assert_eq!(large.groups.len(), 3);
        let later = start + FADE;
        let mut parts = HashSet::new();
        for turn in 0..3 {
            let now = later + ms(60 * turn);
            let own: HashSet<Part> = large.step(now, 30).into_iter().collect();
            assert!(own.len() <= GROUP && large.next < now + ms(60));
            parts.extend(own);
        }
        assert!(parts.len() > GROUP);
        // A busy computer.
        large.step(later, 2);
        assert_eq!(large.next, later + ms(500) / 3);
    }

    #[test]
    fn a_slow_deck_is_free_for_at_least_half_of_the_time() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut falling = begin(4, 2, start);
        falling.step(start, 30);
        assert!(!falling.wait(false, at(125)));
        // The pictures from the start need 300 ms.
        assert!(falling.wait(true, at(125)));
        assert_eq!(falling.next, at(145));
        assert!(falling.wait(true, at(280)));
        assert!(falling.wait(false, at(300)));
        assert_eq!(falling.next, at(600));
        assert!(!falling.wait(false, at(600)));
    }
}
