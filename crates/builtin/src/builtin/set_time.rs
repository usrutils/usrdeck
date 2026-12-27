// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Chooses the time of a timer on the whole touch strip.

use crate::pen::{Pen, duration};
use crate::slider::{Slider, Touch, swipe, touch};

/// The most that a timer can have.
pub const MOST: u64 = 86_400;
const MINUTE: u64 = 60;
const HOUR: u64 = 3600;

/// They have the same distance from each other, so short times have as much room as long ones.
const MARKS: [(u64, &str); 13] = [
    (0, "0"),
    (MINUTE, "1 min"),
    (3 * MINUTE, "3"),
    (5 * MINUTE, "5"),
    (10 * MINUTE, "10"),
    (15 * MINUTE, "15"),
    (20 * MINUTE, "20"),
    (30 * MINUTE, "30"),
    (45 * MINUTE, "45"),
    (HOUR, "1 h"),
    (2 * HOUR, "2"),
    (6 * HOUR, "6"),
    (MOST, "24 h"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Still open, and maybe different.
    Open,
    Cancel,
    /// Start with this many seconds.
    Done(u64),
}

/// The time that is on the strip. Nothing else knows about it before "Done".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    seconds: u64,
}

impl Choice {
    /// Never zero, because such a timer would be over at once.
    pub fn new(seconds: u64) -> Self {
        Self {
            seconds: seconds.clamp(1, MOST),
        }
    }

    fn touched(&mut self, touch: Touch) -> Outcome {
        match touch {
            Touch::Cancel => return Outcome::Cancel,
            Touch::Done => return self.done(),
            Touch::Value(part) => *self = Self::new(at(part)),
            Touch::Nothing => {}
        }
        Outcome::Open
    }

    pub fn tap(&mut self, (width, height): (u32, u32), x: u32) -> Outcome {
        self.touched(touch(width, height, x))
    }

    pub fn swipe(&mut self, (width, height): (u32, u32), from: u32, to: u32) -> Outcome {
        self.touched(swipe(width, height, from, to))
    }

    pub fn done(self) -> Outcome {
        Outcome::Done(self.seconds)
    }

    /// The second dial changes seconds, all others minutes.
    pub fn turn(&mut self, dial: u8, steps: i32) {
        for _ in 0..steps.unsigned_abs() {
            let up = steps > 0;
            // At a border the way down uses the step from below it.
            let now = if up { self.seconds } else { self.seconds - 1 };
            let step = if dial == 1 {
                second_step(now)
            } else {
                minute_step(now)
            };
            let next = if up {
                (self.seconds / step + 1) * step
            } else {
                (self.seconds - 1) / step * step
            };
            *self = Self::new(next);
        }
    }

    pub fn draw(self, pen: &mut Pen, name: &str) {
        let last = (MARKS.len() - 1) as f32;
        let marks: Vec<(f32, &str)> = (0_u8..)
            .zip(MARKS)
            .map(|(number, (_, text))| (f32::from(number) / last, text))
            .collect();
        let slider = Slider {
            name,
            value: &duration(self.seconds),
            longest: if self.seconds < HOUR {
                "59:59"
            } else {
                "24:00:00"
            },
            part: part(self.seconds),
            marks: &marks,
        };
        slider.draw(pen);
    }
}

fn second_step(seconds: u64) -> u64 {
    match seconds {
        0..60 => 1,
        60..300 => 5,
        _ => 15,
    }
}

fn minute_step(seconds: u64) -> u64 {
    match seconds {
        0..60 => 10,
        60..300 => 30,
        300..HOUR => MINUTE,
        HOUR..21_600 => 5 * MINUTE,
        _ => 15 * MINUTE,
    }
}

/// What a finger can hit.
fn touch_step(seconds: f32) -> u64 {
    match seconds as u64 {
        0..60 => 5,
        60..300 => 15,
        300..HOUR => MINUTE,
        HOUR..7200 => 5 * MINUTE,
        7200..21_600 => 15 * MINUTE,
        _ => HOUR,
    }
}

/// The time at a place on the bar.
fn at(part: f32) -> u64 {
    let place = part.clamp(0.0, 1.0) * (MARKS.len() - 1) as f32;
    let number = (place as usize).min(MARKS.len() - 2);
    let (from, to) = (MARKS[number].0 as f32, MARKS[number + 1].0 as f32);
    let seconds = from + (to - from) * (place - number as f32);
    let step = touch_step(seconds);
    ((seconds / step as f32).round() as u64 * step).max(step)
}

fn part(seconds: u64) -> f32 {
    let next = MARKS.iter().position(|(mark, _)| seconds < *mark);
    let Some(next) = next else {
        return 1.0;
    };
    let (from, to) = (MARKS[next - 1].0, MARKS[next].0);
    let inside = (seconds - from) as f32 / (to - from) as f32;
    ((next - 1) as f32 + inside) / (MARKS.len() - 1) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dress::Dress;
    use crate::pen::tests::{check, save};
    use serde_json::json;
    use usrdeck_core::model::Look;

    #[test]
    fn marks_and_places_fit_together() {
        for (seconds, _) in &MARKS[1..] {
            assert_eq!(at(part(*seconds)), *seconds);
        }
        assert_eq!((at(0.0), at(1.0), at(7.0)), (5, MOST, MOST));
        // Longer to the right, and never a jump back.
        let all: Vec<u64> = (0..=400).map(|x| at(x as f32 / 400.0)).collect();
        assert!(all.is_sorted());
        assert!(all.contains(&75) && all.contains(&240) && all.contains(&420));
    }

    #[test]
    fn dials_have_steps_that_fit_the_time() {
        let turned = |from, dial, steps| {
            let mut choice = Choice::new(from);
            choice.turn(dial, steps);
            choice.seconds
        };
        assert_eq!(turned(300, 0, 1), 360);
        assert_eq!(turned(300, 0, -1), 270);
        assert_eq!(turned(60, 0, -1), 50);
        assert_eq!(turned(3600, 0, 1), 3900);
        assert_eq!(turned(3600, 0, -1), 3540);
        assert_eq!(turned(300, 1, 1), 315);
        assert_eq!(turned(300, 1, -1), 295);
        assert_eq!(turned(59, 1, 2), 65);
        // To the next round number.
        assert_eq!(turned(317, 0, 1), 360);
        assert_eq!(turned(317, 0, -1), 300);
        assert_eq!(turned(3, 0, -20), 1);
        assert_eq!(turned(MOST - 60, 0, 9), MOST);
    }

    #[test]
    fn only_done_gives_a_time() {
        let size = (800, 100);
        let mut choice = Choice::new(300);
        assert_eq!(choice.tap(size, 450), Outcome::Open);
        let new = choice.seconds;
        assert_ne!(new, 300);
        assert_eq!(choice.tap(size, 20), Outcome::Cancel);
        assert_eq!(choice.tap(size, 780), Outcome::Done(new));
        assert_eq!(choice.swipe(size, 450, 799), Outcome::Open);
        assert_eq!(choice.seconds, MOST);
        assert_eq!(choice.swipe(size, 780, 450), Outcome::Open);
        assert_eq!(choice.seconds, MOST);
    }

    #[test]
    fn it_fits_on_every_strip() {
        for (name, seconds) in [
            ("", 5),
            ("Tea", 300),
            ("A very long name for a timer", 45_296),
            ("Day", MOST),
        ] {
            for width in [400, 600, 800, 1200] {
                for (color, text) in [("", "accent"), ("#ffd84a", "own")] {
                    let settings = json!({"progress_color": color});
                    let dress = Dress::new(&settings, &Look::default());
                    let mut pen = Pen::new(width, 100).dressed(dress);
                    Choice::new(seconds).draw(&mut pen, name);
                    let drawing = pen.finish();
                    check(&drawing, width, 100);
                    save(&drawing, &format!("set-{seconds}-{text}"), width, 100);
                }
            }
        }
    }
}
