// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What is on a deck after the end of the daemon, and the preview of it.

use std::io::Cursor;

use usrdeck_core::closed::{Closed, ClosedShows};
use usrdeck_core::deck::DeckSettings;
use usrdeck_device::Sent;

use super::signal::Still;
use super::*;

/// The decks after a daemon with this setting has ended.
fn end(mut still: Still, closed: Closed) -> Vec<Simulated> {
    still.daemon.settings.closed = closed;
    let Still {
        daemon,
        inbox,
        decks,
        ..
    } = still;
    decks.iter().for_each(|deck| drop(deck.take_sent()));
    daemon.stop(inbox);
    decks
}

fn shows(shows: ClosedShows) -> Closed {
    Closed {
        shows,
        ..Closed::default()
    }
}

fn is_black(deck: &Simulated) -> bool {
    let is_black = |picture: &RgbaImage| picture.pixels().all(|pixel| *pixel == BLACK);
    (0..deck.deck_info().keys()).all(|key| is_black(&deck.key(key).unwrap()))
}

#[test]
fn at_first_it_is_the_logo_of_the_deck() {
    let decks = end(Still::new("plus"), Closed::default());
    assert_eq!(decks[0].take_sent().last(), Some(&Sent::Reset));
}

#[test]
fn black_is_dark_on_every_key() {
    for deck in end(Still::new("plus,mini,neo"), shows(ClosedShows::Black)) {
        assert!(is_black(&deck));
        assert_eq!(deck.brightness(), 0);
    }
}

#[test]
fn the_last_pictures_stay() {
    let closed = Closed {
        brightness: Some(20),
        ..shows(ClosedShows::Last)
    };
    let decks = end(Still::new("plus,mini"), closed);
    for deck in &decks {
        assert_eq!(*deck.key(0).unwrap().get_pixel(20, 20), RED);
        assert_eq!(*deck.key(1).unwrap().get_pixel(20, 20), BLACK);
        assert_eq!(deck.brightness(), 20);
        assert!(!deck.take_sent().contains(&Sent::Reset));
    }
    assert_eq!(decks[0].strip().get_pixel(400, 50)[0], 255);
}

#[test]
fn in_standby_it_is_the_normal_page() {
    let mut still = Still::new("plus");
    still.daemon.turn_to(0);
    still.daemon.turn_standby(true).unwrap();
    still.until(100, |still| {
        let key = still.decks[0].key(0);
        key.is_some_and(|key| *key.get_pixel(20, 20) == BLACK)
    });
    let decks = end(still, shows(ClosedShows::Last));
    assert_eq!(*decks[0].key(0).unwrap().get_pixel(20, 20), RED);
    assert_eq!(decks[0].brightness(), 70);
}

#[test]
fn one_picture_goes_over_all_of_the_deck() {
    let folder = Folder::new();
    let store = Pictures::at(folder.0.join("pictures"), folder.0.clone());
    // Red goes from left to right, and green from top to bottom.
    let picture = RgbaImage::from_fn(200, 125, |x, y| Rgba([x as u8, y as u8, 0, 255]));
    let mut png = Cursor::new(Vec::new());
    picture.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let name = store.add(&png.into_inner(), "").unwrap();
    let closed = Closed {
        picture: Some(name),
        ..shows(ClosedShows::Picture)
    };

    let mut still = Still::new("plus,mini,xl");
    still.daemon.pictures = Some(store.clone());
    // One deck has a setting of its own.
    let own = DeckSettings {
        closed: Some(shows(ClosedShows::Black)),
        ..DeckSettings::default()
    };
    let id = still.decks[2].deck_info().id;
    still.daemon.settings.decks.insert(id, own);
    let decks = end(still, closed.clone());
    for deck in &decks[..2] {
        let info = deck.deck_info();
        let middle = info.key_size / 2;
        let color = |key: u8| *deck.key(key).unwrap().get_pixel(middle, middle);
        for key in 0..info.columns * info.rows {
            if (key + 1) % info.columns != 0 {
                assert!(color(key)[0] < color(key + 1)[0], "{} {key}", info.name);
            }
            if key >= info.columns {
                assert!(color(key - info.columns)[1] < color(key)[1]);
            }
        }
        assert_eq!(deck.brightness(), 70);
    }
    let strip = decks[0].strip();
    assert!(strip.get_pixel(10, 50)[0] < strip.get_pixel(790, 50)[0]);
    assert!(strip.get_pixel(400, 50)[1] > 100);
    assert!(is_black(&decks[2]));

    // Without the file it is the logo.
    fs::remove_dir_all(folder.0.join("pictures")).unwrap();
    let mut still = Still::new("plus");
    still.daemon.pictures = Some(store);
    let sent = end(still, closed)[0].take_sent();
    assert_eq!(sent.last(), Some(&Sent::Reset));
}

fn color(deck: &Simulated, key: u8) -> Rgba<u8> {
    let key = deck.key(key);
    key.map_or(BLACK, |key| *key.get_pixel(20, 20))
}

/// The page for normal use is on this deck.
fn is_back(deck: &Simulated) -> bool {
    let strip = deck.strip();
    let has_strip = strip.width() == 0 || strip.get_pixel(strip.width() / 2, 20)[0] == 255;
    color(deck, 0) == RED && color(deck, 4) == RED && deck.brightness() == 70 && has_strip
}

impl Still {
    /// Shows it on the first deck.
    fn preview(&mut self, closed: Closed) {
        let id = self.decks[0].deck_info().id;
        let desks = self.daemon.in_order();
        let number = desks.iter().find(|desk| desk.id == id).unwrap().number;
        self.daemon.turn_to(number);
        self.decks.iter().for_each(|deck| drop(deck.take_sent()));
        let closed = Some(closed);
        self.daemon.answer(0, Call::ShowClosed { closed }).unwrap();
        // Previews count from the real time, as soon as the pictures are ready.
        self.start = Instant::now();
    }

    fn preview_black(&mut self) {
        self.preview(shows(ClosedShows::Black));
        self.until(0, |still| {
            let deck = &still.decks[0];
            deck.brightness() == 0 && color(deck, 0) == BLACK && color(deck, 4) == BLACK
        });
        self.heard.try_iter().for_each(drop);
    }
}

#[test]
fn a_preview_of_each_choice_comes_and_goes() {
    let folder = Folder::new();
    let store = Pictures::at(folder.0.join("pictures"), folder.0.clone());
    let blue = Rgba([0, 0, 255, 255]);
    let mut png = Cursor::new(Vec::new());
    let picture = RgbaImage::from_pixel(80, 50, blue);
    picture.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let name = store.add(&png.into_inner(), "").unwrap();
    let mut still = Still::new("plus,plus-xl,neo,mini,mk2,xl");
    still.daemon.pictures = Some(store);
    still.until(0, |still| still.decks.iter().all(is_back));
    let count = still.decks.len();
    let before = still.daemon.settings.clone();
    for _ in 0..count {
        for choice in [
            ClosedShows::Logo,
            ClosedShows::Black,
            ClosedShows::Picture,
            ClosedShows::Last,
        ] {
            let closed = Closed {
                picture: Some(name.clone()),
                brightness: Some(20),
                ..shows(choice)
            };
            still.preview(closed);
            still.until(4900, |still| {
                let deck = &still.decks[0];
                match choice {
                    ClosedShows::Logo => deck.key(0).is_none(),
                    ClosedShows::Black => is_black(deck) && deck.brightness() == 0,
                    ClosedShows::Picture => color(deck, 1) == blue && deck.brightness() == 20,
                    ClosedShows::Last => color(deck, 0) == RED && deck.brightness() == 20,
                }
            });
            still.until(5100, |still| is_back(&still.decks[0]));
            // The other decks do not notice it.
            assert!(
                still.decks[1..]
                    .iter()
                    .all(|deck| deck.take_sent().is_empty())
            );
        }
        // The next model.
        still.decks.rotate_left(1);
    }
    assert_eq!(still.daemon.settings, before);
}

#[test]
fn a_touch_ends_the_preview_and_does_nothing_else() {
    let mut still = Still::new("plus");
    let tap = Input::Tap {
        x: 400,
        y: 50,
        long: false,
    };
    let swipe = Input::Swipe {
        from: (100, 50),
        to: (700, 50),
    };
    for inputs in [
        vec![Input::KeyDown { key: 0 }, Input::KeyUp { key: 0 }],
        vec![
            Input::DialDown { dial: 0 },
            Input::DialTurn { dial: 0, steps: 1 },
            Input::DialUp { dial: 0 },
        ],
        vec![
            Input::DialTurn { dial: 0, steps: 1 },
            Input::DialTurn { dial: 0, steps: 2 },
        ],
        vec![tap],
        vec![swipe],
    ] {
        still.preview_black();
        for input in inputs {
            still.daemon.input(input, None);
        }
        still.until(100, |still| is_back(&still.decks[0]));
        assert_eq!(still.heard.try_iter().next(), None);
    }
    // The next press is a normal one again.
    still.daemon.input(Input::KeyDown { key: 0 }, None);
    still.daemon.input(Input::KeyUp { key: 0 }, None);
    let heard = still.heard.recv_timeout(PATIENCE).unwrap();
    assert!(matches!(heard, ToProvider::KeyDown { .. }));
}

#[test]
fn a_preview_in_standby_leaves_the_standby_alone() {
    let mut still = Still::new("plus");
    still.start = Instant::now();
    still.daemon.turn_to(0);
    still.daemon.turn_standby(true).unwrap();
    let rests = |still: &Still| {
        let deck = &still.decks[0];
        color(deck, 0) == BLACK && deck.brightness() < 70 && deck.key(0).is_some()
    };
    still.until(0, rests);
    let dim = still.decks[0].brightness();
    for is_pressed in [false, true] {
        still.preview(shows(ClosedShows::Last));
        still.until(4900, |still| is_back(&still.decks[0]));
        // Also when nobody sees the page in the editor, the daemon wakes up for the end.
        assert!(still.daemon.due().is_some());
        if is_pressed {
            still.daemon.input(Input::KeyDown { key: 0 }, None);
            still.daemon.input(Input::KeyUp { key: 0 }, None);
        }
        let ms = if is_pressed { 100 } else { 5100 };
        still.until(ms, |still| {
            rests(still) && still.decks[0].brightness() == dim
        });
        assert!(still.daemon.is_resting());
    }
    // Waking up below a preview.
    still.preview_black();
    still.daemon.turn_to(0);
    still.daemon.wake();
    still.until(5100, |still| is_back(&still.decks[0]));
}

#[test]
fn quitting_during_a_preview_leaves_what_is_saved() {
    let mut still = Still::new("plus");
    still.until(0, |still| is_back(&still.decks[0]));
    still.preview(Closed::default());
    let decks = end(still, shows(ClosedShows::Last));
    assert!(is_back(&decks[0]));
    let mut still = Still::new("plus");
    still.preview_black();
    let decks = end(still, Closed::default());
    assert_eq!(decks[0].take_sent().last(), Some(&Sent::Reset));
}

#[test]
fn a_deck_that_was_unplugged_during_a_preview_starts_normally() {
    let mut still = Still::new("plus");
    still.preview_black();
    still.decks[0].unplug();
    still.until(100, |still| still.daemon.desk.screen.is_none());
    let call = || Call::ShowClosed { closed: None };
    let error = still.daemon.answer(0, call()).unwrap_err();
    assert_eq!(error, "no deck is connected");
    // Another program was faster.
    still.decks[0].set_problem(Some("somebody else has it"));
    still.decks[0].plug_in();
    still.until(150, |still| !still.daemon.blocked.is_empty());
    let error = still.daemon.answer(0, call()).unwrap_err();
    assert_eq!(error, "somebody else has it");
    still.decks[0].set_problem(None);
    still.decks[0].plug_in();
    still.until(200, |still| is_back(&still.decks[0]));
    // Nothing is left that a press could end.
    still.heard.try_iter().for_each(drop);
    still.daemon.input(Input::KeyDown { key: 0 }, None);
    let heard = still.heard.recv_timeout(PATIENCE).unwrap();
    assert!(matches!(heard, ToProvider::KeyDown { .. }));
}

#[test]
fn a_preview_needs_a_deck_with_pictures_and_good_settings() {
    let mut still = Still::new("plus");
    let closed = Closed {
        brightness: Some(101),
        ..Closed::default()
    };
    let closed = Some(closed);
    let call = Call::ShowClosed { closed };
    assert!(still.daemon.answer(0, call).unwrap_err().contains("101"));
    assert!(still.daemon.desk.preview.due().is_none());
}
