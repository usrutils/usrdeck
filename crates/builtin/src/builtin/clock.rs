// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The clock, in five styles. It wakes up once a minute, or once a second with seconds.

use std::fmt::Write;
use std::time::{Duration, SystemTime};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan, ZonedDateTime};
use serde_json::Value;
use usrdeck_core::action::{ActionInfo, Field};

use super::{Action, Now};
use crate::fields;
use crate::pen::{ACCENT, DIGIT, FAINT, MUTED, Pen, RAISED, TEXT, area, measure, size};
use crate::worker::{switch, text};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Look {
    Digits,
    Date,
    Analog,
    Week,
    Calendar,
}

pub struct Clock {
    look: Look,
    twelve: bool,
    seconds: bool,
    color: String,
    /// The name as it is shown, and the zone. An unknown one shows up in the picture.
    zone: Result<Option<(String, TimeZone)>, String>,
}

pub fn info() -> ActionInfo {
    let options = [
        ("digits", "Large digits"),
        ("date", "Digits and date"),
        ("analog", "Hands"),
        ("week", "Digits and week"),
        ("calendar", "Calendar page"),
    ];
    let settings: Vec<Field> = vec![
        fields::choice("style", "Style", &options),
        fields::switch("twelve", "12 hours", false),
        fields::switch("seconds", "Seconds", false),
        fields::note(
            fields::text("zone", "Time zone", "Asia/Tokyo"),
            "Empty for the time of this computer",
        ),
        fields::color("color", "Color", ACCENT),
    ];
    fields::action(
        "builtin/clock",
        "Clock",
        "Time",
        "clock",
        fields::PICTURES,
        "Time and date in several styles",
        settings,
    )
}

impl Clock {
    pub fn new() -> Self {
        Self {
            look: Look::Digits,
            twelve: false,
            seconds: false,
            color: ACCENT.into(),
            zone: Ok(None),
        }
    }

    /// Hours and minutes, and what stands small next to them.
    fn digits(&self, time: &ZonedDateTime) -> (String, String) {
        let hour = if self.twelve {
            (time.hour() + 11) % 12 + 1
        } else {
            time.hour()
        };
        let digits = if self.twelve {
            format!("{hour}:{:02}", time.minute())
        } else {
            format!("{hour:02}:{:02}", time.minute())
        };
        let half = match (self.twelve, time.hour()) {
            (false, _) => "",
            (true, ..12) => "AM",
            (true, _) => "PM",
        };
        (digits, half.into())
    }

    /// Draws the digits as large as they fit, from the left or in the middle. Returns their end.
    fn time(
        &self,
        pen: &mut Pen,
        at: usrdeck_core::draw::Area,
        time: &ZonedDateTime,
        center: bool,
    ) -> f32 {
        let (digits, half) = self.digits(time);
        let small = self.seconds || !half.is_empty();
        let letters = digits.chars().count() as f32 * DIGIT;
        // The small ones are two digits at 0.4 of the size, after a gap.
        let extra = if small { 2.0 * DIGIT * 0.4 + 0.08 } else { 0.0 };
        let large = f32::min(at.width / (letters + extra), at.height * 1.15).floor();
        let width = letters * large;
        let whole = (letters + extra) * large;
        let x = if center {
            at.x + (at.width - whole) / 2.0
        } else {
            at.x
        };
        pen.text(
            area(x, at.y, width + 1.0, at.height),
            digits,
            size(large).digits().center(),
        );
        if small {
            let x = x + width + 0.08 * large;
            let letters = large * 0.4;
            let style = size(letters).digits();
            let middle = at.y + at.height / 2.0;
            // So that they stand on the same line as the large digits, or hang from their top.
            let away = (large - letters) * 0.365;
            let mut line = |y: f32, text: String, color: &str| {
                let place = area(x, y - letters / 2.0, 2.0 * DIGIT * letters + 1.0, letters);
                pen.text(place, text, style.color(color));
            };
            if self.seconds {
                line(middle + away, format!("{:02}", time.second()), &self.color);
            }
            if !half.is_empty() {
                let y = if self.seconds {
                    middle - away
                } else {
                    middle + away
                };
                line(y, half, MUTED);
            }
        }
        x + whole
    }

    fn on_key(&self, pen: &mut Pen, time: &ZonedDateTime) {
        match self.look {
            Look::Digits => {
                // Hours over minutes are twice as large as in one line.
                let (digits, half) = self.digits(time);
                let (hours, minutes) = digits.split_once(':').unwrap_or((&digits, ""));
                let small = if self.seconds {
                    format!("{:02} {half}", time.second()).trim().to_string()
                } else {
                    half
                };
                let large = if small.is_empty() { 62.0 } else { 54.0 };
                let height = large * 0.86;
                let room = if small.is_empty() { 0.0 } else { 18.0 };
                let y = (120.0 - 2.0 * height - room) / 2.0;
                let line = |line: f32| area(0.0, y + line * height, 120.0, height);
                pen.text(line(0.0), hours, size(large).digits().center());
                let minute_style = size(large).digits().center().color(&self.color);
                pen.text(line(1.0), minutes, minute_style);
                let under = area(0.0, y + 2.0 * height, 120.0, 18.0);
                pen.text(under, small, size(15.0).digits().center().color(MUTED));
            }
            Look::Date | Look::Week => {
                self.time(pen, area(6.0, 14.0, 108.0, 46.0), time, true);
                if self.look == Look::Week {
                    week_row(
                        pen,
                        area(6.0, 66.0, 108.0, 40.0),
                        time.date(),
                        7,
                        &self.color,
                    );
                    return;
                }
                let line = area(4.0, 64.0, 112.0, 20.0);
                let day = name(time, "%A");
                pen.text(line, day, size(16.0).bold().center().color(&self.color));
                let line = area(4.0, 85.0, 112.0, 20.0);
                pen.text(line, name(time, "%-d %b"), size(15.0).center().color(MUTED));
            }
            Look::Analog => self.face(pen, 120.0, 0.0, time),
            Look::Calendar => {
                pen.fill(area(12.0, 10.0, 96.0, 100.0), RAISED, 12.0);
                let line = area(12.0, 15.0, 96.0, 20.0);
                let month = name(time, "%B");
                pen.text(line, month, size(14.0).bold().center().color(&self.color));
                let line = area(12.0, 34.0, 96.0, 48.0);
                let day = time.day().to_string();
                pen.text(line, day, size(46.0).digits().center());
                let line = area(12.0, 84.0, 96.0, 20.0);
                pen.text(line, name(time, "%A"), size(13.0).center().color(MUTED));
            }
        }
    }

    fn on_strip(&self, pen: &mut Pen, time: &ZonedDateTime) {
        let width = pen.width;
        let edge = if width < 160.0 { 6.0 } else { 14.0 };
        let inner = width - 2.0 * edge;
        match self.look {
            Look::Digits => {
                self.time(pen, area(edge, 8.0, inner, 84.0), time, true);
            }
            Look::Date if width < 300.0 => {
                self.time(pen, area(edge, 8.0, inner, 54.0), time, true);
                let long = name(time, "%A, %-d %B");
                let short = name(time, "%a, %-d %b");
                let letters = if width < 160.0 { 13.0 } else { 16.0 };
                let day = first_that_fits([long, short], inner, letters, false);
                let line = area(edge, 66.0, inner, 22.0);
                pen.text(line, day, size(letters).center().color(MUTED));
            }
            Look::Date => {
                let room = f32::min(inner * 0.55, 330.0);
                let end = self.time(pen, area(edge, 10.0, room, 80.0), time, false) + 26.0;
                self.date_block(pen, end, width - edge - end, time);
            }
            Look::Analog => {
                let left = if width < 200.0 {
                    (width - 100.0) / 2.0
                } else {
                    8.0
                };
                self.face(pen, 100.0, left, time);
                if width >= 300.0 {
                    let left = left + 124.0;
                    let room = f32::min((width - left - edge) * 0.6, 280.0);
                    if width < 420.0 {
                        self.date_block(pen, left, width - edge - left, time);
                    } else {
                        let end = self.time(pen, area(left, 14.0, room, 72.0), time, false);
                        self.date_block(pen, end + 26.0, width - edge - end - 26.0, time);
                    }
                } else if width >= 200.0 {
                    let place = |y| area(112.0, y, width - 112.0 - 8.0, 22.0);
                    let day = name(time, "%A");
                    let day = first_that_fits([day, name(time, "%a")], width - 120.0, 15.0, true);
                    pen.text(place(28.0), day, size(15.0).bold().color(&self.color));
                    pen.text(place(50.0), name(time, "%-d %b"), size(15.0).color(MUTED));
                }
            }
            Look::Week if width < 340.0 => {
                self.time(pen, area(edge, 4.0, inner, 48.0), time, true);
                let row = area(edge, 54.0, inner, 42.0);
                week_row(pen, row, time.date(), 7, &self.color);
            }
            Look::Week => {
                let room = f32::min(inner * 0.42, 260.0);
                let end = self.time(pen, area(edge, 12.0, room, 76.0), time, false) + 24.0;
                let rest = width - edge - end;
                // Next week, too, when the days would be far apart.
                let days = if rest >= 420.0 { 14 } else { 7 };
                let title = area(end, 10.0, rest, 22.0);
                let week = format!("Week {}", time.date().iso_week_date().week());
                let room = rest - measure(&week, 15.0, false) - 12.0;
                let months = ["%B %Y", "%B", "%b"].map(|format| name(time, format));
                let month = first_that_fits(months, room, 16.0, true);
                pen.text(title, month, size(16.0).bold());
                pen.text(title, week, size(15.0).right().color(MUTED));
                week_row(
                    pen,
                    area(end, 40.0, rest, 48.0),
                    time.date(),
                    days,
                    &self.color,
                );
            }
            Look::Calendar => {
                pen.fill(area(edge, 10.0, 80.0, 80.0), RAISED, 12.0);
                let line = area(edge, 14.0, 80.0, 18.0);
                let month = name(time, "%b");
                pen.text(line, month, size(14.0).bold().center().color(&self.color));
                let day = area(edge, 32.0, 80.0, 52.0);
                pen.text(day, time.day().to_string(), size(46.0).digits().center());
                let left = edge + 80.0 + 14.0;
                let rest = width - left - edge;
                if width < 160.0 {
                    return;
                }
                if width < 420.0 {
                    let day =
                        first_that_fits([name(time, "%A"), name(time, "%a")], rest, 17.0, true);
                    pen.text(area(left, 18.0, rest, 24.0), day, size(17.0).bold());
                    self.time(
                        pen,
                        area(left, 46.0, f32::min(rest, 130.0), 36.0),
                        time,
                        false,
                    );
                } else {
                    let room = f32::min(rest * 0.5, 300.0);
                    let block = rest - room - 20.0;
                    self.date_block(pen, left, block, time);
                    self.time(pen, area(left + block + 20.0, 14.0, room, 72.0), time, true);
                }
            }
        }
    }

    /// The day in words, next to the time.
    fn date_block(&self, pen: &mut Pen, x: f32, width: f32, time: &ZonedDateTime) {
        if width < 40.0 {
            return;
        }
        let day = first_that_fits([name(time, "%A"), name(time, "%a")], width, 24.0, true);
        pen.text(
            area(x, 18.0, width, 32.0),
            day,
            size(24.0).bold().color(&self.color),
        );
        let week = time.date().iso_week_date().week();
        let long = name(time, "%-d %B %Y");
        let full = format!("{long}, week {week}");
        let date = first_that_fits(
            [full, long, name(time, "%-d %B"), name(time, "%-d %b")],
            width,
            18.0,
            false,
        );
        pen.text(area(x, 52.0, width, 26.0), date, size(18.0).color(MUTED));
    }

    /// A round clock. The renderer has no slanted lines, so it is an SVG.
    fn face(&self, pen: &mut Pen, side: f32, x: f32, time: &ZonedDateTime) {
        let mut svg =
            String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-60 -60 120 120">"#);
        let _ = write!(svg, r#"<circle r="54" fill="{RAISED}"/>"#);
        for mark in 0..60 {
            let (from, width, color) = match mark {
                mark if mark % 15 == 0 => (42, 3.5, TEXT),
                mark if mark % 5 == 0 => (45, 2.5, MUTED),
                // At this size they would only blur.
                _ if side < 110.0 => continue,
                _ => (48, 1.0, FAINT),
            };
            let angle = mark * 6;
            let _ = write!(
                svg,
                r#"<path d="M0-{from}V-50" transform="rotate({angle})" stroke="{color}" stroke-width="{width}" stroke-linecap="round"/>"#
            );
        }
        let minute = f32::from(time.minute());
        let hour = f32::from(time.hour() % 12) + minute / 60.0;
        let mut hand = |angle: f32, back: i32, length: i32, width: f32, color: &str| {
            let _ = write!(
                svg,
                r#"<path d="M0 {back}V-{length}" transform="rotate({angle:.1})" stroke="{color}" stroke-width="{width}" stroke-linecap="round"/>"#
            );
        };
        hand(hour * 30.0, 0, 26, 6.0, TEXT);
        hand(minute * 6.0, 0, 41, 4.0, TEXT);
        if self.seconds {
            let second = f32::from(time.second());
            hand(second * 6.0, 10, 44, 1.8, &self.color);
        }
        let _ = write!(svg, r#"<circle r="4.5" fill="{}"/></svg>"#, self.color);
        let source = format!("data:image/svg+xml;base64,{}", STANDARD.encode(svg));
        pen.image(area(x, 0.0, side, side), source, 0.0);
    }
}

/// The days from Monday on, with a mark on today.
fn week_row(pen: &mut Pen, at: usrdeck_core::draw::Area, today: Date, days: i32, color: &str) {
    let past = today.weekday().to_monday_zero_offset();
    let step = at.width / days as f32;
    let letters = f32::min(step * 0.62, 16.0);
    for number in 0..days {
        let Ok(day) = today.checked_add((number - i32::from(past)).days()) else {
            continue;
        };
        let x = at.x + number as f32 * step;
        let is_today = day == today;
        if is_today {
            let width = f32::min(step, 34.0);
            let mark = area(x + (step - width) / 2.0, at.y, width, at.height);
            pen.fill(mark, color, f32::min(8.0, width / 3.0));
        }
        let weekend = number % 7 >= 5;
        let (above, below) = match (is_today, weekend) {
            (true, _) => ("#0c0c0c", "#0c0c0c"),
            (false, true) => (FAINT, MUTED),
            (false, false) => (MUTED, TEXT),
        };
        let half = at.height / 2.0;
        let name = &day.strftime("%a").to_string()[..1];
        let line = area(x, at.y + 1.0, step, half);
        pen.text(line, name, size(letters * 0.85).center().color(above));
        let line = area(x, at.y + half - 1.0, step, half);
        let style = size(letters).digits().center().color(below);
        pen.text(line, day.day().to_string(), style);
    }
}

fn name(time: &ZonedDateTime, format: &str) -> String {
    time.strftime(format).to_string()
}

/// The last one if none fits.
fn first_that_fits<const N: usize>(
    texts: [String; N],
    width: f32,
    size: f32,
    bold: bool,
) -> String {
    let mut last = String::new();
    for text in texts {
        if measure(&text, size, bold) <= width {
            return text;
        }
        last = text;
    }
    last
}

impl Action for Clock {
    fn settings(&mut self, settings: &Value) {
        self.look = match text(settings, "style", "digits") {
            "date" => Look::Date,
            "analog" => Look::Analog,
            "week" => Look::Week,
            "calendar" => Look::Calendar,
            _ => Look::Digits,
        };
        self.twelve = switch(settings, "twelve", false);
        self.seconds = switch(settings, "seconds", false);
        self.color = text(settings, "color", ACCENT).into();
        let zone = text(settings, "zone", "").trim();
        self.zone = match zone {
            "" => Ok(None),
            _ => TimeZone::get(zone)
                .map(|found| Some((zone.to_string(), found)))
                .map_err(|_| zone.to_string()),
        };
    }

    fn draw(&mut self, pen: &mut Pen, now: Now) {
        let zone = match &self.zone {
            Ok(Some((_, zone))) => zone.clone(),
            Ok(None) => TimeZone::system(),
            Err(name) => {
                let line = |y| area(4.0, y, pen.width - 8.0, 20.0);
                let (first, second) = (line(28.0), line(52.0));
                pen.text(first, "Unknown zone", size(14.0).center());
                pen.text(second, name.as_str(), size(13.0).center().color(MUTED));
                return;
            }
        };
        let time = Timestamp::try_from(now.wall)
            .unwrap_or_default()
            .to_zoned_datetime(zone);
        if pen.height >= 110.0 {
            self.on_key(pen, &time);
        } else {
            self.on_strip(pen, &time);
        }
    }

    fn next(&self, now: Now, shown: bool) -> Option<SystemTime> {
        if !shown || self.zone.is_err() {
            return None;
        }
        let step = if self.seconds { 1 } else { 60 };
        let since = now.wall.duration_since(SystemTime::UNIX_EPOCH).ok()?;
        let next = (since.as_secs() / step + 1) * step;
        Some(SystemTime::UNIX_EPOCH + Duration::from_secs(next))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pen::tests::{check, save};
    use serde_json::json;

    fn at(text: &str) -> Now {
        let time: Timestamp = text.parse().unwrap();
        Now {
            wall: SystemTime::UNIX_EPOCH + Duration::from_nanos(time.as_nanosecond() as u64),
            boot: Duration::ZERO,
        }
    }

    #[test]
    fn every_style_fits_everywhere() {
        for style in ["digits", "date", "analog", "week", "calendar"] {
            for twelve in [false, true] {
                for seconds in [false, true] {
                    let mut clock = Clock::new();
                    clock.settings(&json!({
                        "style": style, "twelve": twelve, "seconds": seconds, "zone": "UTC",
                    }));
                    // A long weekday and month, and two digits everywhere.
                    let now = at("2026-09-30T22:58:59Z");
                    for (width, height) in [
                        (120, 120),
                        (100, 100),
                        (200, 100),
                        (290, 100),
                        (400, 100),
                        (600, 100),
                        (800, 100),
                    ] {
                        let mut pen = Pen::new(width, height);
                        clock.draw(&mut pen, now);
                        let drawing = pen.finish();
                        check(&drawing, width, height);
                        let name = format!("clock-{style}-{twelve}-{seconds}");
                        save(&drawing, &name, width, height);
                    }
                }
            }
        }
    }

    #[test]
    fn twelve_hours() {
        let mut clock = Clock::new();
        clock.settings(&json!({"twelve": true}));
        let digits = |clock: &Clock, text: &str| {
            let time: Timestamp = text.parse().unwrap();
            clock.digits(&time.to_zoned_datetime(TimeZone::UTC))
        };
        assert_eq!(
            digits(&clock, "2026-01-01T00:05:00Z"),
            ("12:05".into(), "AM".into())
        );
        assert_eq!(
            digits(&clock, "2026-01-01T12:05:00Z"),
            ("12:05".into(), "PM".into())
        );
        assert_eq!(
            digits(&clock, "2026-01-01T23:05:00Z"),
            ("11:05".into(), "PM".into())
        );
        clock.settings(&json!({}));
        assert_eq!(
            digits(&clock, "2026-01-01T03:05:00Z"),
            ("03:05".into(), "".into())
        );
    }

    #[test]
    fn it_sleeps_until_the_picture_changes() {
        let mut clock = Clock::new();
        let now = at("2026-01-01T10:00:20.5Z");
        assert_eq!(clock.next(now, true), Some(at("2026-01-01T10:01:00Z").wall));
        assert_eq!(clock.next(now, false), None);
        clock.settings(&json!({"seconds": true}));
        assert_eq!(clock.next(now, true), Some(at("2026-01-01T10:00:21Z").wall));
    }
}
