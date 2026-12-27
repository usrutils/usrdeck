// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Sets each digit of a time with the keys above the touch strip: four columns, up in one row
//! and down in the next. The digits stand below their columns.

use std::time::Duration;

use usrdeck_core::draw::Area;
use usrdeck_core::provider::PanelKey;

use super::set_time::{MOST, Outcome};
use crate::pen::{ACCENT, DIGIT, FAINT, MUTED, Pen, RAISED, TEXT, area, measure, size};
use crate::slider::{ON_COLOR, button, cancel_button};

const HOUR: u64 = 3600;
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
    /// Hours and minutes instead of minutes and seconds.
    hours: bool,
    held: Option<Held>,
}

struct Plan {
    cancel: Area,
    done: Area,
    colon: Area,
    switch: Area,
    letters: f32,
}

fn plan(width: f32, height: f32, grid: Grid) -> Plan {
    let middle = |digit| grid.middle(digit, width);
    let step = middle(1) - middle(0);
    let letters = f32::min(66.0, step * 0.5 / DIGIT);
    let end = middle(3) + letters * DIGIT / 2.0 + 12.0;
    let done = (width - 10.0 - end).clamp(48.0, 118.0);
    let between = step - letters * DIGIT - 12.0;
    let is_inside = between >= 120.0;
    let center = (middle(1) + middle(2)) / 2.0;
    let (from, switch) = if is_inside {
        let switch = between.min(150.0);
        (center - switch / 2.0, switch)
    } else {
        // Many columns are close to each other, but then there is room after the last digit.
        (end + 28.0, 150.0)
    };
    Plan {
        cancel: area(8.0, (height - 44.0) / 2.0, 44.0, 44.0),
        done: area(width - 10.0 - done, 14.0, done, height - 28.0),
        colon: match is_inside {
            true => area(center - 20.0, 4.0, 40.0, 44.0),
            false => area(center - 20.0, 0.0, 40.0, height),
        },
        switch: area(
            from,
            match is_inside {
                true => height - 46.0,
                false => (height - 38.0) / 2.0,
            },
            switch,
            38.0,
        ),
        letters,
    }
}

impl Digits {
    pub fn new(seconds: u64) -> Self {
        Self {
            seconds: seconds.min(MOST),
            hours: seconds >= HOUR,
            held: None,
        }
    }

    /// How many seconds one step of each digit is, and how many digits there are in its place.
    fn places(&self) -> [(u64, u64); 4] {
        if self.hours {
            [(10 * HOUR, 3), (HOUR, 10), (600, 6), (60, 10)]
        } else {
            [(600, 6), (60, 10), (10, 6), (1, 10)]
        }
    }

    fn digit(&self, digit: usize) -> u64 {
        let (step, count) = self.places()[digit];
        self.seconds / step % count
    }

    /// After the last comes the first, and the other digits stay. What would be more than a day
    /// is left out.
    fn step(&mut self, digit: usize, up: bool) {
        let (step, count) = self.places()[digit];
        let old = self.digit(digit);
        let rest = self.seconds - old * step;
        let next = |number: u64| (old + if up { number } else { count - number }) % count;
        let mut all = (1..=count).map(|number| rest + next(number) * step);
        let found = all.find(|seconds| *seconds <= MOST);
        self.seconds = found.unwrap_or(self.seconds);
    }

    /// Four digits cannot show an hour as minutes, so then there is no way back.
    fn can_switch(&self) -> bool {
        !self.hours || self.seconds < HOUR
    }

    /// Zero is there on the way to another time, but nothing starts with it.
    pub fn done(&self) -> Outcome {
        match self.seconds {
            0 => Outcome::Open,
            seconds => Outcome::Done(seconds),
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

    pub fn turn(&mut self, grid: Grid, dial: u8, steps: i32) {
        if let Some(digit) = grid.digit_of_dial(dial) {
            for _ in 0..steps.unsigned_abs().min(100) {
                self.step(digit, steps > 0);
            }
        }
    }

    pub fn tap(&mut self, grid: Grid, (width, height): (u32, u32), x: u32) -> Outcome {
        let plan = plan(width as f32, height as f32, grid);
        let x = x as f32;
        if x < plan.cancel.x + plan.cancel.width + 6.0 {
            return Outcome::Cancel;
        }
        if x >= plan.done.x - 4.0 {
            return self.done();
        }
        let switch = plan.switch;
        let is_near = (switch.x - 4.0..switch.x + switch.width + 4.0).contains(&x);
        if is_near && self.can_switch() {
            self.hours = !self.hours;
        }
        Outcome::Open
    }

    pub fn draw(&self, pen: &mut Pen, grid: Grid) {
        pen.drawing.has_look = true;
        let color = pen.dress.tone(ACCENT);
        let plan = plan(pen.width, pen.height, grid);
        cancel_button(pen, plan.cancel);
        for digit in 0..4 {
            let wide = plan.letters * DIGIT + 4.0;
            let middle = grid.middle(digit, pen.width);
            let place = area(middle - wide / 2.0, 0.0, wide, pen.height);
            let text = self.digit(digit).to_string();
            pen.text(place, text, size(plan.letters).digits().center());
        }
        let switch = plan.switch;
        pen.text(plan.colon, ":", size(44.0).digits().center());
        self.draw_switch(pen, switch);
        if self.hours && !self.seconds.is_multiple_of(60) {
            // They still count.
            let text = format!("+ {} s", self.seconds % 60);
            let middle = (grid.middle(2, pen.width) + grid.middle(3, pen.width)) / 2.0;
            let place = area(middle - 34.0, pen.height - 28.0, 68.0, 20.0);
            pen.text(place, text, size(15.0).center().color(MUTED));
        }
        let (ground, ink) = match self.done() {
            Outcome::Done(_) => (color.as_str(), ON_COLOR),
            _ => (RAISED, FAINT),
        };
        button(pen, plan.done, "check", "Done", ground, ink);
    }

    /// Both views next to each other, and the one that is there is lit.
    fn draw_switch(&self, pen: &mut Pen, at: Area) {
        pen.fill(at, RAISED, 10.0);
        let half = at.width / 2.0;
        for (number, text) in ["min:s", "h:min"].into_iter().enumerate() {
            let is_here = (number == 1) == self.hours;
            let place = area(at.x + half * number as f32, at.y, half, at.height);
            if is_here {
                let lit = area(place.x + 3.0, place.y + 3.0, half - 6.0, at.height - 6.0);
                pen.fill(lit, "#5a5a5a", 8.0);
            }
            let color = match is_here {
                true => TEXT,
                false if self.can_switch() => MUTED,
                false => FAINT,
            };
            let letters = f32::min(16.0, (half - 8.0) / measure(text, 1.0, true));
            pen.text(place, text, size(letters).bold().center().color(color));
        }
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

    fn shown(digits: &Digits) -> String {
        (0..4)
            .map(|digit| digits.digit(digit).to_string())
            .collect()
    }

    fn stepped(seconds: u64, hours: bool, digit: usize, up: bool) -> String {
        let mut digits = Digits::new(seconds);
        digits.hours = hours;
        digits.step(digit, up);
        shown(&digits)
    }

    #[test]
    fn digits_turn_over_and_leave_the_others_alone() {
        assert_eq!(shown(&Digits::new(754)), "1234");
        assert_eq!(shown(&Digits::new(3 * HOUR + 1500)), "0325");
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
        assert_eq!(shown(&Digits::new(MOST)), "2400");
        assert_eq!(stepped(MOST, true, 3, true), "2400");
        assert_eq!(stepped(MOST, true, 1, true), "2000");
        assert_eq!(stepped(HOUR * 19, true, 0, true), "0900");
        assert_eq!(stepped(HOUR * 9, true, 0, false), "1900");
        // Every way of all digits, from many times.
        for start in (0..=MOST).step_by(977) {
            let old = Digits::new(start);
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
        let middle = plan(800.0, 100.0, PLUS).switch;
        let middle = (middle.x + middle.width / 2.0) as u32;
        let mut digits = Digits::new(754);
        digits.tap(PLUS, (800, 100), middle);
        assert_eq!((shown(&digits).as_str(), digits.seconds), ("0012", 754));
        digits.tap(PLUS, (800, 100), middle);
        assert_eq!((shown(&digits).as_str(), digits.seconds), ("1234", 754));
        // An hour has no place in minutes and seconds.
        let mut digits = Digits::new(HOUR + 754);
        digits.tap(PLUS, (800, 100), middle);
        assert_eq!(shown(&digits), "0112");
        assert_eq!(digits.done(), Outcome::Done(HOUR + 754));
    }

    #[test]
    fn zero_starts_nothing() {
        let mut digits = Digits::new(60);
        digits.turn(PLUS, 1, -1);
        assert_eq!(digits.tap(PLUS, (800, 100), 780), Outcome::Open);
        digits.turn(PLUS, 2, 3);
        assert_eq!(digits.tap(PLUS, (800, 100), 780), Outcome::Done(30));
        assert_eq!(digits.tap(PLUS, (800, 100), 20), Outcome::Cancel);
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
        let mut digits = Digits::new(1);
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
            for (seconds, hours) in [(754, false), (754, true), (0, false), (MOST, true)] {
                let mut digits = Digits::new(seconds);
                digits.hours = hours;
                let mut pen = Pen::new(width, 100);
                digits.draw(&mut pen, grid);
                let drawing = pen.finish();
                check(&drawing, width, 100);
                save(&drawing, &format!("digits-{seconds}-{hours}"), width, 100);
                let plan = plan(width as f32, 100.0, grid);
                let half = plan.letters * DIGIT / 2.0;
                let of = |digit| grid.middle(digit, width as f32);
                assert!(of(0) - half > plan.cancel.x + plan.cancel.width);
                assert!(of(3) + half < plan.done.x);
                assert!(of(1) + half < plan.switch.x);
                assert!(plan.switch.x + plan.switch.width < plan.done.x);
                assert!(plan.switch.width >= 140.0);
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
