// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Finds decks and opens each of them as soon as it can be used.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use usrdeck_core::ipc::Input;

use crate::screen::{Screen, Shared};
use crate::{Blocked, Listener, Signal, Source};

/// How often to look whether another program gave a deck back.
const LOOK_AGAIN: Duration = Duration::from_secs(2);

/// Decks go by their `DeckInfo::id`.
pub enum Event {
    /// It shows nothing yet. Dropping the screen lets the deck go for good.
    Connected(Box<Screen>),
    Disconnected(String),
    /// All decks that cannot be used. Comes once at the start, and when it changes.
    Blocked(Vec<Blocked>),
    Input(String, Input),
}

pub(crate) type Report = Arc<dyn Fn(Event) + Send + Sync>;

pub(crate) enum Message {
    Look,
    /// This deck is not open any more.
    Closed(String, Closed),
    Stop,
}

pub(crate) enum Closed {
    /// The program does not want it any more.
    Left,
    /// With the error, unless it was just unplugged.
    Lost(Option<String>),
}

/// Looks for decks until it is dropped. Screens that are there already go on.
pub struct Decks {
    sender: Sender<Message>,
    thread: Option<JoinHandle<()>>,
}

impl Decks {
    /// `report` is called from other threads.
    pub fn start(
        source: impl Source + 'static,
        report: impl Fn(Event) + Send + Sync + 'static,
    ) -> Self {
        let (sender, messages) = channel();
        let finder = Finder {
            sender: sender.clone(),
            report: Arc::new(report),
            open: BTreeSet::new(),
            left: BTreeSet::new(),
            errors: BTreeMap::new(),
            told: None,
        };
        let thread = thread::Builder::new()
            .name("decks".into())
            .spawn(move || finder.run(source, &messages));
        Self {
            sender,
            thread: thread
                .inspect_err(|error| eprintln!("usrdeck: cannot start a thread: {error}"))
                .ok(),
        }
    }
}

impl Drop for Decks {
    fn drop(&mut self) {
        let _ = self.sender.send(Message::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Finder {
    sender: Sender<Message>,
    report: Report,
    open: BTreeSet<String>,
    /// The program let go of these, so they are not opened again.
    left: BTreeSet<String>,
    /// Why decks were lost, for `Traffic::last_error` when they are back.
    errors: BTreeMap<String, String>,
    told: Option<Vec<Blocked>>,
}

impl Finder {
    fn run(mut self, mut source: impl Source, messages: &Receiver<Message>) {
        let sender = self.sender.clone();
        source.watch(Box::new(move || {
            let _ = sender.send(Message::Look);
        }));
        let mut was_lost = false;
        loop {
            let is_blocked = self.look(&mut source);
            // A lost deck may still be plugged in, and then nothing would tell that it is there.
            let first = if is_blocked || std::mem::take(&mut was_lost) {
                messages.recv_timeout(LOOK_AGAIN)
            } else {
                messages.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            // Plugging in comes with several messages at once.
            for message in first.into_iter().chain(messages.try_iter()) {
                match message {
                    Message::Look => {}
                    Message::Closed(deck, closed) => {
                        self.open.remove(&deck);
                        match closed {
                            Closed::Left => {
                                self.left.insert(deck);
                            }
                            Closed::Lost(error) => {
                                was_lost = true;
                                self.errors.extend(error.map(|error| (deck, error)));
                            }
                        }
                    }
                    Message::Stop => return,
                }
            }
        }
    }

    /// Opens what is new. True: there are decks that may become usable without a notice.
    fn look(&mut self, source: &mut impl Source) -> bool {
        let known: Vec<String> = self.open.union(&self.left).cloned().collect();
        let report = self.report.clone();
        let all: RefCell<BTreeMap<String, Arc<Shared>>> = RefCell::default();
        let listener = |deck: &str| -> Listener {
            let shared = Arc::new(Shared::default());
            all.borrow_mut().insert(deck.into(), shared.clone());
            let (deck, report) = (deck.to_owned(), report.clone());
            Arc::new(move |signal| match signal {
                Signal::Input(input) => report(Event::Input(deck.clone(), input)),
                Signal::Lost => shared.lose(),
            })
        };
        let found = source.open(&known, &listener);
        for deck in found.decks {
            let id = deck.info().id.clone();
            let shared = all.borrow_mut().remove(&id).unwrap_or_default();
            let error = self.errors.get(&id).cloned();
            let screen = Screen::start(deck, &shared, &self.report, &self.sender, error);
            match screen {
                Ok(screen) => {
                    self.open.insert(id);
                    (self.report)(Event::Connected(Box::new(screen)));
                    // Only now it may say that the deck is gone again.
                    shared.begin();
                }
                Err(error) => eprintln!("usrdeck: cannot start a thread: {error}"),
            }
        }
        let is_blocked = !found.blocked.is_empty();
        if self.told.as_ref() != Some(&found.blocked) {
            self.told = Some(found.blocked.clone());
            (self.report)(Event::Blocked(found.blocked));
        }
        is_blocked
    }
}

#[cfg(test)]
mod tests {
    use image::{Rgba, RgbaImage};

    use super::*;
    use crate::{Sent, Simulated};

    const PATIENCE: Duration = Duration::from_secs(5);

    fn start(source: impl Source + 'static) -> (Decks, Receiver<Event>) {
        let (sender, events) = channel();
        let decks = Decks::start(source, move |event| {
            let _ = sender.send(event);
        });
        (decks, events)
    }

    fn screen(events: &Receiver<Event>) -> Box<Screen> {
        loop {
            match events.recv_timeout(PATIENCE).expect("a deck") {
                Event::Connected(screen) => return screen,
                Event::Blocked(_) => {}
                _ => panic!("something else"),
            }
        }
    }

    fn gone(events: &Receiver<Event>) -> String {
        loop {
            match events.recv_timeout(PATIENCE).expect("a lost deck") {
                Event::Disconnected(deck) => return deck,
                Event::Blocked(_) => {}
                _ => panic!("something else"),
            }
        }
    }

    fn wait(what: impl Fn() -> bool) {
        let start = std::time::Instant::now();
        while !what() {
            assert!(start.elapsed() < PATIENCE, "it took too long");
            thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn several_decks_are_apart() {
        let fleet = Simulated::several("plus,xl").unwrap();
        let (_decks, events) = start(fleet.clone());
        let mut screens = vec![screen(&events), screen(&events)];
        for (index, screen) in screens.iter().enumerate() {
            let size = screen.info().key_size;
            let color = Rgba([index as u8 + 1, 0, 0, 255]);
            screen.set_key(3, Arc::new(RgbaImage::from_pixel(size, size, color)));
        }
        for (index, deck) in fleet.iter().enumerate() {
            wait(|| deck.key(3).is_some());
            let size = deck.deck_info().key_size;
            assert_eq!(deck.key(3).unwrap().dimensions(), (size, size));
            assert_eq!(deck.key(3).unwrap().get_pixel(0, 0)[0], index as u8 + 1);
        }
        wait(|| !screens[0].is_busy());
        fleet[1].input(Input::KeyDown { key: 31 });
        loop {
            match events.recv_timeout(PATIENCE).unwrap() {
                Event::Input(deck, input) => {
                    assert_eq!(deck, fleet[1].deck_info().id);
                    assert_eq!(input, Input::KeyDown { key: 31 });
                    break;
                }
                Event::Blocked(_) => {}
                _ => panic!("something else"),
            }
        }

        // One goes and comes back, and the other one does not notice.
        fleet[0].take_sent();
        fleet[1].unplug();
        assert_eq!(gone(&events), fleet[1].deck_info().id);
        screens.pop();
        fleet[1].plug_in();
        assert_eq!(screen(&events).info(), &fleet[1].deck_info());
        assert_eq!(fleet[0].take_sent(), []);
    }

    #[test]
    fn takes_over_when_the_other_program_is_gone() {
        let deck = Simulated::default();
        deck.set_problem(Some("other is using the deck"));
        let (_decks, events) = start(deck.clone());
        let Ok(Event::Blocked(blocked)) = events.recv_timeout(PATIENCE) else {
            panic!("nothing is said about the problem");
        };
        assert_eq!(blocked[0].problem, "other is using the deck");
        assert_eq!(blocked[0].deck.as_ref(), Some(&deck.deck_info()));
        deck.set_problem(None);
        let _screen = screen(&events);
        let now = events.recv_timeout(PATIENCE);
        assert!(matches!(now, Ok(Event::Blocked(blocked)) if blocked.is_empty()));
    }

    #[test]
    fn a_dropped_screen_lets_the_deck_go() {
        let deck = Simulated::default();
        let (_decks, events) = start(deck.clone());
        drop(screen(&events));
        assert_eq!(deck.take_sent().last(), Some(&Sent::Reset));
        // It is not opened again right away.
        deck.plug_in();
        while let Ok(event) = events.recv_timeout(Duration::from_millis(200)) {
            assert!(matches!(event, Event::Blocked(_)));
        }
    }

    #[test]
    fn a_deck_that_goes_at_once_is_told_in_order() {
        let deck = Simulated::default();
        for _ in 0..50 {
            let (_decks, events) = start(deck.clone());
            // The first event can be the deck or that none is blocked.
            let first = screen(&events);
            deck.unplug();
            assert_eq!(gone(&events), first.info().id);
            deck.plug_in();
            let _second = screen(&events);
        }
    }
}
