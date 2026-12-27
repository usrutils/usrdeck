// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Whether the processor has so much to do that the deck should get fewer pictures.

use std::fs;
use std::time::{Duration, Instant};

/// How often to look.
const STEP: Duration = Duration::from_secs(1);
/// So long it has to be above the limit.
const RISE: Duration = Duration::from_secs(3);
/// So long it has to be well below.
const FALL: Duration = Duration::from_secs(5);
/// Well below, in percent. Without it the rate would jump at the limit.
const GAP: u8 = 10;

/// Looks only while somebody wants to know.
#[derive(Default)]
pub struct Busy {
    next: Option<Instant>,
    last: Option<Times>,
    level: Level,
}

/// Since the start of the computer, in some unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Times {
    all: u64,
    idle: u64,
}

impl Busy {
    pub fn due(&self) -> Option<Instant> {
        self.next
    }

    /// Off forgets everything, and nothing is slow any more.
    pub fn turn(&mut self, is_on: bool, now: Instant) {
        if is_on != self.next.is_some() {
            *self = Self {
                next: is_on.then_some(now),
                ..Self::default()
            };
        }
    }

    pub fn is_slow(&self) -> bool {
        self.level.is_slow
    }

    /// In percent.
    pub fn percent(&self) -> Option<u8> {
        self.level.percent
    }

    pub fn look(&mut self, limit: u8, now: Instant) {
        if self.next.is_none_or(|next| now < next) {
            return;
        }
        self.next = Some(now + STEP);
        let new = fs::read_to_string("/proc/stat")
            .ok()
            .and_then(|text| Times::read(&text));
        if let (Some(old), Some(new)) = (self.last, new)
            && let Some(percent) = new.percent_since(old)
        {
            self.level.add(percent, limit, now);
        }
        self.last = new;
    }
}

impl Times {
    fn read(stat: &str) -> Option<Self> {
        let line = stat.lines().next()?.strip_prefix("cpu ")?;
        // Guests are counted in the first two already.
        let times = line.split_whitespace().take(8);
        let times: Vec<u64> = times.map(|time| time.parse().ok()).collect::<Option<_>>()?;
        Some(Self {
            all: times.iter().sum(),
            // Waiting for a disk is not work.
            idle: times.get(3)? + times.get(4)?,
        })
    }

    fn percent_since(self, old: Self) -> Option<u8> {
        let all = self.all.checked_sub(old.all).filter(|all| *all > 0)?;
        // The time for waiting can go backwards a little.
        let idle = self.idle.saturating_sub(old.idle).min(all);
        Some(((all - idle) * 100 / all) as u8)
    }
}

#[derive(Default)]
struct Level {
    percent: Option<u8>,
    is_slow: bool,
    /// Since when it is on the other side.
    since: Option<Instant>,
}

impl Level {
    fn add(&mut self, percent: u8, limit: u8, now: Instant) {
        self.percent = Some(percent);
        let (is_over, wait) = if self.is_slow {
            (percent < limit.saturating_sub(GAP), FALL)
        } else {
            (percent > limit, RISE)
        };
        if !is_over {
            self.since = None;
            return;
        }
        let since = *self.since.get_or_insert(now);
        if now.saturating_duration_since(since) >= wait {
            self.is_slow = !self.is_slow;
            self.since = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One second for each value. Where it changed.
    fn changes(values: &[u8]) -> Vec<usize> {
        let start = Instant::now();
        let mut level = Level::default();
        let mut changes = Vec::new();
        for (second, percent) in values.iter().enumerate() {
            let was_slow = level.is_slow;
            level.add(*percent, 80, start + STEP * second as u32);
            if level.is_slow != was_slow {
                changes.push(second);
            }
        }
        changes
    }

    #[test]
    fn slow_after_three_seconds_and_back_after_five() {
        let mut load = vec![95; 5];
        load.extend([60; 10]);
        assert_eq!(changes(&load), [3, 10]);
    }

    #[test]
    fn short_peaks_and_values_near_the_limit_change_nothing() {
        assert!(changes(&[95, 95, 95, 40, 95, 95, 95, 80, 95]).is_empty());
        // Slow, and then never far enough below.
        let mut load = vec![95; 4];
        load.extend([75; 20]);
        load.extend([60, 60, 60, 60, 60, 72, 60]);
        assert_eq!(changes(&load), [3]);
    }

    #[test]
    fn reads_the_first_line() {
        let read = |text| Times::read(text).unwrap();
        let old = read("cpu  100 0 100 700 100 0 0 0 50 0\ncpu0 1 2 3");
        let new = read("cpu  180 0 100 710 110 0 0 0 90 0\n");
        assert_eq!((old.all, old.idle), (1000, 800));
        assert_eq!(new.percent_since(old), Some(80));
        assert_eq!(old.percent_since(old), None);
        assert_eq!(old.percent_since(new), None);
        assert_eq!(Times::read("cpu  1 2"), None);
        assert_eq!(Times::read(""), None);
    }

    #[test]
    fn looks_only_while_it_is_on() {
        let now = Instant::now();
        let mut busy = Busy::default();
        busy.look(80, now);
        assert_eq!((busy.due(), busy.last), (None, None));
        busy.turn(true, now);
        busy.look(80, now);
        assert!(busy.last.is_some() && busy.due() == Some(now + STEP));
        busy.turn(false, now);
        assert_eq!((busy.due(), busy.last), (None, None));
    }
}
