// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The full hours, half hours and quarters, as the clocks here show them.

use std::time::{Duration, SystemTime};

use jiff::{Timestamp, ZonedDateTime};

/// How late it may begin, because the computer was busy. After that it is left out.
const LATE: Duration = Duration::from_secs(1);
/// All marks are quarters. Looking at each of them also notices a change of the time zone.
const QUARTER: u8 = 15;

/// The first mark after a time. Marks are `minutes` apart, up to an hour.
pub fn next(after: &ZonedDateTime, minutes: u8) -> Option<ZonedDateTime> {
    let mut mark = after.clone();
    // More than one step only where the clocks change by less than an hour.
    for _ in 0..8 {
        let passed = i64::from(mark.minute()) % i64::from(minutes) * 60 + i64::from(mark.second());
        let next = mark.timestamp().as_second() + i64::from(minutes) * 60 - passed;
        mark = ZonedDateTime::new(
            Timestamp::from_second(next).ok()?,
            after.time_zone().clone(),
        );
        if mark.minute() % (minutes as i8) == 0 && mark.second() == 0 {
            return Some(mark);
        }
    }
    None
}

/// The time from one to the other. Zero when that is in the past.
pub fn until(from: &ZonedDateTime, to: &ZonedDateTime) -> Duration {
    let left = to.timestamp().as_nanosecond() - from.timestamp().as_nanosecond();
    u64::try_from(left).map_or(Duration::ZERO, Duration::from_nanos)
}

/// The mark whose announcement begins now, if there is one. It begins `lead` before the mark.
pub fn begins(now: &ZonedDateTime, minutes: u8, lead: Duration) -> Option<ZonedDateTime> {
    let mark = next(now, minutes)?;
    let left = until(now, &mark);
    (left <= lead && left + LATE > lead).then_some(mark)
}

/// When to look again. What has begun already is left out.
pub fn wake(now: &ZonedDateTime, lead: Duration) -> Option<SystemTime> {
    let earliest = now.timestamp().checked_add(lead).ok()?;
    let earliest = ZonedDateTime::new(earliest, now.time_zone().clone());
    let mark = next(&earliest, QUARTER)?.timestamp().as_second();
    SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(mark.try_into().ok()?) - lead)
}

/// When the clock shows something else.
pub fn next_minute(now: &ZonedDateTime) -> Option<SystemTime> {
    let second = next(now, 1)?.timestamp().as_second().try_into().ok()?;
    SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(second))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEAD: Duration = Duration::from_secs(7);

    fn at(time: &str) -> ZonedDateTime {
        time.parse().unwrap()
    }

    #[track_caller]
    fn comes(after: &str, minutes: u8, mark: &str) {
        assert_eq!(next(&at(after), minutes), Some(at(mark)));
    }

    #[test]
    fn marks_go_by_the_time_of_the_place() {
        comes(
            "2026-05-04T14:52:53+02[Europe/Berlin]",
            60,
            "2026-05-04T15:00+02[Europe/Berlin]",
        );
        comes(
            "2026-05-04T14:00:00.2+02[Europe/Berlin]",
            15,
            "2026-05-04T14:15+02[Europe/Berlin]",
        );
        // One that is there already is over.
        comes(
            "2026-05-04T14:30+02[Europe/Berlin]",
            30,
            "2026-05-04T15:00+02[Europe/Berlin]",
        );
        comes(
            "2026-05-04T23:50+02[Europe/Berlin]",
            60,
            "2026-05-05T00:00+02[Europe/Berlin]",
        );
        // 45 minutes away from the hours of others.
        comes(
            "2026-05-04T14:52+05:45[Asia/Kathmandu]",
            60,
            "2026-05-04T15:00+05:45[Asia/Kathmandu]",
        );
    }

    #[test]
    fn marks_when_the_clocks_change() {
        // Forward: after 01:59 comes 03:00.
        comes(
            "2026-03-29T01:30+01[Europe/Berlin]",
            60,
            "2026-03-29T03:00+02[Europe/Berlin]",
        );
        // Back: 02:00 comes twice.
        comes(
            "2026-10-25T02:30+02[Europe/Berlin]",
            60,
            "2026-10-25T02:00+01[Europe/Berlin]",
        );
        comes(
            "2026-10-25T02:30+01[Europe/Berlin]",
            60,
            "2026-10-25T03:00+01[Europe/Berlin]",
        );
        // By half an hour: 02:00 is 02:30, which is no full hour.
        comes(
            "2026-10-04T01:40+10:30[Australia/Lord_Howe]",
            60,
            "2026-10-04T03:00+11[Australia/Lord_Howe]",
        );
        comes(
            "2026-10-04T01:40+10:30[Australia/Lord_Howe]",
            30,
            "2026-10-04T02:30+11[Australia/Lord_Howe]",
        );
    }

    #[test]
    fn it_begins_only_at_the_start() {
        let begins = |time: &str, minutes| {
            let now = at(&format!("2026-05-04T{time}+02[Europe/Berlin]"));
            begins(&now, minutes, LEAD).map(|mark| mark.strftime("%H:%M").to_string())
        };
        assert_eq!(begins("14:59:53", 60).as_deref(), Some("15:00"));
        assert_eq!(begins("14:59:53.9", 60).as_deref(), Some("15:00"));
        assert_eq!(begins("14:59:52.9", 60), None);
        // Awake too late.
        assert_eq!(begins("14:59:54.1", 60), None);
        assert_eq!(begins("15:00:00", 60), None);
        assert_eq!(begins("14:44:53", 30), None);
        assert_eq!(begins("14:44:53", 15).as_deref(), Some("14:45"));
        let early = |time: &str, lead| {
            let now = at(&format!("2026-05-04T{time}+02[Europe/Berlin]"));
            super::begins(&now, 60, Duration::from_secs(lead)).is_some()
        };
        assert!(early("14:59:00", 60) && early("14:59:59.5", 1));
        assert!(!early("14:59:53", 60) && !early("14:59:53", 1) && !early("15:00:00", 1));
    }

    #[test]
    fn it_wakes_before_each_quarter() {
        let wake = |time: &str| {
            let now = at(&format!("2026-05-04T{time}+05:45[Asia/Kathmandu]"));
            let then = ZonedDateTime::new(
                Timestamp::try_from(wake(&now, LEAD).unwrap()).unwrap(),
                now.time_zone().clone(),
            );
            then.strftime("%H:%M:%S").to_string()
        };
        assert_eq!(wake("14:40:00"), "14:44:53");
        assert_eq!(wake("14:44:52.9"), "14:44:53");
        // This one has begun.
        assert_eq!(wake("14:44:53"), "14:59:53");
        assert_eq!(wake("14:44:58"), "14:59:53");
    }
}
