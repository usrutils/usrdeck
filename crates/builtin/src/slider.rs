// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A large bar over the whole touch strip to choose a value, with "Done" at the right end and a
//! small cross at the left one. Whoever uses it knows what the value means. The deck tells a swipe
//! only when the finger lifts, so there is no knob that looks as if it could be dragged.

use usrdeck_core::draw::Area;

use crate::pen::{ACCENT, DIGIT, MUTED, Pen, RAISED, TRACK, area, measure, size};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch {
    Cancel,
    Done,
    /// A place on the bar, from 0 to 1.
    Value(f32),
    /// Between the parts.
    Nothing,
}

pub struct Slider<'a> {
    pub name: &'a str,
    /// Now, such as `5:00`.
    pub value: &'a str,
    /// The longest value that can come, so nothing moves while it changes.
    pub longest: &'a str,
    pub part: f32,
    /// Places on the bar, and what stands below them. Those without room have only a line.
    pub marks: &'a [(f32, &'a str)],
}

struct Plan {
    cancel: Area,
    value: Area,
    bar: Area,
    done: Area,
    /// Whether "Done" has room for its word.
    has_word: bool,
}

const BAR: f32 = 34.0;
const MARK: f32 = 14.0;

fn plan(width: f32, height: f32) -> Plan {
    let is_wide = width >= 600.0;
    let edge = 10.0;
    let cancel = if is_wide { 44.0 } else { 36.0 };
    let value = (width * 0.19).clamp(76.0, 190.0);
    let done = if is_wide { 118.0 } else { 56.0 };
    let gap = if is_wide { 22.0 } else { 14.0 };
    let from = edge + cancel + 8.0 + value + gap;
    let end = width - edge - done - gap;
    Plan {
        cancel: area(edge, (height - cancel) / 2.0, cancel, cancel),
        value: area(edge + cancel + 8.0, 0.0, value, height),
        bar: area(from, height * 0.2, end - from, BAR),
        done: area(width - edge - done, 14.0, done, height - 28.0),
        has_word: is_wide,
    }
}

/// What a tap means, or the end of a swipe. The parts are larger than they look, and the whole
/// height over and under the bar belongs to it.
pub fn touch(width: u32, height: u32, x: u32) -> Touch {
    let plan = plan(width as f32, height as f32);
    let x = x as f32;
    if x < plan.cancel.x + plan.cancel.width + 6.0 {
        Touch::Cancel
    } else if x >= plan.done.x - 6.0 {
        Touch::Done
    } else if x >= plan.bar.x - 12.0 {
        Touch::Value(((x - plan.bar.x) / plan.bar.width).clamp(0.0, 1.0))
    } else {
        Touch::Nothing
    }
}

/// Where a swipe ended. "Done" and the cross need a tap, so a swipe to an end of the bar does
/// not close it.
pub fn swipe(width: u32, height: u32, from: u32, to: u32) -> Touch {
    let bar = plan(width as f32, height as f32).bar;
    match touch(width, height, from) {
        Touch::Value(_) => Touch::Value(((to as f32 - bar.x) / bar.width).clamp(0.0, 1.0)),
        _ => Touch::Nothing,
    }
}

impl Slider<'_> {
    pub fn draw(&self, pen: &mut Pen) {
        let plan = plan(pen.width, pen.height);
        let color = pen.dress.tone(ACCENT);
        pen.drawing.has_look = true;

        pen.fill(plan.cancel, RAISED, plan.cancel.width / 2.0);
        pen.icon(inside(plan.cancel, 0.5), "x", MUTED);

        let letters = self.longest.chars().count().max(1) as f32 * DIGIT;
        let large = f32::min(plan.value.width / letters, 50.0);
        let name = !self.name.is_empty();
        let middle = pen.height * if name { 0.42 } else { 0.5 };
        let line = area(plan.value.x, middle - large / 2.0, plan.value.width, large);
        pen.text(line, self.value, size(large).digits().center());
        if name {
            let line = area(plan.value.x, pen.height - 30.0, plan.value.width, 20.0);
            let style = size(15.0).center().color(MUTED);
            pen.long_text(line, self.name, style);
        }

        let bar = plan.bar;
        let part = self.part.clamp(0.0, 1.0);
        pen.fill(bar, TRACK, 8.0);
        // Not narrower than its corners.
        let full = (bar.width * part).max(16.0);
        pen.fill(area(bar.x, bar.y, full, bar.height), &color, 8.0);
        self.draw_marks(pen, bar);

        pen.fill(plan.done, &color, 12.0);
        // Dark on the accent color, as in the editor.
        if plan.has_word {
            let icon = area(plan.done.x + 12.0, pen.height / 2.0 - 14.0, 28.0, 28.0);
            pen.icon(icon, "check", ON_COLOR);
            let word = area(icon.x + 34.0, icon.y, plan.done.width - 52.0, 28.0);
            pen.text(word, "Done", size(20.0).bold().color(ON_COLOR));
        } else {
            pen.icon(inside(plan.done, 0.6), "check", ON_COLOR);
        }
    }

    fn draw_marks(&self, pen: &mut Pen, bar: Area) {
        let under = bar.y + bar.height + 8.0;
        let mut end = f32::MIN;
        // The last one is the limit, so it is always there.
        let limit = bar.x + bar.width + 10.0;
        let start = |part: f32, text: &str| {
            let width = measure(text, MARK, false);
            f32::min(bar.x + bar.width * part - width / 2.0, limit - width)
        };
        let last = self
            .marks
            .last()
            .map_or(0.0, |(part, text)| start(*part, text));
        let count = self.marks.len();
        for (number, (part, text)) in self.marks.iter().enumerate() {
            let x = bar.x + bar.width * part;
            let line = (x - 1.0).clamp(bar.x, bar.x + bar.width - 2.0);
            pen.fill(area(line, under, 2.0, 6.0), MUTED, 0.0);
            let width = measure(text, MARK, false);
            let left = start(*part, text);
            let is_last = number + 1 == count;
            if left < end + 8.0 || !is_last && left + width + 8.0 > last {
                continue;
            }
            end = left + width;
            let place = area(left - 1.0, under + 8.0, width + 2.0, 18.0);
            pen.text(place, *text, size(MARK).center().color(MUTED));
        }
    }
}

/// The last picture, after "Done".
pub fn success(pen: &mut Pen, text: &str) {
    pen.drawing.has_look = true;
    let color = pen.dress.tone(ACCENT);
    let most = pen.width - 110.0;
    let letters = f32::min(44.0, most / measure(text, 1.0, true));
    let width = measure(text, letters, true);
    let side = 64.0;
    let x = (pen.width - side - 20.0 - width) / 2.0;
    let round = area(x, (pen.height - side) / 2.0, side, side);
    pen.fill(round, &color, side / 2.0);
    pen.icon(inside(round, 0.6), "check", ON_COLOR);
    let line = area(x + side + 20.0, 0.0, width + 4.0, pen.height);
    pen.text(line, text, size(letters).bold());
}

const ON_COLOR: &str = "#101010";

fn inside(at: Area, part: f32) -> Area {
    let side = f32::min(at.width, at.height) * part;
    area(
        at.x + (at.width - side) / 2.0,
        at.y + (at.height - side) / 2.0,
        side,
        side,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_hits_what_is_there() {
        for width in [400, 600, 800, 1200] {
            let plan = plan(width as f32, 100.0);
            assert!(plan.bar.width > 100.0, "{width}");
            let middle = |at: Area| (at.x + at.width / 2.0) as u32;
            assert_eq!(touch(width, 100, middle(plan.cancel)), Touch::Cancel);
            assert_eq!(touch(width, 100, middle(plan.value)), Touch::Nothing);
            assert_eq!(touch(width, 100, middle(plan.done)), Touch::Done);
            let Touch::Value(part) = touch(width, 100, middle(plan.bar)) else {
                panic!("no value at {width}");
            };
            assert!((part - 0.5).abs() < 0.01);
            // A finger that slides too far is not a tap on something else.
            let from = middle(plan.bar);
            assert_eq!(swipe(width, 100, from, width - 1), Touch::Value(1.0));
            assert_eq!(swipe(width, 100, from, 0), Touch::Value(0.0));
            assert_eq!(swipe(width, 100, middle(plan.done), 0), Touch::Nothing);
        }
    }

    #[test]
    fn the_end_fits_too() {
        for width in [400, 800, 1200] {
            let mut pen = Pen::new(width, 100);
            success(&mut pen, "Started: 24:00:00");
            let drawing = pen.finish();
            crate::pen::tests::check(&drawing, width, 100);
            crate::pen::tests::save(&drawing, "set-success", width, 100);
        }
    }
}
