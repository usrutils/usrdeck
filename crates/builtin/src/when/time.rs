// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Times of the day on some days of the week.

use jiff::civil::{DateTime, Weekday};
use serde_json::Value;

use crate::worker::text;

const DAY: i16 = 24 * 60;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hours {
    /// In minutes. The same twice is the whole day.
    from: i16,
    to: i16,
    days: Days,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Days {
    All,
    Work,
    Weekend,
    One(Weekday),
}

/// `9`, `9:30`, `21:30`, `9 pm` or `9:30PM`, in minutes. 24:00 is the end of the day.
fn minutes(text: &str) -> Option<i16> {
    let text = text.trim().to_lowercase();
    let (time, half) = if let Some(time) = text.strip_suffix("am") {
        (time, Some(0))
    } else if let Some(time) = text.strip_suffix("pm") {
        (time, Some(12))
    } else {
        (text.as_str(), None)
    };
    let (hour, minute) = time
        .trim()
        .split_once([':', '.'])
        .unwrap_or((time.trim(), "0"));
    let number = |text: &str| text.parse::<u8>().ok().map(i16::from);
    let (mut hour, minute) = (number(hour)?, number(minute)?);
    if let Some(half) = half {
        if !(1..=12).contains(&hour) {
            return None;
        }
        hour = hour % 12 + half;
    }
    let all = hour * 60 + minute;
    (minute < 60 && all <= DAY).then_some(all % DAY)
}

impl Hours {
    pub fn new(settings: &Value) -> Result<Self, String> {
        let time = |key, default| {
            let time = text(settings, key, default);
            minutes(time).ok_or_else(|| format!("{time} is not a time such as 17:30"))
        };
        Ok(Self {
            from: time("from", "8:00")?,
            to: time("to", "17:00")?,
            days: match text(settings, "days", "all") {
                "work" => Days::Work,
                "weekend" => Days::Weekend,
                "monday" => Days::One(Weekday::Monday),
                "tuesday" => Days::One(Weekday::Tuesday),
                "wednesday" => Days::One(Weekday::Wednesday),
                "thursday" => Days::One(Weekday::Thursday),
                "friday" => Days::One(Weekday::Friday),
                "saturday" => Days::One(Weekday::Saturday),
                "sunday" => Days::One(Weekday::Sunday),
                _ => Days::All,
            },
        })
    }

    /// A time over midnight belongs to the day on which it starts.
    pub fn is_now(&self, now: DateTime) -> bool {
        let minute = i16::from(now.hour()) * 60 + i16::from(now.minute());
        let is_day = |day: Weekday| match self.days {
            Days::All => true,
            Days::Weekend => matches!(day, Weekday::Saturday | Weekday::Sunday),
            Days::Work => !matches!(day, Weekday::Saturday | Weekday::Sunday),
            Days::One(one) => one == day,
        };
        let today = now.weekday();
        if self.from == self.to {
            is_day(today)
        } else if self.from < self.to {
            is_day(today) && (self.from..self.to).contains(&minute)
        } else {
            is_day(today) && minute >= self.from || is_day(today.previous()) && minute < self.to
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;
    use serde_json::json;

    #[test]
    fn times_can_be_written_in_many_ways() {
        for (text, wanted) in [
            ("9", 540),
            ("09:05", 545),
            ("9 pm", 1260),
            ("12:30AM", 30),
            ("12pm", 720),
            ("24:00", 0),
        ] {
            assert_eq!(minutes(text), Some(wanted), "{text}");
        }
        for text in ["", "25", "9:60", "13 pm", "noon", "24:01", "-1"] {
            assert_eq!(minutes(text), None, "{text}");
        }
        assert!(Hours::new(&json!({"from": "x"})).is_err());
    }

    #[test]
    fn a_night_belongs_to_the_day_before() {
        let hours = |from: &str, to: &str, days: &str| {
            Hours::new(&json!({"from": from, "to": to, "days": days})).unwrap()
        };
        // The 25th is a Friday.
        let at = |day, hour| date(2026, 12, day).at(hour, 0, 0, 0);
        let work = hours("8:00", "17:00", "work");
        assert!(work.is_now(at(25, 8)) && !work.is_now(at(25, 17)) && !work.is_now(at(26, 9)));
        let night = hours("22:00", "6:00", "friday");
        assert!(night.is_now(at(25, 23)) && night.is_now(at(26, 5)));
        assert!(!night.is_now(at(25, 5)) && !night.is_now(at(26, 23)));
        let day = hours("0:00", "24:00", "weekend");
        assert!(day.is_now(at(26, 0)) && day.is_now(at(27, 23)) && !day.is_now(at(28, 0)));
    }
}
