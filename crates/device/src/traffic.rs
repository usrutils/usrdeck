// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Counts what goes to a deck.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use usrdeck_core::deck::Traffic;

const SECOND: Duration = Duration::from_secs(1);
/// For the average and the longest time.
const TIMES: usize = 100;

#[derive(Default)]
pub struct Counter {
    traffic: Traffic,
    /// When the pictures of the last second were sent.
    last: VecDeque<Instant>,
    times: VecDeque<Duration>,
}

impl Counter {
    pub fn sent(&mut self, bytes: usize, start: Instant, end: Instant) {
        self.traffic.pictures += 1;
        self.traffic.bytes += bytes as u64;
        self.forget(end);
        self.last.push_back(end);
        if self.times.len() == TIMES {
            self.times.pop_front();
        }
        self.times.push_back(end - start);
    }

    pub fn dropped(&mut self) {
        self.traffic.dropped += 1;
    }

    pub fn failed(&mut self, error: Option<String>) {
        self.traffic.last_error = error;
    }

    pub fn get(&mut self, now: Instant) -> Traffic {
        self.forget(now);
        let ms = |time: Duration| time.as_secs_f32() * 1000.;
        let sum: Duration = self.times.iter().sum();
        Traffic {
            pictures_per_second: self.last.len() as u32,
            average_ms: ms(sum) / self.times.len().max(1) as f32,
            longest_ms: ms(self.times.iter().max().copied().unwrap_or_default()),
            ..self.traffic.clone()
        }
    }

    fn forget(&mut self, now: Instant) {
        let is_old = |sent: &Instant| now.duration_since(*sent) >= SECOND;
        while self.last.front().is_some_and(is_old) {
            self.last.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_the_last_second() {
        let ms = Duration::from_millis;
        let start = Instant::now();
        let mut counter = Counter::default();
        assert_eq!(counter.get(start), Traffic::default());
        for step in 0..20 {
            let at = start + ms(step * 100);
            counter.sent(1000, at, at + ms(if step == 19 { 30 } else { 10 }));
        }
        counter.dropped();
        let traffic = counter.get(start + ms(1950));
        assert_eq!((traffic.pictures, traffic.bytes), (20, 20_000));
        assert_eq!(traffic.pictures_per_second, 10);
        assert!((traffic.average_ms - 11.).abs() < 0.01);
        assert!((traffic.longest_ms - 30.).abs() < 0.01);
        assert_eq!(traffic.dropped, 1);
        assert_eq!(counter.get(start + ms(9000)).pictures_per_second, 0);
    }
}
