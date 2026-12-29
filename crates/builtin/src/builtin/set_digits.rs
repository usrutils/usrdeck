// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Sets each digit of a time with the keys above the touch strip: four columns, up in one row
//! and down in the next. The digits stand below their columns, and are minutes and seconds, hours
//! and minutes, or a time of the day.

use std::time::Duration;

use usrdeck_core::draw::Area;
use usrdeck_core::provider::PanelKey;

use super::set_time::{MOST, Outcome};
use super::switcher::{Mode, SLIDE, Slide, Switcher, direction};
use super::until::Today;
use crate::pen::{ACCENT, DIGIT, FAINT, MUTED, Pen, RAISED, TEXT, TRACK, area, size};
use crate::slider::{ON_COLOR, button, cancel_button};

const HOUR: u64 = 3600;
const DAY: u64 = 1440;
/// Until a held key repeats.
const HOLD: Duration = Duration::from_millis(500);

/// The keys and dials of a deck.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Grid {
    pub columns: u32,
    pub rows: u32,
    pub dials: u32,
    /// Of a key, in pixels.
    pub side: u32,
}

impl Grid {
    pub fn fits(self) -> bool {
        self.columns >= 4 && self.rows >= 2
    }

    /// The four in the middle, in the two rows next to the strip.
    fn key(self, digit: usize, up: bool) -> u8 {
        let row = self.rows - if up { 2 } else { 1 };
        (row * self.columns + (self.columns - 4) / 2 + digit as u32) as u8
    }

    fn digit(self, key: u8) -> Option<(usize, bool)> {
        let mut all = (0..4).flat_map(|digit| [(digit, true), (digit, false)]);
        all.find(|(digit, up)| self.key(*digit, *up) == key)
    }

    /// The middle of the column on a strip.
    fn middle(self, digit: usize, width: f32) -> f32 {
        let column = (self.columns - 4) / 2 + digit as u32;
        (column as f32 + 0.5) * width / self.columns as f32
    }

    /// The four dials in the middle, from left to right.
    fn digit_of_dial(self, dial: u8) -> Option<usize> {
        let first = self.dials.saturating_sub(4) / 2;
        let digit = u32::from(dial).checked_sub(first)?;
        (digit < 4).then_some(digit as usize)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Held {
    key: u8,
    since: Duration,
    next: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Digits {
    /// All of it, also what the four digits do not show.
    seconds: u64,
    /// The minute of the day for `Mode::Until`. Both are kept while the other one is there.
    clock: u32,
    pub mode: Mode,
    /// 1 to 12 with AM and PM.
    twelve: bool,
    held: Option<Held>,
    slide: Option<Slide>,
}

/// What there is to touch.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Cancel,
    Done,
    /// AM or PM.
    Half,
    Word,
}

struct Plan {
    cancel: Area,
    done: Area,
    colon: Area,
    /// The word and its dots.
    word: Area,
    is_inside: bool,
    letters: f32,
}

fn plan(width: f32, height: f32, grid: Grid) -> Plan {
    let middle = |digit| grid.middle(digit, width);
    let step = middle(1) - middle(0);
    let letters = f32::min(66.0, step * 0.5 / DIGIT);
    let end = middle(3) + letters * DIGIT / 2.0 + 12.0;
    let done = (width - 10.0 - end).clamp(48.0, 118.0);
    let done = area(width - 10.0 - done, 14.0, done, height - 28.0);
    let between = step - letters * DIGIT - 12.0;
    let is_inside = between >= 120.0;
    let center = (middle(1) + middle(2)) / 2.0;
    let (colon, word) = if is_inside {
        (
            area(center - 20.0, 0.0, 40.0, 40.0),
            area(center - between / 2.0, 41.0, between, height - 47.0),
        )
    } else {
        // Many columns are close to each other, but then there is room after the last digit.
        let from = end + 16.0;
        (
            area(center - 20.0, 0.0, 40.0, height - 12.0),
            area(from, 16.0, done.x - 16.0 - from, height - 32.0),
        )
    };
    Plan {
        cancel: area(8.0, (height - 44.0) / 2.0, 44.0, 44.0),
        done,
        colon,
        word,
        is_inside,
        letters,
    }
}

impl Digits {
    pub fn new(seconds: u64, clock: u32, mode: Mode, twelve: bool) -> Self {
        let mut new = Self {
            seconds: seconds.min(MOST),
            clock,
            mode,
            twelve,
            held: None,
            slide: None,
        };
        if !new.can_be(mode) {
            new.mode = Mode::Hours;
        }
        new
    }

    /// How many steps one step of each digit is, and how many digits there are in its place.
    fn places(&self) -> [(u64, u64); 4] {
        match self.mode {
            Mode::Minutes => [(600, 6), (60, 10), (10, 6), (1, 10)],
            Mode::Hours => [(10 * HOUR, 3), (HOUR, 10), (600, 6), (60, 10)],
            Mode::Until => [(600, 3), (60, 10), (10, 6), (1, 10)],
        }
    }

    /// The hour of the day with AM and PM, from 1 to 12.
    fn hour(&self) -> u32 {
        (self.clock / 60 + 11) % 12 + 1
    }

    fn has_halves(&self) -> bool {
        self.mode == Mode::Until && self.twelve
    }

    fn digit(&self, digit: usize) -> u64 {
        let (step, count) = self.places()[digit];
        let value = match self.mode {
            Mode::Until if self.twelve && digit < 2 => u64::from(self.hour()) * 60,
            Mode::Until => u64::from(self.clock),
            _ => self.seconds,
        };
        value / step % count
    }

    /// After the last comes the first, and the other digits stay. What would be more than a day
    /// is left out.
    fn step(&mut self, digit: usize, up: bool) {
        if self.has_halves() && digit < 2 {
            self.step_hour(digit, up);
            return;
        }
        let is_clock = self.mode == Mode::Until;
        let (value, most) = match is_clock {
            true => (u64::from(self.clock), DAY - 1),
            false => (self.seconds, MOST),
        };
        let (step, count) = self.places()[digit];
        let old = value / step % count;
        let rest = value - old * step;
        let next = |number: u64| (old + if up { number } else { count - number }) % count;
        let mut all = (1..=count).map(|number| rest + next(number) * step);
        let value = all.find(|value| *value <= most).unwrap_or(value);
        if is_clock {
            self.clock = value as u32;
        } else {
            self.seconds = value;
        }
    }

    /// There is no 0 and no 13 with AM and PM. So the second digit goes from hour to hour, and to
    /// the other half of the day after 11 as clocks do. The first one takes the nearest hour.
    fn step_hour(&mut self, digit: usize, up: bool) {
        let day = DAY as u32;
        if digit == 1 {
            self.clock = (self.clock + if up { 60 } else { day - 60 }) % day;
            return;
        }
        let hour = self.hour();
        let hour = if hour >= 10 {
            (hour - 10).max(1)
        } else {
            (hour + 10).min(12)
        };
        let half = self.clock / (day / 2) * (day / 2);
        self.clock = half + hour % 12 * 60 + self.clock % 60;
    }

    /// Four digits cannot show an hour as minutes.
    fn can_be(&self, mode: Mode) -> bool {
        mode != Mode::Minutes || self.seconds < HOUR
    }

    fn switch(&mut self, forward: bool, now: Duration) {
        let from = self.mode;
        self.mode = from.next(forward);
        if !self.can_be(self.mode) {
            self.mode = self.mode.next(forward);
        }
        self.held = None;
        self.slide = Some(Slide {
            from: from as usize,
            forward,
            since: now,
        });
    }

    /// Zero is there on the way to another time, but nothing starts with it.
    pub fn done(&self) -> Outcome {
        match (self.mode, self.seconds) {
            (Mode::Until, _) => Outcome::Until(self.clock),
            (_, 0) => Outcome::Open,
            (_, seconds) => Outcome::Done(seconds),
        }
    }

    pub fn press(&mut self, grid: Grid, key: u8, now: Duration) {
        if let Some((digit, up)) = grid.digit(key) {
            self.step(digit, up);
            let (since, next) = (now, now + HOLD);
            self.held = Some(Held { key, since, next });
        }
    }

    pub fn release(&mut self, key: u8) {
        self.held = self.held.filter(|held| held.key != key);
    }

    /// When a held key counts again.
    pub fn next(&self) -> Option<Duration> {
        self.held.map(|held| held.next)
    }

    /// Slowly at first. A computer that was busy does not catch up. True when it did a step.
    pub fn repeat(&mut self, grid: Grid, now: Duration) -> bool {
        let Some(held) = self.held.as_mut().filter(|held| held.next <= now) else {
            return false;
        };
        let is_long = now.saturating_sub(held.since) >= Duration::from_millis(1700);
        held.next = now + Duration::from_millis(if is_long { 110 } else { 300 });
        let key = held.key;
        if let Some((digit, up)) = grid.digit(key) {
            self.step(digit, up);
        }
        true
    }

    /// Whether the word is on its way. It rests after the first picture at its place.
    pub fn slides(&mut self, now: Duration) -> bool {
        let slides = self.slide.is_some();
        self.slide = self.slide.filter(|slide| now < slide.since + SLIDE);
        slides
    }

    pub fn is_sliding(&self) -> bool {
        self.slide.is_some()
    }

    pub fn turn(&mut self, grid: Grid, dial: u8, steps: i32) {
        if let Some(digit) = grid.digit_of_dial(dial) {
            for _ in 0..steps.unsigned_abs().min(100) {
                self.step(digit, steps > 0);
            }
        }
    }

    /// Everything between the two buttons goes to the next word, so nobody has to aim.
    pub fn tap(&mut self, grid: Grid, size: (u32, u32), x: u32, now: Duration) -> Outcome {
        match self.part(grid, size, x) {
            Part::Cancel => return Outcome::Cancel,
            Part::Done => return self.done(),
            Part::Half => self.clock = (self.clock + DAY as u32 / 2) % DAY as u32,
            Part::Word => self.switch(true, now),
        }
        Outcome::Open
    }

    /// A button needs a tap, but a finger can move a little on it.
    pub fn swipe(
        &mut self,
        grid: Grid,
        size: (u32, u32),
        (from, to): (u32, u32),
        now: Duration,
    ) -> Outcome {
        let start = self.part(grid, size, from);
        let is_same = start == self.part(grid, size, to);
        match direction(from, to) {
            _ if matches!(start, Part::Cancel | Part::Done) => {
                if is_same {
                    return self.tap(grid, size, to, now);
                }
            }
            Some(forward) => self.switch(forward, now),
            None => return self.tap(grid, size, from, now),
        }
        Outcome::Open
    }

    fn part(&self, grid: Grid, (width, height): (u32, u32), x: u32) -> Part {
        let plan = plan(width as f32, height as f32, grid);
        let x = x as f32;
        let half = grid.middle(2, width as f32)..grid.middle(3, width as f32);
        if x < plan.cancel.x + plan.cancel.width + 6.0 {
            Part::Cancel
        } else if x >= plan.done.x - 4.0 {
            Part::Done
        } else if self.has_halves() && half.contains(&x) {
            Part::Half
        } else {
            Part::Word
        }
    }

    pub fn draw(&self, pen: &mut Pen, grid: Grid, today: &Today, now: Duration) {
        pen.drawing.has_look = true;
        let color = pen.dress.tone(ACCENT);
        let plan = plan(pen.width, pen.height, grid);
        cancel_button(pen, plan.cancel);
        for digit in 0..4 {
            let wide = plan.letters * DIGIT + 4.0;
            let middle = grid.middle(digit, pen.width);
            let place = area(middle - wide / 2.0, 0.0, wide, pen.height - 12.0);
            let text = self.digit(digit).to_string();
            pen.text(place, text, size(plan.letters).digits().center());
        }
        pen.text(plan.colon, ":", size(44.0).digits().center());
        let units = match self.mode {
            Mode::Minutes => ["min", "s"],
            Mode::Hours => ["h", "min"],
            Mode::Until => ["", ""],
        };
        for (number, unit) in units.into_iter().enumerate() {
            self.draw_unit(pen, grid, number * 2, unit);
        }
        if self.has_halves() {
            let half = if self.clock < DAY as u32 / 2 {
                "AM"
            } else {
                "PM"
            };
            let middle = (grid.middle(2, pen.width) + grid.middle(3, pen.width)) / 2.0;
            // High enough for a finger, which can also be next to it.
            let place = area(middle - 26.0, 22.0, 52.0, 44.0);
            pen.fill(place, TRACK, 8.0);
            pen.text(place, half, size(20.0).bold().center());
        }
        let (word, note) = match self.mode {
            Mode::Minutes => ("Minutes", String::new()),
            // They still count.
            Mode::Hours if !self.seconds.is_multiple_of(60) => {
                ("Hours", format!("+ {} s", self.seconds % 60))
            }
            Mode::Hours => ("Hours", String::new()),
            Mode::Until => {
                let (word, note) = today.words(self.clock);
                (
                    if plan.is_inside {
                        word.short()
                    } else {
                        word.full()
                    },
                    note,
                )
            }
        };
        let switcher = Switcher {
            word,
            note: &note,
            lit: self.mode as usize,
            dots: &Mode::ALL.map(|mode| self.can_be(mode)),
            slide: self.slide,
        };
        let letters = if plan.is_inside { 18.0 } else { 22.0 };
        switcher.draw(pen, plan.word, letters, now);
        let (ground, ink) = match self.done() {
            Outcome::Open => (RAISED, FAINT),
            _ => (color.as_str(), ON_COLOR),
        };
        button(pen, plan.done, "check", "Done", ground, ink);
    }

    /// Under a pair of digits.
    fn draw_unit(&self, pen: &mut Pen, grid: Grid, first: usize, unit: &str) {
        if unit.is_empty() {
            return;
        }
        let middle = (grid.middle(first, pen.width) + grid.middle(first + 1, pen.width)) / 2.0;
        let place = area(middle - 30.0, pen.height - 24.0, 60.0, 20.0);
        pen.text(place, unit, size(16.0).center().color(MUTED));
    }

    /// The arrows. All other keys are black.
    pub fn keys(grid: Grid) -> Vec<PanelKey> {
        let mut keys = Vec::new();
        for digit in 0..4 {
            for (up, name) in [(true, "caret-up"), (false, "caret-down")] {
                let mut pen = Pen::new(grid.side, grid.side);
                pen.drawing.has_look = true;
                let icon = pen.width * 0.6;
                let away = (pen.width - icon) / 2.0;
                pen.icon(area(away, away, icon, icon), name, TEXT);
                keys.push(PanelKey {
                    key: grid.key(digit, up),
                    drawing: pen.finish(),
                });
            }
        }
        keys
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pen::tests::{check, save};
    use jiff::tz::TimeZone;
    use std::time::SystemTime;

    const PLUS: Grid = Grid {
        columns: 4,
        rows: 2,
        dials: 4,
        side: 120,
    };
    const LARGE: Grid = Grid {
        columns: 9,
        rows: 4,
        dials: 6,
        side: 112,
    };

    const MS: Duration = Duration::from_millis(1);

    fn new(seconds: u64) -> Digits {
        let mode = if seconds < HOUR {
            Mode::Minutes
        } else {
            Mode::Hours
        };
        Digits::new(seconds, 960, mode, false)
    }

    fn clock(clock: u32, twelve: bool) -> Digits {
        Digits::new(300, clock, Mode::Until, twelve)
    }

    fn today(twelve: bool) -> Today {
        let wall = SystemTime::UNIX_EPOCH + Duration::from_secs(15 * HOUR + 33 * 60 + 46);
        Today::new(wall, TimeZone::UTC, twelve)
    }

    fn shown(digits: &Digits) -> String {
        (0..4)
            .map(|digit| digits.digit(digit).to_string())
            .collect()
    }

    fn stepped(seconds: u64, hours: bool, digit: usize, up: bool) -> String {
        let mut digits = new(seconds);
        digits.mode = if hours { Mode::Hours } else { Mode::Minutes };
        digits.step(digit, up);
        shown(&digits)
    }

    #[test]
    fn digits_turn_over_and_leave_the_others_alone() {
        assert_eq!(shown(&new(754)), "1234");
        assert_eq!(shown(&new(3 * HOUR + 1500)), "0325");
        assert_eq!(stepped(599, false, 1, true), "0059");
        assert_eq!(stepped(599, false, 3, true), "0950");
        assert_eq!(stepped(599, false, 2, true), "0909");
        assert_eq!(stepped(0, false, 0, false), "5000");
        assert_eq!(stepped(0, false, 3, false), "0009");
        assert_eq!(stepped(HOUR * 9, true, 1, true), "0000");
        assert_eq!(stepped(HOUR * 9, true, 2, false), "0950");
    }

    #[test]
    fn never_more_than_a_day() {
        assert_eq!(shown(&new(MOST)), "2400");
        assert_eq!(stepped(MOST, true, 3, true), "2400");
        assert_eq!(stepped(MOST, true, 1, true), "2000");
        assert_eq!(stepped(HOUR * 19, true, 0, true), "0900");
        assert_eq!(stepped(HOUR * 9, true, 0, false), "1900");
        // Every way of all digits, from many times.
        for start in (0..=MOST).step_by(977) {
            let old = new(start);
            for digit in 0..4 {
                for up in [true, false] {
                    let mut digits = old;
                    digits.step(digit, up);
                    assert!(digits.seconds <= MOST);
                    let mut others = (0..4).filter(|other| *other != digit);
                    assert!(others.all(|other| old.digit(other) == digits.digit(other)));
                }
            }
        }
    }

    #[test]
    fn a_view_loses_nothing() {
        let mut digits = new(754);
        for (mode, shows) in [
            (Mode::Hours, "0012"),
            (Mode::Until, "1600"),
            (Mode::Minutes, "1234"),
        ] {
            // Anywhere on the time.
            digits.tap(PLUS, (800, 100), 100 + 200 * mode as u32, MS);
            assert_eq!((digits.mode, shown(&digits).as_str()), (mode, shows));
            assert_eq!((digits.seconds, digits.clock), (754, 960));
        }
        // To the left is the next, to the right the one before.
        let mut swipe = |from, to| {
            let outcome = digits.swipe(PLUS, (800, 100), (from, to), MS);
            (outcome, digits.mode)
        };
        assert_eq!(swipe(500, 300), (Outcome::Open, Mode::Hours));
        assert_eq!(swipe(300, 500), (Outcome::Open, Mode::Minutes));
        assert_eq!(swipe(300, 780), (Outcome::Open, Mode::Until));
        assert_eq!(swipe(300, 310), (Outcome::Open, Mode::Minutes));
        assert_eq!(swipe(780, 300), (Outcome::Open, Mode::Minutes));
        assert_eq!(swipe(770, 790), (Outcome::Done(754), Mode::Minutes));
        assert_eq!(swipe(30, 20), (Outcome::Cancel, Mode::Minutes));
        // An hour has no place in minutes and seconds.
        let mut digits = new(HOUR + 754);
        assert_eq!(digits.done(), Outcome::Done(HOUR + 754));
        digits.switch(true, MS);
        assert_eq!(digits.done(), Outcome::Until(960));
        digits.switch(true, MS);
        assert_eq!((digits.mode, shown(&digits)), (Mode::Hours, "0112".into()));
        digits.switch(false, MS);
        assert_eq!(digits.mode, Mode::Until);
        assert_eq!(Digits::new(HOUR, 0, Mode::Minutes, false).mode, Mode::Hours);
    }

    #[test]
    fn a_time_of_the_day_turns_over_too() {
        let stepped = |from, twelve, digit, up| {
            let mut digits = clock(from, twelve);
            digits.step(digit, up);
            (shown(&digits), digits.clock >= 720)
        };
        assert_eq!(stepped(960, false, 0, true).0, "0600");
        assert_eq!(stepped(960, false, 0, false).0, "0600");
        assert_eq!(stepped(23 * 60 + 59, false, 1, true).0, "2059");
        assert_eq!(stepped(23 * 60 + 59, false, 3, true).0, "2350");
        assert_eq!(stepped(0, false, 2, false).0, "0050");
        // 4 PM, with the nearest hour for the first digit.
        assert_eq!(stepped(960, true, 1, true), ("0500".into(), true));
        assert_eq!(stepped(960, true, 0, true), ("1200".into(), true));
        assert_eq!(stepped(11 * 60, true, 0, true), ("0100".into(), false));
        assert_eq!(stepped(11 * 60, true, 1, true), ("1200".into(), true));
        assert_eq!(stepped(0, true, 1, false), ("1100".into(), true));
        assert_eq!(stepped(0, true, 2, true), ("1210".into(), false));
        // A tap on AM or PM is the other half of the day.
        let mut digits = clock(960, true);
        assert_eq!(digits.tap(PLUS, (800, 100), 600, MS), Outcome::Open);
        assert_eq!((digits.clock, digits.mode), (240, Mode::Until));
        for start in (0..DAY as u32).step_by(7) {
            for digit in 0..4 {
                for (twelve, up) in [(true, true), (true, false), (false, true), (false, false)] {
                    let mut digits = clock(start, twelve);
                    digits.step(digit, up);
                    assert!(digits.clock < DAY as u32);
                    let mut others = (0..4).filter(|other| *other != digit);
                    let is_same = |other| clock(start, twelve).digit(other) == digits.digit(other);
                    assert!(twelve && digit < 2 || others.all(is_same));
                }
            }
        }
    }

    #[test]
    fn zero_starts_nothing() {
        let mut digits = new(60);
        digits.turn(PLUS, 1, -1);
        assert_eq!(digits.tap(PLUS, (800, 100), 780, MS), Outcome::Open);
        digits.turn(PLUS, 2, 3);
        assert_eq!(digits.tap(PLUS, (800, 100), 780, MS), Outcome::Done(30));
        assert_eq!(digits.tap(PLUS, (800, 100), 20, MS), Outcome::Cancel);
    }

    #[test]
    fn keys_stand_above_their_digits() {
        assert_eq!((PLUS.key(0, true), PLUS.key(3, false)), (0, 7));
        // The four in the middle of nine, in the last two of four rows.
        assert_eq!((LARGE.key(0, true), LARGE.key(3, false)), (20, 32));
        assert_eq!(LARGE.digit(21), Some((1, true)));
        assert_eq!((LARGE.digit(0), LARGE.digit(19)), (None, None));
        assert_eq!(LARGE.digit_of_dial(1), Some(0));
        assert_eq!(LARGE.digit_of_dial(5), None);
        assert!(!Grid { rows: 1, ..PLUS }.fits());
        assert!(!Grid { columns: 3, ..PLUS }.fits());
    }

    #[test]
    fn a_held_key_repeats_and_gets_faster() {
        let ms = Duration::from_millis;
        let mut digits = new(1);
        digits.press(PLUS, 3, ms(0));
        assert_eq!(digits.seconds, 2);
        assert!(!digits.repeat(PLUS, ms(400)));
        assert_eq!((digits.seconds, digits.next()), (2, Some(ms(500))));
        assert!(digits.repeat(PLUS, ms(500)));
        assert_eq!((digits.seconds, digits.next()), (3, Some(ms(800))));
        digits.repeat(PLUS, ms(1800));
        assert_eq!((digits.seconds, digits.next()), (4, Some(ms(1910))));
        // Another key that goes up is not the held one.
        digits.release(2);
        assert!(digits.next().is_some());
        digits.release(3);
        assert_eq!(digits.next(), None);
    }

    #[test]
    fn it_fits_on_every_strip() {
        for (width, grid) in [(800, PLUS), (1200, LARGE)] {
            for (name, twelve, digits) in [
                ("minutes", false, new(754)),
                ("zero", false, new(0)),
                ("hours", false, Digits::new(754, 0, Mode::Hours, false)),
                ("day", false, new(MOST)),
                ("until", false, clock(960, false)),
                ("until-pm", true, clock(960, true)),
                ("tomorrow", true, clock(930, true)),
            ] {
                let mut moving = digits;
                moving.switch(true, MS);
                for (name, digits, after) in [(name, digits, 0), ("moving", moving, 40)] {
                    let mut pen = Pen::new(width, 100);
                    digits.draw(&mut pen, grid, &today(twelve), Duration::from_millis(after));
                    let drawing = pen.finish();
                    check(&drawing, width, 100);
                    save(&drawing, &format!("digits-{name}"), width, 100);
                }
                let plan = plan(width as f32, 100.0, grid);
                let half = plan.letters * DIGIT / 2.0;
                let of = |digit| grid.middle(digit, width as f32);
                assert!(of(0) - half > plan.cancel.x + plan.cancel.width);
                assert!(of(3) + half < plan.done.x);
                assert!(of(1) + half < plan.word.x);
                assert!(plan.word.x + plan.word.width < plan.done.x);
                assert!(plan.word.width >= 140.0);
            }
        }
        let keys = Digits::keys(PLUS);
        assert_eq!(keys.len(), 8);
        for PanelKey { key, drawing } in keys {
            check(&drawing, 120, 120);
            save(&drawing, &format!("digits-key-{key}"), 120, 120);
        }
    }
}
