// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The time that comes up over the deck shortly before an hour, and what it needs to be exact.

use std::path::PathBuf;
use std::time::Duration;

use jiff::ZonedDateTime;
use jiff::tz::TimeZone;
use usrdeck_core::draw::Drawing;
use usrdeck_core::signal::DigitAnimation;
use usrdeck_core::units::TimeStyle;

pub use crate::builtin::alarm::Alarm;
use crate::flip::{self, Kinds};
use crate::pen::{ACCENT, DIGIT, MUTED, Pen, area, size};

/// How long the digits take to change.
pub const CHANGE: Duration = flip::TIME;

/// For the half of the day, in parts of the size of the digits.
const SMALL: f32 = 0.34;
const GAP: f32 = 0.1;

/// The time zone of this computer.
#[derive(Default)]
pub struct Local {
    /// Where it came from, to notice when it changes.
    link: Option<PathBuf>,
}

impl Local {
    /// jiff keeps it for minutes, which is long after a flight.
    pub fn zone(&mut self) -> TimeZone {
        let link = std::fs::read_link("/etc/localtime").ok();
        if link != self.link {
            jiff::tz::reset_system_time_zone_cache();
            self.link = link;
        }
        TimeZone::system()
    }
}

/// A time as the user writes it.
struct Written {
    hours: String,
    minutes: String,
    half: &'static str,
}

impl Written {
    fn new(time: &ZonedDateTime, twelve: bool) -> Self {
        let minutes = format!("{:02}", time.minute());
        if !twelve {
            let hours = format!("{:02}", time.hour());
            return Self {
                hours,
                minutes,
                half: "",
            };
        }
        Self {
            hours: ((time.hour() + 11) % 12 + 1).to_string(),
            minutes,
            half: if time.hour() < 12 { "AM" } else { "PM" },
        }
    }
}

/// One time, or the way to the next one, on a ground of its own size. `passed` is the time since
/// the change. None: it did not change yet.
pub fn face(
    [old, new]: [&ZonedDateTime; 2],
    style: TimeStyle,
    animation: DigitAnimation,
    passed: Option<Duration>,
    (width, height): (u32, u32),
) -> Drawing {
    let [mut old, mut new] = [old, new].map(|time| Written::new(time, style.twelve));
    // From 9 to 10 the digits keep their places.
    let letters = old.hours.len().max(new.hours.len());
    for time in [&mut old, &mut new] {
        time.hours = format!("{:>letters$}", time.hours);
    }
    let draw = |time: &Written| {
        let mut pen = Pen::new(width, height);
        if width * 2 > height * 3 {
            in_a_line(&mut pen, time);
        } else {
            on_a_key(&mut pen, time);
        }
        pen
    };
    let Some(passed) = passed else {
        return draw(&old).finish();
    };
    let mut pen = draw(&new);
    flip::animate(
        &mut pen,
        draw(&old).finish(),
        &Kinds::from(animation),
        passed,
    );
    pen.finish()
}

fn in_a_line(pen: &mut Pen, time: &Written) {
    let letters = (time.hours.len() + 3) as f32 * DIGIT;
    let half = if time.half.is_empty() {
        0.0
    } else {
        GAP + 2.0 * DIGIT * SMALL
    };
    let large = f32::min(pen.width / (letters + half), pen.height * 0.96).floor();
    let mut x = (pen.width - (letters + half) * large) / 2.0;
    let height = pen.height;
    let style = size(large).digits().center();
    let mut put = |text: &str, color: &str| {
        let width = text.len() as f32 * DIGIT * large;
        // One more pixel, so that rounding shortens nothing.
        let place = area(x - 0.5, 0.0, width + 1.0, height);
        pen.text(place, text, style.color(color));
        x += width;
    };
    put(&time.hours, crate::pen::TEXT);
    put(":", MUTED);
    put(&time.minutes, ACCENT);
    if !time.half.is_empty() {
        let letters = large * SMALL;
        let place = area(
            x + GAP * large,
            // On the line of the digits.
            height / 2.0 + (large - letters) * 0.365 - letters / 2.0,
            2.0 * DIGIT * letters + 1.0,
            letters,
        );
        pen.text(
            place,
            time.half,
            size(letters).digits().center().color(MUTED),
        );
    }
}

/// The hours over the minutes, as on the clock, which makes them larger.
fn on_a_key(pen: &mut Pen, time: &Written) {
    let has_half = !time.half.is_empty();
    let (large, room) = if has_half { (0.45, 0.15) } else { (0.52, 0.0) };
    let side = f32::min(pen.width, pen.height);
    let large = large * side;
    let line = large * 0.86;
    let y = (pen.height - 2.0 * line - room * side) / 2.0;
    let width = pen.width;
    let style = size(large).digits().center();
    let hours = time.hours.trim_start();
    pen.text(area(0.0, y, width, line), hours, style);
    let below = area(0.0, y + line, width, line);
    pen.text(below, &*time.minutes, style.color(ACCENT));
    let last = area(0.0, y + 2.0 * line, width, room * side);
    let style = size(0.125 * side).digits().center().color(MUTED);
    pen.text(last, time.half, style);
}

#[cfg(test)]
mod tests {
    use super::*;
    use usrdeck_core::draw::Shape;

    fn texts(times: [&str; 2], twelve: bool, passed: Option<u64>, size: (u32, u32)) -> Vec<String> {
        let [old, new] = times.map(|time| {
            let time: jiff::civil::DateTime = format!("2026-03-04T{time}").parse().unwrap();
            time.to_zoned_datetime(TimeZone::UTC).unwrap()
        });
        let style = TimeStyle {
            twelve,
            first_day: 0,
        };
        let passed = passed.map(Duration::from_millis);
        let drawing = face([&old, &new], style, DigitAnimation::RollUp, passed, size);
        let text = |shape: Shape| match shape {
            Shape::Text { text, .. } => text,
            Shape::Group { mut shapes, .. } => match shapes.remove(0) {
                Shape::Text { text, .. } => format!("moving {text}"),
                _ => panic!("only texts"),
            },
            _ => panic!("only texts"),
        };
        drawing.shapes.into_iter().map(text).collect()
    }

    #[test]
    fn it_is_written_as_the_user_does() {
        let times = ["14:59:53", "15:00"];
        for size in [(400, 100), (120, 120)] {
            let plain = |twelve, passed| -> Vec<String> {
                let mut all = texts(times, twelve, passed, size);
                all.retain(|text| text != ":");
                all
            };
            assert_eq!(plain(false, None), ["14", "59"]);
            assert_eq!(plain(false, Some(400)), ["15", "00"]);
            assert_eq!(plain(true, None), ["2", "59", "PM"]);
            assert_eq!(plain(true, Some(400)), ["3", "00", "PM"]);
        }
    }

    #[test]
    fn digits_that_change_move() {
        let now = texts(["14:59", "15:00"], false, Some(100), (400, 100));
        let expected = [
            "1 ",
            "moving  4",
            "moving  5",
            ":",
            "moving 59",
            "moving 00",
        ];
        assert_eq!(now, expected);
        // Also where a digit comes in front.
        let now = texts(["09:59", "10:00"], true, Some(100), (400, 100));
        assert_eq!(now[..2], ["moving  9", "moving 10"]);
    }
}
