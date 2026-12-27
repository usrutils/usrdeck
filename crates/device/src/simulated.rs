// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A deck in memory, a Stream Deck + if nothing else is chosen.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use image::{RgbaImage, imageops};
use usrdeck_core::ipc::Input;
use usrdeck_core::model::DeckInfo;

use crate::{Deck, Listener, Signal, Source};

/// Clones are the same deck, so a test can keep one and look at what arrived.
#[derive(Clone)]
pub struct Simulated(Arc<Mutex<State>>);

impl Default for Simulated {
    fn default() -> Self {
        Self::new(info())
    }
}

struct State {
    info: DeckInfo,
    /// How long a picture takes.
    pause: Duration,
    is_unplugged: bool,
    problem: Option<String>,
    listener: Option<Listener>,
    changed: Option<Box<dyn Fn() + Send>>,
    keys: BTreeMap<u8, RgbaImage>,
    strip: RgbaImage,
    brightness: u8,
    sent: Vec<Sent>,
}

/// What was sent to the deck.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sent {
    Key(u8),
    Strip { x: u32, width: u32 },
    Brightness(u8),
    Reset,
}

pub fn info() -> DeckInfo {
    DeckInfo {
        id: "simulated".into(),
        name: "Simulated Stream Deck +".into(),
        columns: 4,
        rows: 2,
        key_size: 120,
        dials: 4,
        touch_keys: 0,
        strip: Some((800, 100)),
        simulated: true,
    }
}

fn blank(info: &DeckInfo) -> RgbaImage {
    let (width, height) = info.strip.unwrap_or_default();
    RgbaImage::new(width, height)
}

impl Simulated {
    pub fn new(info: DeckInfo) -> Self {
        Self(Arc::new(Mutex::new(State {
            strip: blank(&info),
            info,
            pause: Duration::ZERO,
            is_unplugged: false,
            problem: None,
            listener: None,
            changed: None,
            keys: BTreeMap::new(),
            brightness: 0,
            sent: Vec::new(),
        })))
    }

    /// Makes it as slow as a real one.
    pub fn set_pause(&self, pause: Duration) {
        self.state().pause = pause;
    }

    pub fn info() -> DeckInfo {
        info()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn key(&self, key: u8) -> Option<RgbaImage> {
        self.state().keys.get(&key).cloned()
    }

    pub fn strip(&self) -> RgbaImage {
        self.state().strip.clone()
    }

    pub fn brightness(&self) -> u8 {
        self.state().brightness
    }

    /// What was sent since the last call.
    pub fn take_sent(&self) -> Vec<Sent> {
        std::mem::take(&mut self.state().sent)
    }

    pub fn input(&self, input: Input) {
        self.signal(Signal::Input(input));
    }

    pub fn unplug(&self) {
        self.state().is_unplugged = true;
        self.signal(Signal::Lost);
    }

    pub fn plug_in(&self) {
        self.state().is_unplugged = false;
        if let Some(changed) = &self.state().changed {
            changed();
        }
    }

    /// Makes the next tries to open it fail, as if another program had it.
    pub fn set_problem(&self, problem: Option<&str>) {
        self.state().problem = problem.map(Into::into);
    }

    fn signal(&self, signal: Signal) {
        let listener = self.state().listener.clone();
        if let Some(listener) = listener {
            listener(signal);
        }
    }

    fn send(&self, sent: Sent) -> Result<MutexGuard<'_, State>, String> {
        let pause = self.state().pause;
        if !pause.is_zero() {
            thread::sleep(pause);
        }
        let mut state = self.state();
        if state.is_unplugged {
            return Err("the deck was unplugged".into());
        }
        state.sent.push(sent);
        // Nobody may ever look.
        if state.sent.len() > 1000 {
            state.sent.drain(..500);
        }
        Ok(state)
    }
}

impl Source for Simulated {
    fn open(&mut self, listener: Listener) -> Result<Option<Box<dyn Deck>>, String> {
        let mut state = self.state();
        if let Some(problem) = &state.problem {
            return Err(problem.clone());
        }
        if state.is_unplugged {
            return Ok(None);
        }
        state.listener = Some(listener);
        state.keys.clear();
        state.strip = blank(&state.info);
        let info = state.info.clone();
        drop(state);
        Ok(Some(Box::new(SimulatedDeck {
            deck: self.clone(),
            info,
        })))
    }

    fn watch(&mut self, changed: Box<dyn Fn() + Send>) {
        self.state().changed = Some(changed);
    }
}

struct SimulatedDeck {
    deck: Simulated,
    info: DeckInfo,
}

impl Deck for SimulatedDeck {
    fn info(&self) -> &DeckInfo {
        &self.info
    }

    fn set_key(&mut self, key: u8, picture: &RgbaImage) -> Result<(), String> {
        let mut state = self.deck.send(Sent::Key(key))?;
        state.keys.insert(key, picture.clone());
        Ok(())
    }

    fn set_strip(&mut self, x: u32, picture: &RgbaImage) -> Result<(), String> {
        let width = picture.width();
        let mut state = self.deck.send(Sent::Strip { x, width })?;
        imageops::replace(&mut state.strip, picture, x.into(), 0);
        Ok(())
    }

    fn set_brightness(&mut self, percent: u8) -> Result<(), String> {
        self.deck.send(Sent::Brightness(percent))?.brightness = percent;
        Ok(())
    }

    fn reset(&mut self) -> Result<(), String> {
        let mut state = self.deck.send(Sent::Reset)?;
        state.keys.clear();
        state.strip = blank(&state.info);
        Ok(())
    }
}
