// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Decks in memory, of any model.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use elgato_streamdeck::info::Kind;
use image::{RgbaImage, imageops};
use usrdeck_core::deck::Facts;
use usrdeck_core::ipc::Input;
use usrdeck_core::model::DeckInfo;

use crate::{Blocked, Deck, Found, Listener, Signal, Source, models};

/// Clones are the same deck, so a test can keep one and look at what arrived.
#[derive(Clone)]
pub struct Simulated(Arc<Mutex<State>>);

impl Default for Simulated {
    fn default() -> Self {
        Self::new(Self::info())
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

/// What `Simulated::several` understands.
const MODELS: [(&str, Kind); 7] = [
    ("plus", Kind::Plus),
    ("plus-xl", Kind::PlusXl),
    ("neo", Kind::Neo),
    ("mini", Kind::MiniMk2),
    ("mk2", Kind::Mk2),
    ("xl", Kind::XlV2),
    ("pedal", Kind::Pedal),
];

fn simulated(name: &str, kind: Kind) -> DeckInfo {
    let info = models::info(kind, "");
    DeckInfo {
        // The oldest one keeps its name, because its page is remembered.
        id: match kind {
            Kind::Plus => "simulated".into(),
            _ => format!("simulated-{name}"),
        },
        name: format!("Simulated {}", info.name),
        simulated: true,
        ..info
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

    /// Some decks from the names of their models, such as `plus,neo`.
    pub fn several(names: &str) -> Result<Vec<Self>, String> {
        let mut infos: Vec<DeckInfo> = Vec::new();
        for name in names.split(',').map(str::trim) {
            let model = MODELS.iter().find(|(model, _)| *model == name);
            let Some((name, kind)) = model else {
                let models: Vec<&str> = MODELS.iter().map(|(name, _)| *name).collect();
                let models = models.join(", ");
                return Err(format!("There is no model {name}. Models: {models}"));
            };
            let mut info = simulated(name, *kind);
            let same = infos.iter().filter(|other| other.name == info.name);
            // The names stay the same, as with real decks.
            match same.count() {
                0 => {}
                count => info.id = format!("{}-{}", info.id, count + 1),
            }
            infos.push(info);
        }
        Ok(infos.into_iter().map(Self::new).collect())
    }

    /// Of the default one.
    pub fn info() -> DeckInfo {
        simulated("plus", Kind::Plus)
    }

    pub fn deck_info(&self) -> DeckInfo {
        self.state().info.clone()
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

    /// Like `unplug`, but nothing tells about it.
    pub fn fail(&self) {
        self.state().is_unplugged = true;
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
    fn open(&mut self, open: &[String], listener: &dyn Fn(&str) -> Listener) -> Found {
        let mut found = Found::default();
        let mut state = self.state();
        if state.is_unplugged || open.contains(&state.info.id) {
            return found;
        }
        let info = state.info.clone();
        if let Some(problem) = &state.problem {
            found.blocked.push(Blocked {
                deck: Some(info),
                problem: problem.clone(),
            });
            return found;
        }
        state.listener = Some(listener(&info.id));
        state.keys.clear();
        state.strip = blank(&info);
        drop(state);
        let deck = self.clone();
        found.decks.push(Box::new(SimulatedDeck { deck, info }));
        found
    }

    fn watch(&mut self, changed: Box<dyn Fn() + Send>) {
        self.state().changed = Some(changed);
    }
}

impl Source for Vec<Simulated> {
    fn open(&mut self, open: &[String], listener: &dyn Fn(&str) -> Listener) -> Found {
        let mut all = Found::default();
        for deck in self {
            let found = deck.open(open, listener);
            all.decks.extend(found.decks);
            all.blocked.extend(found.blocked);
        }
        all
    }

    fn watch(&mut self, changed: Box<dyn Fn() + Send>) {
        let changed = Arc::new(Mutex::new(changed));
        for deck in self {
            let changed = changed.clone();
            deck.watch(Box::new(move || {
                changed.lock().unwrap_or_else(PoisonError::into_inner)();
            }));
        }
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

    fn facts(&self) -> Facts {
        Facts::default()
    }

    fn set_key(&mut self, key: u8, picture: &RgbaImage) -> Result<usize, String> {
        let mut state = self.deck.send(Sent::Key(key))?;
        state.keys.insert(key, picture.clone());
        Ok(picture.len())
    }

    fn set_strip(&mut self, x: u32, picture: &RgbaImage) -> Result<usize, String> {
        let width = picture.width();
        let mut state = self.deck.send(Sent::Strip { x, width })?;
        imageops::replace(&mut state.strip, picture, x.into(), 0);
        Ok(picture.len())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_by_name() {
        let ids = |names| {
            let decks = Simulated::several(names).unwrap();
            let ids = decks.iter().map(|deck| deck.deck_info().id);
            ids.collect::<Vec<_>>()
        };
        assert_eq!(ids("plus"), [Simulated::info().id]);
        let several = ["simulated-neo", "simulated-xl", "simulated-neo-2"];
        assert_eq!(ids("neo, xl,neo"), several);
        for (name, _) in MODELS {
            assert!(Simulated::several(name).is_ok());
        }
        let error = Simulated::several("plus,mega").err().unwrap();
        assert!(error.contains("mega") && error.contains("plus-xl"));
    }
}
