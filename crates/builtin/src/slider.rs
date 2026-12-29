// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A large bar over the whole touch strip to choose a value, with "Done" at the right end and a
//! small cross at the left one. Whoever uses it knows what the value means. The deck tells a swipe
//! only when the finger lifts, so there is no knob that looks as if it could be dragged.

use usrdeck_core::draw::Area;

use crate::builtin::draw_dots;
use crate::pen::{ACCENT, DIGIT, MUTED, Pen, RAISED, TEXT, TRACK, area, measure, size};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch {
    Cancel,
    Done,
    /// To change it in another way.
    Edit,
    /// A place on the bar, from 0 to 1.
    Value(f32),
    /// Between the parts.
    Nothing,
}

pub struct Slider<'a> {
    /// Over the value. A tap there goes to the other kind of value.
    pub word: &'a str,
    /// Which of the two kinds it is, for the dots.
    pub lit: usize,
    /// Below the value.
    pub name: &'a str,
    /// Now, such as `5:00`.
    pub value: &'a str,
    /// The longest value that can come, so nothing moves while it changes.
    pub longest: &'a str,
    pub part: f32,
    /// Places on the bar, and what stands below them. Those without room have only a line.
    pub marks: &'a [(f32, &'a str)],
    /// With a button "Edit".
    pub has_edit: bool,
}

struct Plan {
    cancel: Area,
    value: Area,
    bar: Area,
    edit: Option<Area>,
    done: Area,
}

const BAR: f32 = 34.0;
const MARK: f32 = 14.0;
/// Smaller letters are hard to read on a strip.
pub const SMALL: f32 = 12.0;
const EDGE: f32 = 10.0;

fn plan((width, height): (u32, u32), has_edit: bool) -> Plan {
    let (width, height) = (width as f32, height as f32);
    let is_wide = width >= 600.0;
    // On a narrow strip the bar needs all the room.
    let has_edit = has_edit && is_wide;
    let cancel = if is_wide { 44.0 } else { 36.0 };
    let value = (width * 0.19).clamp(76.0, 190.0);
    let done = match width {
        ..600.0 => 56.0,
        // Two buttons need the room for the bar.
        ..1000.0 if has_edit => 64.0,
        _ => 118.0,
    };
    let gap = if is_wide { 18.0 } else { 14.0 };
    let from = EDGE + cancel + 8.0 + value + gap;
    let button = |x, width| area(x, 14.0, width, height - 28.0);
    let done = button(width - EDGE - done, done);
    let edit = has_edit.then(|| button(done.x - 8.0 - 64.0, 64.0));
    let end = edit.unwrap_or(done).x - gap;
    Plan {
        cancel: area(EDGE, (height - cancel) / 2.0, cancel, cancel),
        value: area(EDGE + cancel + 8.0, 0.0, value, height),
        bar: area(from, height * 0.2, end - from, BAR),
        edit,
        done,
    }
}

/// The room for the word, the value and what is below it.
pub fn beside(size: (u32, u32)) -> f32 {
    plan(size, false).value.width
}

/// How long the bar is, to choose the marks for it.
pub fn length(size: (u32, u32), has_edit: bool) -> f32 {
    plan(size, has_edit).bar.width
}

/// What a tap means, or the end of a swipe. The parts are larger than they look, and the whole
/// height over and under the bar belongs to it.
pub fn touch(size: (u32, u32), has_edit: bool, x: u32) -> Touch {
    let plan = plan(size, has_edit);
    let x = x as f32;
    if x < plan.cancel.x + plan.cancel.width + 6.0 {
        Touch::Cancel
    } else if x >= plan.done.x - 4.0 {
        Touch::Done
    } else if plan.edit.is_some_and(|edit| x >= edit.x - 6.0) {
        Touch::Edit
    } else if x >= plan.bar.x - 12.0 {
        Touch::Value(((x - plan.bar.x) / plan.bar.width).clamp(0.0, 1.0))
    } else {
        Touch::Nothing
    }
}

/// Where a swipe ended. It can start next to the bar, because nobody aims for the exact place. The
/// buttons need a tap, so a swipe to an end of the bar does not press one. A finger that only moved
/// on the button did press it.
pub fn swipe(size: (u32, u32), has_edit: bool, from: u32, to: u32) -> Touch {
    let bar = plan(size, has_edit).bar;
    match (touch(size, has_edit, from), touch(size, has_edit, to)) {
        (Touch::Value(_), _) => Touch::Value(((to as f32 - bar.x) / bar.width).clamp(0.0, 1.0)),
        (_, Touch::Value(part)) => Touch::Value(part),
        (start, end) if start == end => start,
        _ => Touch::Nothing,
    }
}

/// The round cross that closes without a change.
pub fn cancel_button(pen: &mut Pen, at: Area) {
    pen.fill(at, RAISED, at.width / 2.0);
    pen.icon(inside(at, 0.5), "x", MUTED);
}

/// With the word next to the icon, below it or not at all, as there is room.
pub fn button(pen: &mut Pen, at: Area, icon: &str, word: &str, ground: &str, color: &str) {
    pen.fill(at, ground, 12.0);
    if at.width >= 110.0 {
        let place = area(at.x + 12.0, at.y + at.height / 2.0 - 14.0, 28.0, 28.0);
        pen.icon(place, icon, color);
        let line = area(place.x + 34.0, place.y, at.width - 52.0, 28.0);
        pen.text(line, word, size(20.0).bold().color(color));
    } else if pen.width >= 600.0 {
        let place = area(at.x + (at.width - 30.0) / 2.0, at.y + 10.0, 30.0, 30.0);
        pen.icon(place, icon, color);
        let line = area(at.x, at.y + 44.0, at.width, 20.0);
        pen.text(line, word, size(15.0).bold().center().color(color));
    } else {
        pen.icon(inside(at, 0.6), icon, color);
    }
}

impl Slider<'_> {
    pub fn draw(&self, pen: &mut Pen) {
        let size_now = (pen.width as u32, pen.height as u32);
        let plan = plan(size_now, self.has_edit);
        let color = pen.dress.tone(ACCENT);
        pen.drawing.has_look = true;

        cancel_button(pen, plan.cancel);

        let (x, width) = (plan.value.x, plan.value.width);
        let small = f32::min(16.0, width / measure(self.word, 1.0, true));
        let line = area(x, 5.0, width, 20.0);
        pen.text(line, self.word, size(small).bold().center());
        let letters = self.longest.chars().count().max(1) as f32 * DIGIT;
        let large = f32::min(width / letters, 42.0);
        let line = area(x, 45.0 - large / 2.0, width, large);
        pen.text(line, self.value, size(large).digits().center());
        if !self.name.is_empty() {
            let line = area(x, 66.0, width, 18.0);
            // A little smaller before it has to be cut.
            let letters = (width / measure(self.name, 1.0, false)).clamp(SMALL, 14.0);
            let style = size(letters).center().color(MUTED);
            pen.long_text(line, self.name, style);
        }
        draw_dots(pen, x + width / 2.0, 90.0, self.lit, &[true; 2], None);

        let bar = plan.bar;
        let part = self.part.clamp(0.0, 1.0);
        pen.fill(bar, TRACK, 8.0);
        // Not narrower than its corners.
        let full = (bar.width * part).max(16.0);
        pen.fill(area(bar.x, bar.y, full, bar.height), &color, 8.0);
        self.draw_marks(pen, bar);

        if let Some(edit) = plan.edit {
            button(pen, edit, "pencil-simple", "Edit", RAISED, TEXT);
        }
        // Dark on the accent color, as in the editor.
        button(pen, plan.done, "check", "Done", &color, ON_COLOR);
    }

    fn draw_marks(&self, pen: &mut Pen, bar: Area) {
        let under = bar.y + bar.height + 8.0;
        let mut end = f32::MIN;
        // The last one is the limit, so it is always there.
        let limit = bar.x + bar.width + 10.0;
        let start = |part: f32, text: &str| {
            let width = measure(text, MARK, false);
            let middle = bar.x + bar.width * part;
            (middle - width / 2.0).max(bar.x - 6.0).min(limit - width)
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
            let is_now = (part - self.part).abs() < 0.001;
            let color = if is_now { TEXT } else { MUTED };
            pen.text(place, *text, size(MARK).center().color(color));
        }
    }
}

/// The last picture, after "Done".
pub fn success(pen: &mut Pen, text: &str) {
    pen.drawing.has_look = true;
    let color = pen.dress.tone(ACCENT);
    let (side, gap) = if pen.width < 600.0 {
        (48.0, 14.0)
    } else {
        (64.0, 24.0)
    };
    let most = pen.width - side - gap - 24.0;
    let letters = f32::min(44.0, most / measure(text, 1.0, true));
    let width = measure(text, letters, true) + 4.0;
    let x = (pen.width - side - gap - width) / 2.0;
    let round = area(x, (pen.height - side) / 2.0, side, side);
    pen.fill(round, &color, side / 2.0);
    pen.icon(inside(round, 0.6), "check", ON_COLOR);
    let line = area(x + side + gap, 0.0, width, pen.height);
    pen.text(line, text, size(letters).bold());
}

/// For what stands on the accent color.
pub const ON_COLOR: &str = "#101010";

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
            for has_edit in [false, true] {
                let strip = (width, 100);
                let plan = plan(strip, has_edit);
                assert!(plan.bar.width > 60.0, "{width}");
                let middle = |at: Area| (at.x + at.width / 2.0) as u32;
                let tap = |at: Area| touch(strip, has_edit, middle(at));
                assert_eq!(tap(plan.cancel), Touch::Cancel);
                assert_eq!(tap(plan.value), Touch::Nothing);
                assert_eq!(tap(plan.done), Touch::Done);
                let edit = (has_edit && width >= 600).then_some(Touch::Edit);
                assert_eq!(plan.edit.map(tap), edit);
                let Touch::Value(part) = tap(plan.bar) else {
                    panic!("no value at {width}");
                };
                assert!((part - 0.5).abs() < 0.02);
                // A finger that slides too far is not a tap on something else.
                let from = middle(plan.bar);
                let swiped = |from, to| swipe(strip, has_edit, from, to);
                assert_eq!(swiped(from, width - 1), Touch::Value(1.0));
                assert_eq!(swiped(from, 0), Touch::Value(0.0));
                assert_eq!(swiped(middle(plan.done), 0), Touch::Nothing);
                let Touch::Value(part) = swiped(middle(plan.value), from) else {
                    panic!("a swipe from the time to the bar is lost at {width}");
                };
                assert!((part - 0.5).abs() < 0.02);
            }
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
