// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Keeps a deck showing what it should. A round sends each key once, with the newest picture at that
//! moment, and then the columns of the strip that changed. Pictures that were replaced before their
//! turn are never sent.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use image::{RgbaImage, imageops};
use usrdeck_core::ipc::Input;
use usrdeck_core::model::DeckInfo;

use crate::{Deck, Listener, Signal, Source};

/// How often to look whether another program gave the deck back.
const LOOK_AGAIN: Duration = Duration::from_secs(2);
/// JPEG works in blocks of eight pixels, so parts of the strip start and end at such a block.
const BLOCK: u32 = 8;
/// Two changes closer than this are sent as one.
const GAP: u32 = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Connected(DeckInfo),
    /// No deck. The text says why a deck that is plugged in cannot be used.
    Disconnected(Option<String>),
    Input(Input),
}

#[derive(Default)]
struct Wanted {
    keys: BTreeMap<u8, Arc<RgbaImage>>,
    strip: Option<Arc<RgbaImage>>,
    brightness: Option<u8>,
    has_changed: bool,
    /// Pictures are on their way.
    is_sending: bool,
    is_connected: bool,
    is_lost: bool,
    /// A deck may have been plugged in.
    look: bool,
    stop: bool,
}

#[derive(Default)]
struct Shared {
    wanted: Mutex<Wanted>,
    wake: Condvar,
}

impl Shared {
    fn wanted(&self) -> MutexGuard<'_, Wanted> {
        self.wanted.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut Wanted)) {
        change(&mut self.wanted());
        self.wake.notify_one();
    }
}

/// Never blocks. Pictures can be set at any time, also while no deck is there.
pub struct Screen {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Screen {
    /// `report` is called from other threads.
    pub fn start(
        source: impl Source + 'static,
        report: impl Fn(Event) + Send + Sync + 'static,
    ) -> Self {
        let shared = Arc::new(Shared::default());
        let worker = Worker {
            shared: shared.clone(),
            report: Arc::new(report),
        };
        let thread = thread::Builder::new()
            .name("deck".into())
            .spawn(move || worker.run(source));
        Self {
            shared,
            thread: thread
                .inspect_err(|error| eprintln!("usrdeck: cannot start a thread: {error}"))
                .ok(),
        }
    }

    pub fn set_key(&self, key: u8, picture: Arc<RgbaImage>) {
        self.shared.change(|wanted| {
            wanted.keys.insert(key, picture);
            wanted.has_changed = true;
        });
    }

    /// The whole strip.
    pub fn set_strip(&self, picture: Arc<RgbaImage>) {
        self.shared.change(|wanted| {
            wanted.strip = Some(picture);
            wanted.has_changed = true;
        });
    }

    pub fn set_brightness(&self, percent: u8) {
        self.shared.change(|wanted| {
            wanted.brightness = Some(percent);
            wanted.has_changed = true;
        });
    }

    /// Whether the deck did not get everything yet. An animation waits for it before its next
    /// picture, so that a slow deck shows fewer pictures and not late ones.
    pub fn is_busy(&self) -> bool {
        let wanted = self.shared.wanted();
        wanted.is_connected && (wanted.has_changed || wanted.is_sending)
    }

    /// Sends what is left, resets the deck and lets it go.
    pub fn stop(&mut self) {
        self.shared.change(|wanted| wanted.stop = true);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Worker {
    shared: Arc<Shared>,
    report: Arc<dyn Fn(Event) + Send + Sync>,
}

/// What the deck shows now.
#[derive(Default)]
struct Shown {
    keys: BTreeMap<u8, Arc<RgbaImage>>,
    strip: Option<Arc<RgbaImage>>,
    brightness: Option<u8>,
}

impl Worker {
    fn run(self, mut source: impl Source) {
        let shared = self.shared.clone();
        source.watch(Box::new(move || shared.change(|wanted| wanted.look = true)));
        let mut told = None;
        loop {
            let mut was_lost = false;
            let problem = match source.open(self.listener()) {
                Ok(Some(deck)) => {
                    (self.report)(Event::Connected(deck.info().clone()));
                    told = None;
                    self.shared.wanted().is_connected = true;
                    let is_over = self.serve(deck);
                    self.shared.wanted().is_connected = false;
                    if is_over {
                        return;
                    }
                    was_lost = true;
                    None
                }
                Ok(None) => None,
                Err(problem) => Some(problem),
            };
            if told.as_ref() != Some(&problem) {
                (self.report)(Event::Disconnected(problem.clone()));
                told = Some(problem.clone());
            }
            // A lost deck may still be plugged in, and then nothing would tell that it is there.
            if self.wait_for_deck(problem.is_some() || was_lost) {
                return;
            }
        }
    }

    fn listener(&self) -> Listener {
        let (shared, report) = (self.shared.clone(), self.report.clone());
        Arc::new(move |signal| match signal {
            Signal::Input(input) => report(Event::Input(input)),
            Signal::Lost => shared.change(|wanted| wanted.is_lost = true),
        })
    }

    /// True: stop.
    fn wait_for_deck(&self, look_again: bool) -> bool {
        let is_waiting = |wanted: &mut Wanted| !wanted.look && !wanted.stop;
        let wanted = self.shared.wanted();
        let mut wanted = if look_again {
            let result = self
                .shared
                .wake
                .wait_timeout_while(wanted, LOOK_AGAIN, is_waiting);
            result.unwrap_or_else(PoisonError::into_inner).0
        } else {
            let result = self.shared.wake.wait_while(wanted, is_waiting);
            result.unwrap_or_else(PoisonError::into_inner)
        };
        wanted.look = false;
        wanted.stop
    }

    /// Until the deck is gone or the program stops. True: stop.
    fn serve(&self, mut deck: Box<dyn Deck>) -> bool {
        let mut shown = Shown::default();
        {
            let mut wanted = self.shared.wanted();
            wanted.is_lost = false;
            wanted.has_changed = true;
        }
        loop {
            {
                let is_idle =
                    |wanted: &mut Wanted| !wanted.has_changed && !wanted.is_lost && !wanted.stop;
                let mut wanted = self.shared.wanted();
                wanted.is_sending = false;
                let result = self.shared.wake.wait_while(wanted, is_idle);
                wanted = result.unwrap_or_else(PoisonError::into_inner);
                if wanted.is_lost {
                    return wanted.stop;
                }
                if wanted.stop {
                    drop(wanted);
                    let _ = deck.reset();
                    return true;
                }
                wanted.has_changed = false;
                wanted.is_sending = true;
            }
            if let Err(error) = self.send(deck.as_mut(), &mut shown) {
                eprintln!("usrdeck: lost the deck: {error}");
                return self.shared.wanted().stop;
            }
        }
    }

    /// One round.
    fn send(&self, deck: &mut dyn Deck, shown: &mut Shown) -> Result<(), String> {
        let brightness = self.shared.wanted().brightness;
        if let Some(percent) = brightness.filter(|_| brightness != shown.brightness) {
            deck.set_brightness(percent)?;
            shown.brightness = brightness;
        }
        let info = deck.info();
        let (count, strip_size) = (info.columns * info.rows, info.strip);
        for key in 0..count {
            let Some(picture) = self.shared.wanted().keys.get(&key).cloned() else {
                continue;
            };
            if shown.keys.get(&key).is_some_and(|old| same(old, &picture)) {
                continue;
            }
            deck.set_key(key, &picture)?;
            shown.keys.insert(key, picture);
        }
        let strip = self.shared.wanted().strip.clone();
        if let Some(strip) = strip.filter(|strip| Some(strip.dimensions()) == strip_size) {
            for part in changes(shown.strip.as_deref(), &strip) {
                let width = part.end - part.start;
                let picture =
                    imageops::crop_imm(strip.as_ref(), part.start, 0, width, strip.height());
                deck.set_strip(part.start, &picture.to_image())?;
            }
            shown.strip = Some(strip);
        }
        Ok(())
    }
}

fn same(old: &Arc<RgbaImage>, new: &Arc<RgbaImage>) -> bool {
    Arc::ptr_eq(old, new) || old == new
}

/// The columns that differ, in whole blocks.
fn changes(old: Option<&RgbaImage>, new: &RgbaImage) -> Vec<Range<u32>> {
    let (width, _) = new.dimensions();
    let Some(old) = old.filter(|old| old.dimensions() == new.dimensions()) else {
        return std::iter::once(0..width).collect();
    };
    let row = width as usize * 4;
    let mut changed = vec![false; width.div_ceil(BLOCK) as usize];
    for (old, new) in old.chunks_exact(row).zip(new.chunks_exact(row)) {
        if old == new {
            continue;
        }
        let blocks = old
            .chunks(BLOCK as usize * 4)
            .zip(new.chunks(BLOCK as usize * 4));
        for (changed, (old, new)) in changed.iter_mut().zip(blocks) {
            *changed |= old != new;
        }
    }
    let mut parts: Vec<Range<u32>> = Vec::new();
    for (block, _) in changed.iter().enumerate().filter(|(_, changed)| **changed) {
        let start = block as u32 * BLOCK;
        let end = (start + BLOCK).min(width);
        match parts.last_mut() {
            Some(last) if start - last.end <= GAP => last.end = end,
            _ => parts.push(start..end),
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Instant;

    use image::Rgba;

    use super::*;
    use crate::{Sent, Simulated};

    const PATIENCE: Duration = Duration::from_secs(5);

    fn start(deck: &Simulated) -> (Screen, Receiver<Event>) {
        let (sender, events) = channel();
        let screen = Screen::start(deck.clone(), move |event| {
            let _ = sender.send(event);
        });
        (screen, events)
    }

    fn picture(width: u32, height: u32, value: u8) -> Arc<RgbaImage> {
        Arc::new(RgbaImage::from_pixel(
            width,
            height,
            Rgba([value, 0, 0, 255]),
        ))
    }

    fn wait(what: impl Fn() -> bool) {
        let start = Instant::now();
        while !what() {
            assert!(start.elapsed() < PATIENCE, "it took too long");
            thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn sends_only_what_changed() {
        let deck = Simulated::default();
        let (screen, events) = start(&deck);
        assert_eq!(
            events.recv_timeout(PATIENCE),
            Ok(Event::Connected(Simulated::info()))
        );
        screen.set_key(2, picture(120, 120, 9));
        screen.set_strip(picture(800, 100, 1));
        wait(|| deck.key(2).is_some() && deck.strip().get_pixel(799, 99)[0] == 1);
        deck.take_sent();

        // The same picture again, a new one, and a small change on the strip.
        screen.set_key(2, picture(120, 120, 9));
        let mut strip = (*picture(800, 100, 1)).clone();
        strip.put_pixel(203, 50, Rgba([7, 7, 7, 255]));
        screen.set_strip(Arc::new(strip));
        screen.set_key(3, picture(120, 120, 4));
        wait(|| deck.key(3).is_some() && deck.strip().get_pixel(203, 50)[0] == 7);
        let mut sent = deck.take_sent();
        sent.sort_by_key(|sent| matches!(sent, Sent::Key(_)));
        assert_eq!(sent, [Sent::Strip { x: 200, width: 8 }, Sent::Key(3)]);
    }

    #[test]
    fn no_key_starves_while_all_of_them_move() {
        let deck = Simulated::default();
        deck.set_pause(Duration::from_millis(1));
        let (screen, events) = start(&deck);
        events.recv_timeout(PATIENCE).unwrap();
        for value in 0..100 {
            for key in 0..8 {
                screen.set_key(key, picture(120, 120, value));
            }
            thread::sleep(Duration::from_millis(1));
        }
        wait(|| !screen.is_busy());
        let sent = deck.take_sent();
        let count = |key| sent.iter().filter(|sent| **sent == Sent::Key(key)).count();
        let counts: Vec<_> = (0..8).map(count).collect();
        let (most, least) = (counts.iter().max().unwrap(), counts.iter().min().unwrap());
        assert!(*least > 1 && most - least <= 1, "{counts:?}");
        assert!((0..8).all(|key| deck.key(key).unwrap().get_pixel(0, 0)[0] == 99));
    }

    #[test]
    fn finds_the_columns_that_changed() {
        let old = picture(800, 100, 1);
        let mut new = (*old).clone();
        assert_eq!(
            changes(None, &new).as_slice(),
            std::slice::from_ref(&(0..800))
        );
        assert!(changes(Some(&old), &new).is_empty());
        for x in [0, 40, 400, 799] {
            new.put_pixel(x, 99, Rgba([0, 0, 0, 255]));
        }
        assert_eq!(changes(Some(&old), &new), [0..48, 400..408, 792..800]);
    }

    #[test]
    fn shows_everything_again_after_plugging_in() {
        let deck = Simulated::default();
        let (screen, events) = start(&deck);
        events.recv_timeout(PATIENCE).unwrap();
        screen.set_brightness(40);
        screen.set_key(0, picture(120, 120, 5));
        wait(|| deck.key(0).is_some());

        deck.unplug();
        assert_eq!(events.recv_timeout(PATIENCE), Ok(Event::Disconnected(None)));
        screen.set_key(0, picture(120, 120, 6));
        deck.take_sent();
        deck.plug_in();
        assert!(matches!(
            events.recv_timeout(PATIENCE),
            Ok(Event::Connected(_))
        ));
        wait(|| deck.key(0).is_some_and(|key| key.get_pixel(0, 0)[0] == 6));
        assert_eq!(deck.take_sent(), [Sent::Brightness(40), Sent::Key(0)]);
    }

    #[test]
    fn takes_over_when_the_other_program_is_gone() {
        let deck = Simulated::default();
        deck.set_problem(Some("other is using the deck"));
        let (_screen, events) = start(&deck);
        assert_eq!(
            events.recv_timeout(PATIENCE),
            Ok(Event::Disconnected(Some("other is using the deck".into())))
        );
        deck.set_problem(None);
        assert!(matches!(
            events.recv_timeout(PATIENCE),
            Ok(Event::Connected(_))
        ));
        deck.input(Input::KeyDown { key: 1 });
        assert_eq!(
            events.recv_timeout(PATIENCE),
            Ok(Event::Input(Input::KeyDown { key: 1 }))
        );
    }

    #[test]
    fn a_stopped_deck_is_reset() {
        let deck = Simulated::default();
        let (mut screen, events) = start(&deck);
        events.recv_timeout(PATIENCE).unwrap();
        screen.stop();
        assert_eq!(deck.take_sent().last(), Some(&Sent::Reset));
    }
}
