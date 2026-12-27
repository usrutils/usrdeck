// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Chooses the time of a timer on the whole touch strip, from round times.

use crate::pen::{Pen, duration};
use crate::slider::{Slider, Touch, length, swipe, touch};

/// The most that a timer can have.
pub const MOST: u64 = 86_400;
const MINUTE: u64 = 60;
const HOUR: u64 = 3600;

/// Round times. Those with the largest number in the middle go first when there is no room for
/// all.
const MARKS: [(u64, u8, &str); 15] = [
    (MINUTE, 0, "1 min"),
    (3 * MINUTE, 0, "3"),
    (5 * MINUTE, 0, "5"),
    (10 * MINUTE, 0, "10"),
    (15 * MINUTE, 0, "15"),
    (20 * MINUTE, 0, "20"),
    (30 * MINUTE, 0, "30"),
    (45 * MINUTE, 0, "45"),
    (HOUR, 0, "1 h"),
    (90 * MINUTE, 2, "1\u{bd}"),
    (2 * HOUR, 0, "2"),
    (4 * HOUR, 1, "4"),
    (6 * HOUR, 4, "6"),
    (12 * HOUR, 3, "12"),
    (MOST, 5, "24 h"),
];
/// A finger needs this much of the bar.
const FINGER: f32 = 36.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Still open, and maybe different.
    Open,
    Cancel,
    /// Somebody wants to set each digit.
    Edit,
    /// Start with this many seconds.
    Done(u64),
}

/// What there is to touch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strip {
    pub size: (u32, u32),
    /// The deck has keys to set each digit.
    pub has_edit: bool,
}

impl Strip {
    fn marks(self) -> Vec<(u64, &'static str)> {
        let room = (length(self.size, self.has_edit) / FINGER) as usize;
        let fits = |last: &u8| MARKS.iter().filter(|(_, rank, _)| rank <= last).count() <= room;
        let last = (0..=5).rev().find(fits).unwrap_or(0);
        let marks = MARKS.iter().filter(|(_, rank, _)| *rank <= last);
        marks.map(|(seconds, _, text)| (*seconds, *text)).collect()
    }
}

/// Each mark has the same room, and is in the middle of it.
fn place(number: usize, count: usize) -> f32 {
    (number as f32 + 0.5) / count as f32
}

/// The time that is on the strip. Nothing else knows about it before "Done".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub seconds: u64,
}

impl Choice {
    /// Never zero, because such a timer would be over at once.
    pub fn new(seconds: u64) -> Self {
        Self {
            seconds: seconds.clamp(1, MOST),
        }
    }

    fn touched(&mut self, touch: Touch, strip: Strip) -> Outcome {
        match touch {
            Touch::Cancel => return Outcome::Cancel,
            Touch::Done => return self.done(),
            Touch::Edit => return Outcome::Edit,
            Touch::Value(part) => {
                let marks = strip.marks();
                let number = (part * marks.len() as f32) as usize;
                self.seconds = marks[number.min(marks.len() - 1)].0;
            }
            Touch::Nothing => {}
        }
        Outcome::Open
    }

    pub fn tap(&mut self, strip: Strip, x: u32) -> Outcome {
        self.touched(touch(strip.size, strip.has_edit, x), strip)
    }

    pub fn swipe(&mut self, strip: Strip, from: u32, to: u32) -> Outcome {
        self.touched(swipe(strip.size, strip.has_edit, from, to), strip)
    }

    pub fn done(self) -> Outcome {
        Outcome::Done(self.seconds)
    }

    /// The second dial changes single minutes, all others go from mark to mark.
    pub fn turn(&mut self, strip: Strip, dial: u8, steps: i32) {
        let marks = strip.marks();
        let marks = marks.iter().map(|mark| mark.0);
        for _ in 0..steps.unsigned_abs().min(1440) {
            let now = self.seconds;
            let next = match (dial, steps > 0) {
                (1, true) => Some((now / MINUTE + 1) * MINUTE),
                (1, false) => Some(((now - 1) / MINUTE * MINUTE).max(MINUTE)),
                (_, true) => marks.clone().find(|mark| *mark > now),
                (_, false) => marks.clone().rfind(|mark| *mark < now),
            };
            *self = Self::new(next.unwrap_or(now));
        }
    }

    pub fn draw(self, pen: &mut Pen, name: &str, has_edit: bool) {
        let strip = Strip {
            size: (pen.width as u32, pen.height as u32),
            has_edit,
        };
        let marks = strip.marks();
        let places: Vec<(f32, &str)> = marks
            .iter()
            .enumerate()
            .map(|(number, (_, text))| (place(number, marks.len()), *text))
            .collect();
        let slider = Slider {
            name,
            value: &duration(self.seconds),
            longest: if self.seconds < HOUR {
                "59:59"
            } else {
                "24:00:00"
            },
            part: part(self.seconds, &marks),
            marks: &places,
            has_edit,
        };
        slider.draw(pen);
    }
}

/// There are times between two marks too, from the settings, the minutes and the digits.
fn part(seconds: u64, marks: &[(u64, &str)]) -> f32 {
    let count = marks.len();
    let next = marks.iter().position(|(mark, _)| seconds <= *mark);
    let of = |number: usize| (marks[number].0, place(number, count));
    let before = match next {
        Some(0) => (0, 0.0),
        Some(next) => of(next - 1),
        None => of(count - 1),
    };
    let after = next.map_or((MOST, 1.0), of);
    let inside = (seconds - before.0) as f32 / (after.0 - before.0).max(1) as f32;
    before.1 + (after.1 - before.1) * inside
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dress::Dress;
    use crate::pen::tests::{check, save};
    use serde_json::json;
    use usrdeck_core::model::Look;

    fn strip(width: u32, has_edit: bool) -> Strip {
        Strip {
            size: (width, 100),
            has_edit,
        }
    }

    #[test]
    fn a_finger_reaches_every_mark_and_nothing_between() {
        for (width, has_edit) in [(800, false), (800, true), (1200, false), (1200, true)] {
            let strip = strip(width, has_edit);
            let all = strip.marks();
            let marks: Vec<u64> = all.iter().map(|mark| mark.0).collect();
            assert!(marks.contains(&MINUTE) && marks.contains(&(2 * HOUR)));
            assert_eq!(marks.len() == MARKS.len(), width == 1200, "{marks:?}");
            let mut hits = std::collections::BTreeMap::new();
            for x in 0..width {
                let mut choice = Choice::new(77);
                if choice.tap(strip, x) == Outcome::Open && choice.seconds != 77 {
                    *hits.entry(choice.seconds).or_insert(0) += 1;
                }
            }
            assert_eq!(hits.keys().copied().collect::<Vec<_>>(), marks);
            assert!(hits.values().all(|pixels| *pixels >= 35), "{hits:?}");
            for (number, mark) in marks.iter().enumerate() {
                let end = part(*mark, &all);
                assert!((end - place(number, all.len())).abs() < 0.001);
            }
            let parts: Vec<f32> = (1..=1440).map(|minutes| part(minutes * 60, &all)).collect();
            assert!(parts.is_sorted() && parts[1439] <= 1.0);
        }
    }

    #[test]
    fn dials_go_to_marks_or_minutes() {
        let turned = |from, dial, steps| {
            let mut choice = Choice::new(from);
            choice.turn(strip(800, true), dial, steps);
            choice.seconds / 60
        };
        assert_eq!(turned(300, 0, 1), 10);
        assert_eq!(turned(300, 0, -1), 3);
        assert_eq!(turned(420, 2, 1), 10);
        assert_eq!(turned(420, 3, -1), 5);
        assert_eq!(turned(420, 0, -9), 1);
        assert_eq!(turned(300, 1, 2), 7);
        assert_eq!(turned(330, 1, 1), 6);
        assert_eq!(turned(330, 1, -1), 5);
        assert_eq!(turned(300, 1, -9), 1);
        assert_eq!(turned(MOST - 60, 1, 9), 1440);
    }

    #[test]
    fn only_done_gives_a_time() {
        let strip = strip(800, false);
        let most = strip.marks().last().unwrap().0;
        let mut choice = Choice::new(300);
        assert_eq!(choice.tap(strip, 450), Outcome::Open);
        let new = choice.seconds;
        assert_ne!(new, 300);
        assert_eq!(choice.tap(strip, 20), Outcome::Cancel);
        assert_eq!(choice.tap(strip, 780), Outcome::Done(new));
        assert_eq!(choice.swipe(strip, 450, 799), Outcome::Open);
        assert_eq!(choice.seconds, most);
        assert_eq!(choice.swipe(strip, 780, 450), Outcome::Open);
        assert_eq!(choice.seconds, most);
    }

    #[test]
    fn it_fits_on_every_strip() {
        for (name, seconds) in [
            ("", 5),
            ("Tea", 300),
            ("Break", 1800),
            ("A very long name for a timer", 45_296),
            ("Day", MOST),
        ] {
            for width in [400, 600, 800, 1200] {
                for has_edit in [false, true] {
                    let color = if has_edit { "" } else { "#ffd84a" };
                    let settings = json!({"progress_color": color});
                    let dress = Dress::new(&settings, &Look::default());
                    let mut pen = Pen::new(width, 100).dressed(dress);
                    Choice::new(seconds).draw(&mut pen, name, has_edit);
                    let drawing = pen.finish();
                    check(&drawing, width, 100);
                    save(&drawing, &format!("set-{seconds}-{has_edit}"), width, 100);
                }
            }
        }
    }
}
