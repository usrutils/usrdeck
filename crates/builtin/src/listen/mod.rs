// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Listens to what the computer plays, for the equalizer. It never opens a microphone, and it
//! changes nothing about other streams. The sound only becomes a few heights in memory, nothing
//! of it is saved, sent or logged. Without anybody who shows it, or while nothing plays, there
//! is no recording.

use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod system;

use crate::audio::lock;
use crate::spectrum::{Bands, Spectrum};
use crate::worker::spawn;
use system::Stop;

/// Quieter than this is silence.
const SILENCE: f32 = 0.000_1;
/// A stream that sends nothing for this long is quiet.
const LATE: Duration = Duration::from_millis(150);
/// Several items that draw at the same time share one calculation.
const SHARED: Duration = Duration::from_millis(12);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// Everything that goes to the default output.
    Output,
    /// Only one app, by its name or the name of its program.
    App(String),
}

type Wake = Box<dyn Fn() + Send>;

struct State {
    stop: Option<Stop>,
    stopped: bool,
    spectrum: Spectrum,
    /// When the bars were calculated.
    stepped: Instant,
    /// When something was heard.
    heard: Option<Instant>,
    /// Nobody draws, until something is heard.
    rests: bool,
    wakes: Vec<(u64, Wake)>,
    last: u64,
}

struct Handle(Arc<Mutex<State>>);

impl Drop for Handle {
    fn drop(&mut self) {
        let mut state = lock(&self.0);
        state.stopped = true;
        if let Some(stop) = state.stop.take() {
            stop.end();
        }
    }
}

/// Everybody who listens to the same source shares one recording. It ends with the last `Ear`.
pub struct Ear {
    handle: Arc<Handle>,
    number: u64,
}

impl Drop for Ear {
    fn drop(&mut self) {
        let mut state = lock(&self.handle.0);
        state.wakes.retain(|(number, _)| *number != self.number);
    }
}

static HANDLES: Mutex<Vec<(Source, Weak<Handle>)>> = Mutex::new(Vec::new());

/// `wake` is called when it gets loud after `bands` returned None.
pub fn start(source: &Source, wake: impl Fn() + Send + 'static) -> Ear {
    let mut handles = lock(&HANDLES);
    handles.retain(|(_, handle)| handle.strong_count() > 0);
    let known = handles.iter().find(|(known, _)| known == source);
    let handle = known.and_then(|(_, handle)| handle.upgrade());
    let handle = handle.unwrap_or_else(|| {
        let handle = Arc::new(start_with(source.clone(), system::run));
        handles.push((source.clone(), Arc::downgrade(&handle)));
        handle
    });
    Ear::new(handle, wake)
}

fn start_with(source: Source, run: impl FnOnce(&Source, &Mutex<State>) + Send + 'static) -> Handle {
    let state = Arc::new(Mutex::new(State {
        stop: None,
        stopped: false,
        spectrum: Spectrum::new(48_000),
        stepped: Instant::now(),
        heard: None,
        rests: true,
        wakes: Vec::new(),
        last: 0,
    }));
    let handle = Handle(state.clone());
    spawn("ear", move || run(&source, &state));
    handle
}

impl Ear {
    fn new(handle: Arc<Handle>, wake: impl Fn() + Send + 'static) -> Self {
        let mut state = lock(&handle.0);
        state.last += 1;
        let number = state.last;
        state.wakes.push((number, Box::new(wake)));
        // The others draw already, and this one starts by itself.
        drop(state);
        Self { handle, number }
    }

    /// The heights of the bars, from 0 to 1. None when it is quiet and all are down.
    pub fn bands(&self, now: Instant) -> Option<Bands> {
        let mut state = lock(&self.handle.0);
        let passed = now.saturating_duration_since(state.stepped);
        if passed >= SHARED {
            let heard = state.heard;
            let is_loud = heard.is_some_and(|heard| now.saturating_duration_since(heard) < LATE);
            state.spectrum.step(passed, is_loud);
            state.stepped = now;
            state.rests = !is_loud && state.spectrum.bands.iter().all(|band| *band <= 0.0);
        }
        (!state.rests).then_some(state.spectrum.bands)
    }
}

fn hear(state: &Mutex<State>, samples: impl Iterator<Item = f32> + Clone) {
    let mut state = lock(state);
    state.spectrum.push(samples.clone());
    let mut samples = samples;
    if !samples.any(|sample| sample.abs() > SILENCE) {
        return;
    }
    let now = Instant::now();
    state.heard = Some(now);
    if state.rests {
        state.rests = false;
        // Not the whole time of the silence.
        state.stepped = now;
        state.wakes.iter().for_each(|(_, wake)| wake());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn sound_wakes_those_who_show_it() {
        let handle = Arc::new(start_with(Source::Output, |_, _| {}));
        let (sender, inbox) = channel();
        let ear = Ear::new(handle.clone(), move || {
            let _ = sender.send(());
        });
        assert_eq!(ear.bands(Instant::now()), None);
        let loud = (0..4096).map(|at| (at as f32 * 0.1).sin() * 0.5);
        hear(&handle.0, [0.0; 100].into_iter());
        assert!(inbox.try_recv().is_err());
        hear(&handle.0, loud.clone());
        hear(&handle.0, loud.clone());
        assert_eq!(inbox.try_iter().count(), 1);
        let now = Instant::now();
        let bands = ear.bands(now + Duration::from_millis(40)).unwrap();
        assert!(bands.iter().any(|band| *band > 0.5));
        // Without more sound they fall, and then it rests until the next sound.
        let mut frames = 1;
        while ear
            .bands(now + Duration::from_millis(40 * frames))
            .is_some()
        {
            frames += 1;
            assert!(frames < 40);
        }
        hear(&handle.0, loud.clone());
        assert_eq!(inbox.try_iter().count(), 1);
        drop(ear);
        assert!(lock(&handle.0).wakes.is_empty());
    }

    /// With real sound: `USRDECK_EAR=pw-play cargo test hears_an_app -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a program that plays something"]
    fn hears_an_app() {
        let app = std::env::var("USRDECK_EAR").unwrap_or_default();
        let source = if app.is_empty() {
            Source::Output
        } else {
            Source::App(app)
        };
        let ear = start(&source, || {});
        let mut most = 0.0;
        let mut loud = 0;
        for _ in 0..75 {
            std::thread::sleep(Duration::from_millis(40));
            if let Some(bands) = ear.bands(Instant::now()) {
                loud += 1;
                most = bands.iter().copied().fold(most, f32::max);
                if loud == 20 {
                    println!("{:.1?}", bands);
                }
            }
        }
        println!("{loud} of 75 pictures with sound, highest {most:.2}");
        drop(ear);
        std::thread::sleep(Duration::from_millis(300));
    }
}
