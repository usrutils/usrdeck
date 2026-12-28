// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! When the times of routines come, as the clocks here show them.

use std::time::{Duration, SystemTime};

use jiff::{Span, Timestamp, ZonedDateTime};
use usrdeck_core::routine::{When, time_of};

/// What is missed by more, because the computer slept or somebody set the clock, is left out.
const LATE: Duration = Duration::from_secs(30);

/// The first time after this one. None: it is no time.
pub fn next(after: &ZonedDateTime, when: &When) -> Option<ZonedDateTime> {
    match when {
        When::Time { at, days } => {
            let (hour, minute) = time_of(at)?;
            // The same day a week later, when it is over today.
            (0..=7).find_map(|day| {
                let date = after.date().checked_add(Span::new().days(day)).ok()?;
                let number = date.weekday().to_monday_one_offset() as u8;
                if !days.is_empty() && !days.contains(&number) {
                    return None;
                }
                let time = date.at(hour, minute, 0, 0);
                let time = time.to_zoned_datetime(after.time_zone().clone()).ok()?;
                (time > *after).then_some(time)
            })
        }
        When::Every { minutes } => {
            let midnight = after.start_of_day().ok()?;
            let second = |time: &ZonedDateTime| time.timestamp().as_second();
            let step = i64::from(*minutes).max(1) * 60;
            let passed = (second(after) - second(&midnight)) / step;
            let next = second(&midnight) + (passed + 1) * step;
            let next = Timestamp::from_second(next).ok()?;
            let next = ZonedDateTime::new(next, after.time_zone().clone());
            // It starts anew each day.
            let tomorrow = after.date().tomorrow().ok()?.at(0, 0, 0, 0);
            let tomorrow = tomorrow.to_zoned_datetime(after.time_zone().clone()).ok()?;
            Some(next.min(tomorrow))
        }
        _ => None,
    }
}

/// From when on times still count, if somebody looked at `checked` for the last time.
fn since(checked: Timestamp, clock: &ZonedDateTime) -> ZonedDateTime {
    let now = clock.timestamp();
    let earliest = now.checked_sub(LATE).unwrap_or(now);
    ZonedDateTime::new(checked.max(earliest), clock.time_zone().clone())
}

/// Whether it has come since `checked`, the last time that somebody looked.
pub fn is_due(checked: Timestamp, clock: &ZonedDateTime, when: &When) -> bool {
    next(&since(checked, clock), when).is_some_and(|time| time <= *clock)
}

/// The time to wait for. It is over already when it came after somebody looked, so that a slow
/// computer misses none.
pub fn next_unseen(
    checked: Timestamp,
    clock: &ZonedDateTime,
    when: &When,
) -> Option<ZonedDateTime> {
    // Somebody may have set the clock back.
    let checked = checked.min(clock.timestamp());
    next(&since(checked, clock), when)
}

pub fn for_alarm(time: &ZonedDateTime) -> Option<SystemTime> {
    let second = time.timestamp().as_second().try_into().ok()?;
    SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(second))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(time: &str) -> ZonedDateTime {
        format!("{time}[Europe/Berlin]").parse().unwrap()
    }

    fn time(at: &str, days: &[u8]) -> When {
        When::Time {
            at: at.into(),
            days: days.into(),
        }
    }

    #[track_caller]
    fn comes(after: &str, when: &When, wanted: &str) {
        assert_eq!(next(&at(after), when), Some(at(wanted)));
    }

    #[test]
    fn times_come_on_their_days() {
        // A Monday.
        comes("2026-05-04T06:00", &time("07:30", &[]), "2026-05-04T07:30");
        comes("2026-05-04T07:30", &time("07:30", &[]), "2026-05-05T07:30");
        comes("2026-05-04T06:00", &time("07:30", &[1]), "2026-05-04T07:30");
        comes("2026-05-04T08:00", &time("07:30", &[1]), "2026-05-11T07:30");
        comes(
            "2026-05-04T08:00",
            &time("0:05", &[6, 7]),
            "2026-05-09T00:05",
        );
        assert_eq!(next(&at("2026-05-04T08:00"), &time("25:00", &[])), None);
        assert_eq!(next(&at("2026-05-04T08:00"), &When::Start), None);
    }

    #[test]
    fn steps_count_from_midnight() {
        let every = |minutes| When::Every { minutes };
        comes("2026-05-04T07:31:10", &every(15), "2026-05-04T07:45");
        comes("2026-05-04T07:45", &every(15), "2026-05-04T08:00");
        comes("2026-05-04T23:50", &every(50), "2026-05-05T00:00");
        comes("2026-05-04T00:00", &every(1440), "2026-05-05T00:00");
    }

    #[test]
    fn the_change_of_the_clocks_loses_nothing() {
        // 02:30 does not exist on this day.
        comes("2026-03-29T01:00", &time("02:30", &[]), "2026-03-29T03:30");
        // 02:30 comes twice, but counts once.
        let when = time("02:30", &[]);
        comes("2026-10-25T01:00", &when, "2026-10-25T02:30+02:00");
        comes("2026-10-25T02:30+02:00", &when, "2026-10-26T02:30");
        let every = When::Every { minutes: 30 };
        comes("2026-10-25T02:30+02:00", &every, "2026-10-25T02:00+01:00");
    }

    #[test]
    fn a_time_that_comes_while_the_daemon_works_is_not_lost() {
        let when = time("07:30", &[]);
        let wait = |checked: &str, clock: &str| {
            next_unseen(at(checked).timestamp(), &at(clock), &when).unwrap()
        };
        let mark = at("2026-05-04T07:30");
        assert_eq!(wait("2026-05-04T07:29:59.9", "2026-05-04T07:30:00.2"), mark);
        assert_eq!(wait("2026-05-04T07:00", "2026-05-04T07:20"), mark);
        // Seen, too long ago, and with a clock that was set back.
        let tomorrow = at("2026-05-05T07:30");
        assert_eq!(wait("2026-05-04T07:30", "2026-05-04T07:30:00.2"), tomorrow);
        assert_eq!(wait("2026-05-04T07:00", "2026-05-04T07:31"), tomorrow);
        assert_eq!(wait("2026-05-04T09:00", "2026-05-04T07:00"), mark);
    }

    #[test]
    fn missed_times_are_left_out() {
        let when = time("07:30", &[]);
        let due = |checked: &str, clock: &str| is_due(at(checked).timestamp(), &at(clock), &when);
        assert!(due("2026-05-04T07:29", "2026-05-04T07:30"));
        assert!(due("2026-05-04T07:29", "2026-05-04T07:30:20"));
        // Once only.
        assert!(!due("2026-05-04T07:30", "2026-05-04T07:30:20"));
        // The computer slept, or the clock was set forward and back.
        assert!(!due("2026-05-04T01:00", "2026-05-04T09:00"));
        assert!(due("2026-05-04T01:00", "2026-05-04T07:30:05"));
        assert!(!due("2026-05-04T09:00", "2026-05-04T07:30:05"));
    }
}
