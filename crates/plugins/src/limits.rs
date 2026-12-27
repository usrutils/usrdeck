// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! How much a plugin may send, and how long to wait before it starts again.

use std::thread;
use std::time::{Duration, Instant};

/// Bytes in one message.
pub const MESSAGE: usize = 8 * 1024 * 1024;
const MESSAGES: f64 = 500.0;
const BYTES: f64 = 64.0 * 1024.0 * 1024.0;
/// A plugin that ran this long is not one that breaks at the start.
const GOOD: Duration = Duration::from_secs(60);
const PAUSES: [u64; 6] = [1, 2, 5, 15, 60, 300];

/// Slows the reader down. The plugin then waits when it writes, and nothing is lost.
pub struct Pace {
    messages: f64,
    bytes: f64,
    last: Instant,
}

impl Pace {
    pub fn new() -> Self {
        Self {
            messages: MESSAGES,
            bytes: BYTES,
            last: Instant::now(),
        }
    }

    /// How long to wait after a message of this size.
    fn take(&mut self, bytes: usize, now: Instant) -> Duration {
        let passed = now.saturating_duration_since(self.last).as_secs_f64();
        self.last = now;
        self.messages = (self.messages + passed * MESSAGES).min(MESSAGES) - 1.0;
        self.bytes = (self.bytes + passed * BYTES).min(BYTES) - bytes as f64;
        let missing = (-self.messages / MESSAGES).max(-self.bytes / BYTES);
        Duration::from_secs_f64(missing.max(0.0))
    }

    pub fn wait(&mut self, bytes: usize) {
        let pause = self.take(bytes, Instant::now());
        if !pause.is_zero() {
            thread::sleep(pause);
        }
    }
}

#[derive(Default)]
pub struct Pauses {
    crashes: usize,
}

impl Pauses {
    /// The pause after a run of this length.
    pub fn next(&mut self, ran: Duration) -> Duration {
        if ran >= GOOD {
            self.crashes = 0;
        }
        let pause = PAUSES[self.crashes.min(PAUSES.len() - 1)];
        self.crashes += 1;
        Duration::from_secs(pause)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pauses_grow_until_a_plugin_runs_well() {
        let mut pauses = Pauses::default();
        let short = Duration::from_secs(1);
        let all: Vec<u64> = (0..7).map(|_| pauses.next(short).as_secs()).collect();
        assert_eq!(all, [1, 2, 5, 15, 60, 300, 300]);
        assert_eq!(pauses.next(GOOD).as_secs(), 1);
        assert_eq!(pauses.next(short).as_secs(), 2);
    }

    #[test]
    fn a_burst_is_fine_and_a_flood_waits() {
        let mut pace = Pace::new();
        let now = pace.last;
        for _ in 0..500 {
            assert!(pace.take(100, now).is_zero());
        }
        assert!(!pace.take(100, now).is_zero());
        assert!(pace.take(100, now + Duration::from_secs(1)).is_zero());
        assert!(!pace.take(200 * 1024 * 1024, now).is_zero());
    }
}
