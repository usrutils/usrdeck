// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! One sound that plays: a file, cut and faded as the settings say. It is read while it plays.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use usrdeck_soundboard::stream::{self, Stream};

use super::settings::Play;
use crate::alarms::play::{self, How, Sound};
use crate::worker::spawn;

/// Without these, starting and stopping would click.
const RISE: f64 = 0.003;
const FALL: f64 = 0.02;

/// Between the one who holds a sound and the thread that plays it.
#[derive(Default)]
pub struct Control {
    stopped: AtomicBool,
    /// An `f32`.
    gain: AtomicU32,
    /// Milliseconds since the start of this round.
    passed: AtomicU64,
    /// Of one round. 0: nobody knows.
    whole: AtomicU64,
}

impl Control {
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
    }

    #[cfg(test)]
    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    pub fn set_gain(&self, gain: f32) {
        self.gain.store(gain.to_bits(), Ordering::Relaxed);
    }

    fn gain(&self) -> f32 {
        f32::from_bits(self.gain.load(Ordering::Relaxed))
    }

    pub fn passed(&self) -> Duration {
        Duration::from_millis(self.passed.load(Ordering::Relaxed))
    }

    pub fn whole(&self) -> Option<Duration> {
        let whole = self.whole.load(Ordering::Relaxed);
        (whole > 0).then(|| Duration::from_millis(whole))
    }
}

/// Stops when this is dropped.
pub struct Playing(pub Arc<Control>);

impl Drop for Playing {
    fn drop(&mut self) {
        self.0.stop();
    }
}

/// Takes no time, the rest happens on a thread. `done` is called when it is over.
pub fn start(
    play: Play,
    gain: f32,
    done: impl FnOnce(Result<(), String>) + Send + 'static,
) -> Playing {
    let control = Arc::new(Control::default());
    control.set_gain(gain);
    let shared = control.clone();
    let end = End(Some(done), Err("This sound cannot be played".into()));
    spawn("soundboard", move || {
        let mut end = end;
        end.1 = run(&play, &shared);
    });
    Playing(control)
}

/// Tells how it went when it is dropped, also when a broken file makes the decoder fail in a way
/// that nobody expected.
struct End<F: FnOnce(Result<(), String>)>(Option<F>, Result<(), String>);

impl<F: FnOnce(Result<(), String>)> Drop for End<F> {
    fn drop(&mut self) {
        if let Some(done) = self.0.take() {
            done(std::mem::replace(&mut self.1, Ok(())));
        }
    }
}

fn run(play: &Play, control: &Control) -> Result<(), String> {
    let stream = stream::open(&play.file)?;
    let mut cut = Cut::new(stream, play, control)?;
    let how = How {
        name: c"Soundboard",
        is_alarm: false,
        device: Some(play.output.as_str()).filter(|output| !output.is_empty()),
        longest: Duration::MAX,
        stops: Duration::from_secs_f64(play.fade_out.max(FALL) + 0.4),
    };
    play::play(&mut cut, &how, &control.stopped)?;
    match cut.problem {
        Some(problem) => Err(problem),
        None => Ok(()),
    }
}

/// The part of a file that is heard.
struct Cut<'a> {
    stream: Stream,
    play: &'a Play,
    control: &'a Control,
    channels: usize,
    /// Read and not played yet, from `at`.
    samples: Vec<i16>,
    at: usize,
    /// Frames of this round.
    passed: u64,
    /// Frames of a round, if somebody knows.
    end: Option<u64>,
    rise: u64,
    fall: u64,
    is_first_round: bool,
    /// Frames since somebody stopped it.
    stops: Option<u64>,
    gain: f32,
    is_over: bool,
    problem: Option<String>,
}

impl<'a> Cut<'a> {
    fn new(mut stream: Stream, play: &'a Play, control: &'a Control) -> Result<Self, String> {
        if play.start > 0.0 {
            stream.seek(play.start)?;
        }
        let rate = f64::from(stream.rate());
        let last = match (play.end, stream.seconds()) {
            (Some(end), Some(all)) => Some(end.min(all)),
            (end, all) => end.or(all),
        };
        let length = last.map(|last| last - play.start);
        if length.is_some_and(|length| length <= 0.0) {
            return Err("The start of this sound is behind its end".into());
        }
        let millis = length.map_or(0, |length| (length * 1000.0) as u64);
        control.whole.store(millis, Ordering::Relaxed);
        let frames = |seconds: f64| ((seconds * rate) as u64).max(1);
        Ok(Self {
            channels: stream.channels().into(),
            play,
            control,
            samples: Vec::new(),
            at: 0,
            passed: 0,
            end: length.map(frames),
            rise: frames(play.fade_in.max(RISE)),
            fall: frames(play.fade_out.max(FALL)),
            is_first_round: true,
            stops: None,
            gain: control.gain(),
            is_over: false,
            problem: None,
            stream,
        })
    }

    /// Whether there is another frame. Starts the next round of a loop.
    fn has_more(&mut self) -> bool {
        loop {
            let is_cut = self.end.is_some_and(|end| self.passed >= end);
            if !is_cut && self.at < self.samples.len() {
                return true;
            }
            if !is_cut {
                self.samples.clear();
                self.at = 0;
                match self.stream.read(&mut self.samples) {
                    Ok(true) => continue,
                    Ok(false) => {}
                    Err(problem) => {
                        self.problem = Some(problem);
                        return false;
                    }
                }
            }
            // A round without a sound would never end.
            if !self.play.loops || self.passed == 0 {
                return false;
            }
            if let Err(problem) = self.stream.seek(self.play.start) {
                self.problem = Some(problem);
                return false;
            }
            self.samples.clear();
            self.at = 0;
            self.passed = 0;
            self.is_first_round = false;
        }
    }

    /// Of the fades, from 0 to 1.
    fn fade(&self) -> f32 {
        let part = |frames: u64, of: u64| (frames as f32 / of as f32).min(1.0);
        let mut gain = 1.0;
        if self.is_first_round {
            gain *= part(self.passed, self.rise);
        }
        if let Some(end) = self.end.filter(|_| !self.play.loops) {
            // A fade that is longer than the sound starts with it.
            gain *= part(end.saturating_sub(self.passed), self.fall.min(end));
        }
        if let Some(stops) = self.stops {
            gain *= 1.0 - part(stops, self.fall);
        }
        gain
    }
}

impl Sound for Cut<'_> {
    fn rate(&self) -> u32 {
        self.stream.rate()
    }

    fn channels(&self) -> u8 {
        self.stream.channels()
    }

    fn next(&mut self, most: u64) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(most as usize * self.channels * 2);
        // A new volume comes within one part, so it does not crackle.
        let step = (self.control.gain() - self.gain) / most.max(1) as f32;
        for _ in 0..most {
            let is_faded = self.stops.is_some_and(|stops| stops >= self.fall);
            if self.is_over || is_faded || !self.has_more() {
                self.is_over = true;
                break;
            }
            self.gain += step;
            let gain = self.gain * self.fade();
            for sample in &self.samples[self.at..self.at + self.channels] {
                // `as` stops at the ends.
                let sample = (f32::from(*sample) * gain).round() as i16;
                bytes.extend(sample.to_le_bytes());
            }
            self.at += self.channels;
            self.passed += 1;
            if let Some(stops) = &mut self.stops {
                *stops += 1;
            }
        }
        let passed = self.passed * 1000 / u64::from(self.stream.rate());
        self.control.passed.store(passed, Ordering::Relaxed);
        bytes
    }

    fn stop(&mut self) {
        self.stops.get_or_insert(0);
    }

    fn is_over(&self) -> bool {
        self.is_over
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn wav(path: &Path, frames: u32) {
        let size = frames * 2;
        let mut bytes = b"RIFF".to_vec();
        bytes.extend((36 + size).to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16u32.to_le_bytes());
        bytes.extend([1, 0, 1, 0]);
        bytes.extend(8000u32.to_le_bytes());
        bytes.extend(16_000u32.to_le_bytes());
        bytes.extend([2, 0, 16, 0]);
        bytes.extend(b"data");
        bytes.extend(size.to_le_bytes());
        bytes.extend((0..frames).flat_map(|_| 10_000i16.to_le_bytes()));
        std::fs::write(path, bytes).unwrap();
    }

    fn all(cut: &mut Cut, most: usize) -> Vec<i16> {
        let mut heard = Vec::new();
        while !cut.is_over() && heard.len() < most {
            let bytes = cut.next(100);
            let samples = bytes.as_chunks().0.iter();
            heard.extend(samples.map(|two| i16::from_le_bytes(*two)));
        }
        heard
    }

    /// 2 seconds with 8000 frames each.
    fn play(change: impl FnOnce(&mut Play)) -> (tempfile::TempDir, Play) {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a.wav");
        wav(&file, 16_000);
        let mut play = Play {
            file,
            ..Play::default()
        };
        change(&mut play);
        (folder, play)
    }

    fn control() -> Control {
        let control = Control::default();
        control.set_gain(1.0);
        control
    }

    #[test]
    fn a_part_is_cut_out_and_faded() {
        let (_folder, play) = play(|play| {
            play.start = 0.5;
            play.end = Some(1.5);
            play.fade_in = 0.25;
            play.fade_out = 0.25;
        });
        let control = control();
        let mut cut = Cut::new(stream::open(&play.file).unwrap(), &play, &control).unwrap();
        let heard = all(&mut cut, usize::MAX);
        assert_eq!(heard.len(), 8000);
        assert_eq!((heard[0], heard[1000], heard[4000]), (0, 5000, 10_000));
        assert_eq!(heard[7000], 5000);
        assert!(heard[7999] < 10);
        assert_eq!(control.whole(), Some(Duration::from_secs(1)));
        assert_eq!(control.passed(), Duration::from_secs(1));
    }

    #[test]
    fn a_loop_has_no_fades_in_the_middle_and_stops_softly() {
        let (_folder, play) = play(|play| {
            play.loops = true;
            play.end = Some(0.1);
            play.fade_out = 0.05;
        });
        let control = control();
        let mut cut = Cut::new(stream::open(&play.file).unwrap(), &play, &control).unwrap();
        let heard = all(&mut cut, 4000);
        assert_eq!(heard.len(), 4000);
        assert!(heard[100..].iter().all(|sample| *sample == 10_000));
        cut.stop();
        let rest = all(&mut cut, usize::MAX);
        assert_eq!(rest.len(), 400);
        assert!(rest.is_sorted_by(|one, next| one >= next) && rest[399] < 50);
    }

    #[test]
    fn a_louder_volume_does_not_jump() {
        let (_folder, play) = play(|_| {});
        let control = control();
        control.set_gain(0.0);
        let mut cut = Cut::new(stream::open(&play.file).unwrap(), &play, &control).unwrap();
        cut.next(1000);
        control.set_gain(1.0);
        let bytes = cut.next(1000);
        let samples: Vec<i16> = bytes
            .as_chunks()
            .0
            .iter()
            .map(|two| i16::from_le_bytes(*two))
            .collect();
        assert!(samples.is_sorted() && samples[0] < 100 && samples[999] > 9900);
    }

    #[test]
    fn a_start_behind_the_end_is_an_error() {
        let (_folder, play) = play(|play| {
            play.start = 1.0;
            play.end = Some(0.5);
        });
        let control = control();
        assert!(Cut::new(stream::open(&play.file).unwrap(), &play, &control).is_err());
    }
}
