// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What a time on the strip means: one word, and dots that say that there are others. A tap goes
//! to the next one, so there is nothing small to aim for.

use std::time::Duration;

use usrdeck_core::draw::Area;

use crate::pen::{ACCENT, FAINT, MUTED, Pen, TEXT, area, faded, measure, size};

/// How long a word takes to come.
pub const SLIDE: Duration = Duration::from_millis(200);
/// How far it comes, in pixels.
const WAY: f32 = 22.0;
/// A finger that moves less than this wanted to tap.
const TAP: i64 = 40;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Minutes,
    Hours,
    /// A time of the day.
    Until,
}

impl Mode {
    pub const ALL: [Self; 3] = [Self::Minutes, Self::Hours, Self::Until];

    /// In the settings of an item.
    pub fn name(self) -> &'static str {
        match self {
            Self::Minutes => "minutes",
            Self::Hours => "hours",
            Self::Until => "until",
        }
    }

    pub fn from_name(name: &str) -> Self {
        let mut all = Self::ALL.into_iter();
        all.find(|mode| mode.name() == name).unwrap_or_default()
    }

    /// The one after it, or before it. After the last comes the first.
    pub fn next(self, forward: bool) -> Self {
        let step = if forward { 1 } else { 2 };
        Self::ALL[(self as usize + step) % 3]
    }
}

/// A word on its way to its place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slide {
    /// The dot that was lit.
    pub from: usize,
    pub forward: bool,
    pub since: Duration,
}

impl Slide {
    /// From 1 to 0, slower towards the end.
    fn rest(self, now: Duration) -> f32 {
        let passed = now.saturating_sub(self.since).as_secs_f32() / SLIDE.as_secs_f32();
        (1.0 - passed.min(1.0)).powi(3)
    }
}

/// Where a swipe goes: None for a tap, and otherwise whether it is the next one. The words come
/// from the right, so the finger goes to the left for the next.
pub fn direction(from: u32, to: u32) -> Option<bool> {
    let way = i64::from(to) - i64::from(from);
    (way.abs() >= TAP).then_some(way < 0)
}

pub struct Switcher<'a> {
    pub word: &'a str,
    /// Below the word, if there is something to say.
    pub note: &'a str,
    pub lit: usize,
    /// Whether somebody can go there now.
    pub dots: &'a [bool],
    pub slide: Option<Slide>,
}

impl Switcher<'_> {
    /// `letters` is the largest size of the word.
    pub fn draw(&self, pen: &mut Pen, at: Area, letters: f32, now: Duration) {
        let rest = self.slide.map_or(0.0, |slide| slide.rest(now));
        let forward = self.slide.is_none_or(|slide| slide.forward);
        let fit = |text: &str, most: f32, bold| f32::min(most, at.width / measure(text, 1.0, bold));
        let middle = at.x + at.width / 2.0;
        // Without a note the word is closer to the dots.
        let y = at.y + if self.note.is_empty() { 8.0 } else { 0.0 };
        let large = fit(self.word, letters, true);
        let width = (measure(self.word, large, true) + 4.0).min(at.width);
        let away = WAY.min((at.width - width) / 2.0) * rest * if forward { 1.0 } else { -1.0 };
        let line = area(middle - width / 2.0 + away, y, width, letters + 4.0);
        let color = faded(TEXT, 1.0 - rest);
        pen.text(line, self.word, size(large).bold().center().color(&color));
        if !self.note.is_empty() {
            let small = letters * 0.78;
            let line = area(at.x, at.y + letters + 5.0, at.width, small + 4.0);
            let color = faded(MUTED, 1.0 - rest);
            let style = size(fit(self.note, small, false)).center().color(&color);
            pen.text(line, self.note, style);
        }
        let moves = self.slide.map(|slide| (slide.from, rest));
        draw_dots(
            pen,
            middle,
            at.y + at.height - 6.0,
            self.lit,
            self.dots,
            moves,
        );
    }
}

/// The lit one is longer. While it changes, `moves` has the one from before and how much of the
/// way is left.
pub fn draw_dots(
    pen: &mut Pen,
    middle: f32,
    y: f32,
    lit: usize,
    dots: &[bool],
    moves: Option<(usize, f32)>,
) {
    const SIDE: f32 = 6.0;
    const MORE: f32 = 12.0;
    let count = dots.len() as f32;
    let mut x = middle - (count * SIDE + MORE + (count - 1.0) * SIDE) / 2.0;
    let rest = moves.map_or(0.0, |moves| moves.1);
    for (number, can_go) in dots.iter().enumerate() {
        let part = match moves {
            Some((from, _)) if from == number => rest,
            _ if number == lit => 1.0 - rest,
            _ => 0.0,
        };
        let width = SIDE + MORE * part;
        let color = match (number == lit, can_go) {
            (true, _) => pen.dress.tone(ACCENT),
            (_, true) => MUTED.into(),
            (_, false) => FAINT.into(),
        };
        pen.fill(area(x, y, width, SIDE), &color, SIDE / 2.0);
        x += width + SIDE;
    }
}
