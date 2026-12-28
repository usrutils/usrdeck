// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Items that cover several keys.

use usrdeck_core::span::{KeySize, WHOLE};

use super::*;

/// The left half of its picture is red, and the right one blue.
fn wide(id: &str, columns: u8, rows: u8) -> Item {
    Item {
        size: KeySize { columns, rows },
        ..item(id, "fake/halves")
    }
}

fn shown(message: &ToProvider) -> (&str, u32, u32) {
    match message {
        ToProvider::Show {
            item,
            width,
            height,
            ..
        } => (item, *width, *height),
        other => panic!("{other:?}"),
    }
}

/// All keys from the top left, as they should become.
#[track_caller]
fn keys_become(running: &Running, colors: &[Rgba<u8>]) {
    for (key, color) in colors.iter().enumerate() {
        running.key_becomes(key as u8, *color);
    }
}

#[test]
fn a_row_shows_one_picture() {
    let mut pages = profile(vec![on_keys(&[])]);
    pages.pages[0].keys.insert(0, wide("wide", WHOLE, 1));
    pages.pinned = on_keys(&[(2, "below"), (4, "beside")]);
    let running = Running::start(&pages);
    // Four keys of 120 pixels, and what is between them on the deck.
    assert_eq!(shown(&running.hear()), ("beside", 120, 120));
    assert_eq!(shown(&running.hear()), ("wide", 720, 120));
    keys_become(&running, &[RED, RED, BLUE, BLUE, RED, BLACK]);
    // Every key is the item.
    running.deck.input(Input::KeyDown { key: 3 });
    running.deck.input(Input::KeyUp { key: 3 });
    let id = || "wide".to_owned();
    assert_eq!(running.hear(), ToProvider::KeyDown { item: id() });
    assert_eq!(running.hear(), ToProvider::KeyUp { item: id() });

    // Only keys that look different are sent.
    running.deck.take_sent();
    let send = |color: &str| {
        let message = FromProvider::Draw {
            item: "wide".into(),
            drawing: drawing(color),
        };
        running.outbox.send(("fake".into(), message)).unwrap();
    };
    send("red");
    keys_become(&running, &[RED, RED, RED, RED]);
    let sent = running.deck.take_sent();
    let keys = sent.iter().filter(|sent| matches!(sent, Sent::Key(_)));
    assert_eq!(keys.count(), 2, "{sent:?}");

    // Something new takes its key, and gives it back.
    let mut smaller = pages.clone();
    smaller.pages[0].keys.insert(2, item("own", "fake/key"));
    running.call(Call::SaveProfile(smaller));
    hides(&running.hear(), "wide");
    shows(&running.hear(), "own");
    assert_eq!(shown(&running.hear()), ("wide", 320, 120));
    keys_become(&running, &[RED, BLUE, RED, BLACK]);
    running.call(Call::SaveProfile(pages));
    keys_become(&running, &[RED, RED, BLUE, BLUE]);
}

#[test]
fn a_slide_has_one_of_its_own() {
    let mut pages = slideshow(None, ChangeKind::Morph);
    let show = &mut pages.pages[0].shows[0];
    show.keys = vec![1, 2, 3, 5, 6, 7];
    show.slides[1].keys = [(1, wide("c", 3, 2))].into();
    let running = Running::start(&pages);
    keys_become(&running, &[RED, RED, BLACK, BLACK]);
    running.command(Command::NextSlide { show: None });
    // The middle key has both colors.
    let half = |x| {
        let key = running.deck.key(6);
        key.map(|key| *key.get_pixel(x, 60))
    };
    wait(|| (half(10), half(110)) == (Some(RED), Some(BLUE)));
    for (key, color) in [
        (1, RED),
        (3, BLUE),
        (5, RED),
        (7, BLUE),
        (0, RED),
        (4, BLACK),
    ] {
        running.key_becomes(key, color);
    }
    running.command(Command::NextSlide { show: None });
    keys_become(&running, &[RED, RED, BLACK, BLACK, BLACK, BLACK]);
}
