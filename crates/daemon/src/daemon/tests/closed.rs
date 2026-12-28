// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What is on a deck after the end of the daemon.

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
