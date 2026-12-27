// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A deck that pulses, and items that are away.

use super::*;

fn pages() -> Profile {
    let mut first = on_keys(&[(0, "timer"), (1, "other")]);
    first.strip = vec![widget("wide", 0, 800, &[0, 1, 2, 3])];
    profile(vec![first, on_keys(&[(2, "b")])])
}

/// The pictures of `Plain` are red, so the tests flash in blue.
const COLOR: &str = "#0000ff";

impl Running {
    fn flash(&self, item: &str, is_on: bool) {
        let (item, color) = (item.into(), Some(COLOR.into()));
        let message = FromProvider::Flash { item, is_on, color };
        self.outbox.send(("fake".into(), message)).unwrap();
    }

    /// Everything until this message, without it.
    #[track_caller]
    fn hears_until(&self, wanted: &ToProvider) -> Vec<ToProvider> {
        let mut before = Vec::new();
        loop {
            match self.hear() {
                message if message == *wanted => return before,
                message => before.push(message),
            }
        }
    }
}

fn blue(deck: &Simulated, key: u8) -> u8 {
    deck.key(key).map_or(0, |key| key.get_pixel(60, 60)[2])
}

fn ended(item: &str) -> ToProvider {
    let item = item.into();
    ToProvider::FlashEnded { item }
}

fn is_about_showing(message: &ToProvider) -> bool {
    matches!(message, ToProvider::Show { .. } | ToProvider::Hide { .. })
}

#[test]
fn everything_pulses_until_a_touch_that_does_nothing_else() {
    let running = Running::start(&pages());
    let deck = &running.deck;
    running.strip_becomes(400, RED);
    running.flash("timer", true);
    // Also empty keys and the strip.
    wait(|| blue(deck, 0) > 150 && blue(deck, 7) > 150);
    wait(|| deck.strip().get_pixel(400, 50)[2] > 150);
    wait(|| blue(deck, 0) == 0);
    wait(|| blue(deck, 0) > 150);
    // Another page does not end it, and its keys pulse too.
    running.command(Command::NextPage);
    wait(|| blue(deck, 2) > 100);

    deck.input(Input::KeyDown { key: 2 });
    deck.input(Input::KeyUp { key: 2 });
    let before = running.hears_until(&ended("timer"));
    assert!(before.iter().all(is_about_showing), "{before:?}");
    running.key_becomes(2, RED);
    running.key_becomes(7, BLACK);
    running.strip_becomes(400, BLACK);
    running.hears_nothing();
    // It has to rest now, and the key works again.
    running.flash("timer", true);
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(blue(deck, 2), 0);
    deck.input(Input::KeyDown { key: 2 });
    let item = "b".to_owned();
    assert_eq!(running.hear(), ToProvider::KeyDown { item });
}

#[test]
fn it_goes_on_until_the_last_one_has_enough() {
    let running = Running::start(&pages());
    let deck = &running.deck;
    running.strip_becomes(400, RED);
    running.flash("timer", true);
    running.flash("other", true);
    // Not an item, and not an item of this provider.
    running.flash("nothing", true);
    let (item, color) = ("wide".to_owned(), None);
    let is_on = true;
    let message = FromProvider::Flash { item, is_on, color };
    running.outbox.send(("evil".into(), message)).unwrap();
    wait(|| blue(deck, 0) > 50);
    running.flash("timer", false);
    wait(|| blue(deck, 0) == 0);
    wait(|| blue(deck, 0) > 100);
    running.flash("other", false);
    running.key_becomes(0, RED);
    std::thread::sleep(Duration::from_millis(600));
    running.key_becomes(0, RED);
    // The items know that themselves.
    while let Ok(message) = running.heard.try_recv() {
        assert!(!matches!(message, ToProvider::FlashEnded { .. }));
    }
    // After an end of its own, it can start again at once.
    running.flash("other", true);
    wait(|| blue(deck, 0) > 50);
    // A dial often turns a little further.
    for _ in 0..3 {
        deck.input(Input::DialTurn { dial: 1, steps: 1 });
    }
    let before = running.hears_until(&ended("other"));
    assert!(
        before
            .iter()
            .all(|message| !matches!(message, ToProvider::DialTurn { .. }))
    );
    running.hears_nothing();
}

#[test]
fn a_dark_deck_gets_brighter_for_it() {
    let running = Running::start(&pages());
    running.strip_becomes(400, RED);
    running.command(Command::Brightness { value: 0 });
    wait(|| running.deck.brightness() == 0);
    running.flash("timer", true);
    wait(|| running.deck.brightness() == 30);
    running.flash("timer", false);
    wait(|| running.deck.brightness() == 0);
}

#[test]
fn an_item_is_away_when_it_does_not_come_back_with_its_page() {
    let running = Running::start(&pages());
    running.strip_becomes(400, RED);
    let mut other = profile(vec![on_keys(&[(0, "elsewhere")])]);
    other.id = "other".into();
    running.call(Call::SaveProfile(other));
    let away = |item: &str, is_deleted| ToProvider::Away {
        item: item.into(),
        is_deleted,
    };
    // Another page is not away.
    running.command(Command::NextPage);
    running.flash("timer", true);
    wait(|| blue(&running.deck, 2) > 50);
    let open = |id: &str| running.command(Command::Profile { id: id.into() });
    open("other");
    let before = running.hears_until(&away("timer", false));
    let is_ok = |message: &ToProvider| {
        is_about_showing(message)
            || matches!(
                message,
                ToProvider::Away {
                    is_deleted: false,
                    ..
                }
            )
    };
    assert!(before.iter().all(is_ok), "{before:?}");
    // The flash ended with it.
    running.key_becomes(0, RED);

    open("test");
    running.command(Command::PreviousPage);
    running.strip_becomes(400, RED);
    let mut without = pages();
    without.pages[0].keys.remove(&0);
    running.call(Call::SaveProfile(without));
    let item = "timer".to_owned();
    let before = running.hears_until(&away("timer", true));
    assert_eq!(before.last(), Some(&ToProvider::Hide { item }));
}
