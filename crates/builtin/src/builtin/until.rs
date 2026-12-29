// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Times of the day for a timer that ends at one of them, such as 16:00.

use std::time::{Duration, SystemTime};

use jiff::tz::{AmbiguousOffset, TimeZone};
use jiff::{SignedDuration, Timestamp, ToSpan, ZonedDateTime};

const DAY: u32 = 1440;
const QUARTER: u32 = 15;
/// Nobody wants a timer for less than this without saying so.
const SOON: i64 = 5;

/// What stands with a time of the day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Word {
    Today,
    Tomorrow,
}

impl Word {
    pub fn full(self) -> &'static str {
        match self {
            Self::Today => "Until",
            Self::Tomorrow => "Until tomorrow",
        }
    }

    /// Where there is no room for both words.
    pub fn short(self) -> &'static str {
        match self {
            Self::Today => "Until",
            Self::Tomorrow => "Tomorrow",
        }
    }
}

/// Now, as the user reads it.
#[derive(Clone, Debug)]
pub struct Today {
    now: ZonedDateTime,
    /// 1 to 12 with AM and PM.
    pub twelve: bool,
}

impl Today {
    pub fn new(wall: SystemTime, zone: TimeZone, twelve: bool) -> Self {
        let now = Timestamp::try_from(wall).unwrap_or_default();
        let now = now.to_zoned_datetime(zone);
        Self { now, twelve }
    }

    /// When the clock shows this minute of the day the next time. Exactly now is tomorrow. An
    /// hour that comes twice counts twice, and a time that the clock leaves out comes an hour
    /// later.
    fn next(&self, minute: u32) -> ZonedDateTime {
        let time = jiff::civil::time((minute / 60 % 24) as i8, (minute % 60) as i8, 0, 0);
        let found = (0..3).find_map(|days| {
            let date = self.now.date().checked_add(days.days()).ok()?;
            let time = self
                .now
                .time_zone()
                .to_ambiguous_zoned_datetime(date.to_datetime(time));
            let first = match time.offset() {
                AmbiguousOffset::Fold { .. } => time.clone().earlier().ok(),
                _ => None,
            };
            let last = match time.offset() {
                AmbiguousOffset::Fold { .. } => time.later().ok(),
                _ => time.compatible().ok(),
            };
            [first, last]
                .into_iter()
                .flatten()
                .find(|time| *time > self.now)
        });
        found.unwrap_or_else(|| self.now.clone())
    }

    pub fn moment(&self, minute: u32) -> SystemTime {
        wall(self.next(minute).timestamp())
    }

    /// Rounded up, as the digits of a timer are.
    pub fn seconds_to(&self, minute: u32) -> u64 {
        let left = self.now.duration_until(&self.next(minute));
        let is_part = left > SignedDuration::from_secs(left.as_secs());
        left.as_secs() as u64 + u64::from(is_part)
    }

    fn is_tomorrow(&self, minute: u32) -> bool {
        self.next(minute).date() != self.now.date()
    }

    /// "Until" and how long it is until then.
    pub fn words(&self, minute: u32) -> (Word, String) {
        let word = if self.is_tomorrow(minute) {
            Word::Tomorrow
        } else {
            Word::Today
        };
        (word, format!("in {}", length(self.seconds_to(minute))))
    }

    /// How long it is in the longest form that fits, from "in 26 min 14 s" to "26 min".
    pub fn note(&self, minute: u32, fits: impl Fn(&str) -> bool) -> String {
        let seconds = self.seconds_to(minute);
        let long = length(seconds);
        let short = match (seconds / 3600, seconds / 60 % 60) {
            (0, 0) => long.clone(),
            (0, minutes) => format!("{minutes} min"),
            (hours, 0) => format!("{hours} h"),
            (hours, minutes) => format!("{hours} h {minutes}"),
        };
        let all = [format!("in {long}"), long];
        all.into_iter().find(|text| fits(text)).unwrap_or(short)
    }

    /// The first full quarter that is not too soon.
    pub fn first(&self) -> u32 {
        let soon = &self.now + SOON.minutes();
        let time = soon.time();
        let is_part = time.second() != 0 || time.subsec_nanosecond() != 0;
        let minute = time.hour() as u32 * 60 + time.minute() as u32 + u32::from(is_part);
        minute.div_ceil(QUARTER) * QUARTER % DAY
    }

    /// The next four quarters, and full hours after them.
    pub fn marks(&self, count: usize) -> Vec<(u32, String)> {
        let first = self.first();
        let quarters = (0..4).map(|number| first + number * QUARTER);
        let hour = (first + 3 * QUARTER) / 60 + 1;
        let hours = (hour..hour + 21).map(|hour| hour * 60);
        let marks = quarters.chain(hours).take(count.max(1));
        marks
            .map(|minute| (minute % DAY, self.short(minute % DAY)))
            .collect()
    }

    /// For the bar, where many of them stand next to each other.
    fn short(&self, minute: u32) -> String {
        let label = label(minute, self.twelve);
        if !self.twelve {
            return label;
        }
        match minute % 60 {
            0 => label.replace(":00", ""),
            _ => label[..label.len() - 3].into(),
        }
    }

    /// Of a moment that was chosen before. The time zone can be another one by now.
    pub fn label_of(&self, moment: SystemTime) -> String {
        let moment = Timestamp::try_from(moment).unwrap_or_default();
        let time = moment
            .to_zoned_datetime(self.now.time_zone().clone())
            .time();
        label(time.hour() as u32 * 60 + time.minute() as u32, self.twelve)
    }
}

fn wall(time: Timestamp) -> SystemTime {
    let since = Duration::try_from(time.as_duration()).unwrap_or_default();
    SystemTime::UNIX_EPOCH + since
}

/// `16:00`, or `4:00 PM`.
pub fn label(minute: u32, twelve: bool) -> String {
    let (hour, minute) = (minute / 60 % 24, minute % 60);
    if !twelve {
        return format!("{hour}:{minute:02}");
    }
    let half = if hour < 12 { "AM" } else { "PM" };
    format!("{}:{minute:02} {half}", (hour + 11) % 12 + 1)
}

/// The two largest parts are enough.
fn length(seconds: u64) -> String {
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, 0, seconds) => format!("{seconds} s"),
        (0, minutes, 0) => format!("{minutes} min"),
        (0, minutes, seconds) => format!("{minutes} min {seconds} s"),
        (hours, 0, _) => format!("{hours} h"),
        (hours, minutes, _) => format!("{hours} h {minutes} min"),
    }
}

/// The minute of the day in what somebody typed: `16:00`, `16`, `4 PM` or `4:30pm`.
pub fn read(text: &str) -> Option<u32> {
    let text = text.trim().to_lowercase();
    let (text, half) = match (text.strip_suffix("am"), text.strip_suffix("pm")) {
        (Some(text), _) => (text, Some(0)),
        (_, Some(text)) => (text, Some(12)),
        _ => (text.as_str(), None),
    };
    let (hour, minute) = text.split_once([':', '.']).unwrap_or((text, "0"));
    let number = |text: &str| text.trim().parse::<u32>().ok();
    let (hour, minute) = (number(hour)?, number(minute)?);
    let hour = match half {
        Some(half) => (1..=12).contains(&hour).then_some(hour % 12 + half)?,
        None => hour,
    };
    (hour < 24 && minute < 60).then_some(hour * 60 + minute)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn today(zone: &str, (month, day): (i8, i8), (hour, minute, second): (i8, i8, i8)) -> Today {
        let zone = TimeZone::get(zone).unwrap();
        let time = date(2026, month, day).at(hour, minute, second, 0);
        let now = time.to_zoned_datetime(zone.clone()).unwrap();
        Today::new(wall(now.timestamp()), zone, false)
    }

    fn day(time: (i8, i8, i8)) -> Today {
        today("Europe/Berlin", (12, 29), time)
    }

    const FOUR: u32 = 16 * 60;

    #[test]
    fn it_is_the_next_time_of_the_clock() {
        let now = day((15, 33, 46));
        assert_eq!(now.seconds_to(FOUR), 26 * 60 + 14);
        assert_eq!(now.words(FOUR), (Word::Today, "in 26 min 14 s".into()));
        assert_eq!(now.note(FOUR, |_| true), "in 26 min 14 s");
        assert_eq!(now.note(FOUR, |text| text.len() < 12), "26 min 14 s");
        assert_eq!(now.note(FOUR, |_| false), "26 min");
        assert_eq!(now.note(930, |_| false), "23 h 56");
        let words = (Word::Tomorrow, "in 23 h 56 min".into());
        assert_eq!(now.words(15 * 60 + 30), words);
        // Exactly now, there is a whole day left.
        let now = day((16, 0, 0));
        assert_eq!(now.words(FOUR), (Word::Tomorrow, "in 24 h".into()));
        // A part of a second counts as one.
        let later = wall(day((15, 59, 58)).now.timestamp()) + Duration::from_millis(400);
        let now = Today::new(later, now.now.time_zone().clone(), false);
        assert_eq!(now.seconds_to(FOUR), 2);
        assert_eq!(now.label_of(now.moment(FOUR)), "16:00");
    }

    #[test]
    fn it_knows_when_the_clocks_change() {
        let hours = |now: Today, hour: u32| now.seconds_to(hour * 60) as f64 / 3600.0;
        // Summer time begins at 2, which is 3 at once.
        let spring = |time| today("Europe/Berlin", (3, 29), time);
        assert_eq!(hours(spring((1, 0, 0)), 4), 2.0);
        let half = 2 * 60 + 30;
        assert_eq!(spring((1, 0, 0)).seconds_to(half), 5400);
        let now = spring((1, 0, 0));
        assert_eq!(now.label_of(now.moment(half)), "3:30");
        // It ends at 3, which is 2 again.
        let autumn = |time| today("Europe/Berlin", (10, 25), time);
        assert_eq!(hours(autumn((1, 0, 0)), 4), 4.0);
        assert_eq!(autumn((1, 0, 0)).seconds_to(half), 5400);
        // 2:45 for the first time: half past two comes once more.
        assert_eq!(autumn((2, 45, 0)).seconds_to(half), 45 * 60);
    }

    #[test]
    fn it_starts_with_a_full_quarter() {
        let first = |time| label(day(time).first(), false);
        assert_eq!(first((15, 33, 46)), "15:45");
        assert_eq!(first((15, 40, 0)), "15:45");
        assert_eq!(first((15, 40, 1)), "16:00");
        assert_eq!(first((23, 50, 0)), "0:00");
        assert_eq!(first((23, 56, 0)), "0:15");
        let marks = |now: Today, count| -> Vec<String> {
            now.marks(count).into_iter().map(|mark| mark.1).collect()
        };
        let four = ["15:45", "16:00", "16:15", "16:30", "17:00", "18:00"];
        assert_eq!(marks(day((15, 33, 46)), 6), four);
        let mut now = day((22, 48, 0));
        now.twelve = true;
        assert_eq!(
            marks(now, 6),
            ["11 PM", "11:15", "11:30", "11:45", "12 AM", "1 AM"]
        );
        // All of them are within a day, one after the other.
        for hour in 0..24 {
            let now = day((hour, 41, 7));
            let marks = now.marks(99);
            let marks: Vec<u64> = marks.iter().map(|mark| now.seconds_to(mark.0)).collect();
            assert!(marks.is_sorted_by(|one, two| one < two), "{marks:?}");
            assert!(marks[0] >= 300 && marks[marks.len() - 1] < 86_400);
        }
    }

    #[test]
    fn people_write_times_in_many_ways() {
        for text in ["16:00", "16", " 4 PM", "4:00pm", "16.00"] {
            assert_eq!(read(text), Some(FOUR), "{text}");
        }
        assert_eq!((read("12 am"), read("12:30 PM")), (Some(0), Some(750)));
        for text in ["", "24:00", "7:60", "13 PM", "0 AM", "tea", "-1", "4:00:00"] {
            assert_eq!(read(text), None, "{text}");
        }
        assert_eq!(
            (label(0, true), label(750, true)),
            ("12:00 AM".into(), "12:30 PM".into())
        );
        assert_eq!(label(545, false), "9:05");
        for minute in 0..DAY {
            assert_eq!(read(&label(minute, true)), Some(minute));
            assert_eq!(read(&label(minute, false)), Some(minute));
        }
    }
}
