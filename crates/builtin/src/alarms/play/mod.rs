// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Gives samples to the sound device.

use std::time::Duration;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod system;

use super::Plan;
use super::decode::Samples;
pub use system::play;

/// Without these, starting and stopping would click.
const RISE: Duration = Duration::from_millis(3);
const FALL: Duration = Duration::from_millis(20);
/// After the last sample, the server may need this long to play what it has.
const FAREWELL: Duration = Duration::from_secs(2);
/// The same for a sound that somebody has stopped.
const STOPS: Duration = Duration::from_millis(400);

/// Where it is in the sound.
struct Reader<'a> {
    samples: &'a Samples,
    plan: &'a Plan,
    /// Frames that were read.
    passed: u64,
    /// The first frame that is not played any more, once it is known.
    end: u64,
    /// The first frame that gets quieter.
    falls: u64,
}

impl<'a> Reader<'a> {
    fn new(samples: &'a Samples, plan: &'a Plan) -> Self {
        let mut new = Self {
            samples,
            plan,
            passed: 0,
            end: u64::MAX,
            falls: u64::MAX,
        };
        let longest = new.frames(plan.longest);
        new.end = match plan.loops {
            true => longest,
            false => longest.min(new.length()),
        };
        if new.end == longest {
            new.falls = longest.saturating_sub(new.frames(FALL));
        }
        new
    }

    fn length(&self) -> u64 {
        (self.samples.list.len() / usize::from(self.samples.channels)) as u64
    }

    fn frames(&self, time: Duration) -> u64 {
        (time.as_secs_f64() * f64::from(self.samples.rate)) as u64
    }

    /// Fades out from here.
    fn stop(&mut self) {
        self.falls = self.falls.min(self.passed);
        self.end = self.end.min(self.falls + self.frames(FALL));
    }

    fn is_over(&self) -> bool {
        self.passed >= self.end
    }

    /// The next frames as bytes. Fewer than asked for at the end.
    fn next(&mut self, most: u64) -> Vec<u8> {
        let channels = usize::from(self.samples.channels);
        let count = most.min(self.end.saturating_sub(self.passed));
        let (rise, fall) = (self.frames(RISE).max(1), self.frames(FALL).max(1));
        let mut bytes = Vec::with_capacity(count as usize * channels * 2);
        for frame in self.passed..self.passed + count {
            let start = (frame as f32 / rise as f32).min(1.0);
            let past = frame.saturating_sub(self.falls) as f32 / fall as f32;
            let gain = self.plan.gain * start * (1.0 - past).max(0.0);
            let place = (frame % self.length()) as usize * channels;
            for sample in &self.samples.list[place..place + channels] {
                let sample = (f32::from(*sample) * gain).round() as i16;
                bytes.extend(sample.to_le_bytes());
            }
        }
        self.passed += count;
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn samples(count: usize, channels: u8) -> Samples {
        Samples {
            list: vec![10_000; count * usize::from(channels)],
            rate: 48_000,
            channels,
        }
    }

    pub fn plan(loops: bool) -> Plan {
        Plan {
            gain: 0.5,
            loops,
            longest: Duration::from_secs(600),
        }
    }

    #[test]
    fn nobody_has_to_hear_a_loop_forever() {
        let samples = samples(1000, 1);
        let plan = plan(true);
        let mut reader = Reader::new(&samples, &plan);
        let mut frames = 0;
        while !reader.is_over() {
            frames += reader.next(480_000).len() as u64 / 2;
        }
        assert_eq!(frames, 600 * 48_000);
    }
}
