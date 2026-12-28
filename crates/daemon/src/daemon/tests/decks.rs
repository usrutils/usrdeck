// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Several decks, all models, and how many pictures they get.

use std::io::BufReader;

use usrdeck_core::deck::DeckSettings;
use usrdeck_core::local::Stream;

use super::look_up::reply;
use super::*;

fn decks(models: &str) -> Vec<Simulated> {
    Simulated::several(models).unwrap()
}

/// `next` is on the first page and `b` on the second one, both on the first key.
fn two_pages() -> Profile {
    profile(vec![on_keys(&[(0, "next")]), on_keys(&[(1, "b")])])
}

fn is_red(deck: &Simulated, key: u8) -> bool {
    deck.key(key)
        .is_some_and(|key| *key.get_pixel(key.width() / 2, key.height() / 2) == RED)
}

fn press(deck: &Simulated, key: u8) {
    deck.input(Input::KeyDown { key });
    deck.input(Input::KeyUp { key });
}

/// Which item it was about.
fn shown(message: &ToProvider) -> String {
    match message {
        ToProvider::Show { item, .. } => item.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_item_can_be_on_two_decks_with_pages_of_their_own() {
    let decks = decks("plus,xl");
    let running = Running::start_with(&two_pages(), decks.clone(), "{}");
    let names = [running.hear(), running.hear()].map(|message| shown(&message));
    assert_eq!(names, ["next", "next~2"]);
    wait(|| decks.iter().all(|deck| is_red(deck, 0)));

    // The action turns the page of the deck that somebody used.
    press(&decks[1], 0);
    let item = || "next~2".to_owned();
    assert_eq!(running.hear(), ToProvider::KeyDown { item: item() });
    wait(|| is_red(&decks[1], 1));
    assert!(!is_red(&decks[1], 0));
    assert!(is_red(&decks[0], 0) && !is_red(&decks[0], 1));

    // A program that does not choose a deck means the first one.
    running.command(Command::Brightness { value: 20 });
    wait(|| decks[0].brightness() == 20);
    assert_eq!(decks[1].brightness(), 70);
    let path = running.folder.0.join("state.json");
    drop_and_read(running, &path, |state| {
        assert_eq!(state["decks"]["simulated"]["brightness"], 20);
        assert_eq!(state["decks"]["simulated"]["pages"], json!({}));
        let pages = &state["decks"]["simulated-xl"]["pages"];
        assert_eq!(*pages, json!({ "test": "page-1" }));
    });
}

/// The state is written while the daemon stops, and the folder is gone after that.
fn drop_and_read(mut running: Running, path: &std::path::Path, check: impl Fn(Value)) {
    running.events.send(Event::Stop).unwrap();
    running.thread.take().unwrap().join().unwrap();
    check(serde_json::from_slice(&fs::read(path).unwrap()).unwrap());
    // For `Running::drop`.
    running.thread = Some(std::thread::spawn(|| {}));
}

#[test]
fn each_deck_opens_what_it_had_the_last_time() {
    let state = r#"{"last":"simulated-xl","decks":{
        "simulated":{"profile":"test","pages":{"test":"page-1"},"brightness":15},
        "simulated-xl":{"profile":"test","pages":{},"brightness":90}}}"#;
    let decks = decks("xl,plus");
    let running = Running::start_with(&two_pages(), decks.clone(), state);
    wait(|| is_red(&decks[0], 0) && is_red(&decks[1], 1));
    wait(|| (decks[0].brightness(), decks[1].brightness()) == (90, 15));
    drop(running);
}

#[test]
fn changed_settings_reach_the_same_item_on_the_other_deck() {
    let page = Page {
        dials: [(0, item("dial", "fake/dial"))].into(),
        ..Page::default()
    };
    let decks = decks("plus,plus-xl");
    let running = Running::start_with(&profile(vec![page]), decks.clone(), "{}");
    for _ in 0..2 {
        shown(&running.hear());
    }
    decks[1].input(Input::DialTurn { dial: 0, steps: 4 });
    assert!(matches!(running.hear(), ToProvider::DialTurn { item, .. } if item == "dial~2"));
    let expected = ToProvider::Settings {
        item: "dial".into(),
        settings: json!({ "level": 4 }),
    };
    assert_eq!(running.hear(), expected);
    // The one that changed them hears nothing about it.
    running.hears_nothing();
    wait(|| running.saved().pages[0].dials[&0].settings == json!({ "level": 4 }));
}

#[test]
fn decks_come_and_go_on_their_own() {
    let decks = decks("plus,xl");
    let running = Running::start_with(&two_pages(), decks.clone(), "{}");
    wait(|| decks.iter().all(|deck| is_red(deck, 0)));
    for _ in 0..2 {
        running.hear();
    }
    decks[0].input(Input::KeyDown { key: 5 });
    decks[0].unplug();
    let item = "next".to_owned();
    assert_eq!(running.hear(), ToProvider::Hide { item });
    // Now this is the first one.
    running.command(Command::NextPage);
    let item = "next~2".to_owned();
    assert_eq!(running.hear(), ToProvider::Hide { item });
    assert_eq!(shown(&running.hear()), "b~2");
    wait(|| is_red(&decks[1], 1));

    decks[0].plug_in();
    assert_eq!(shown(&running.hear()), "next");
    wait(|| is_red(&decks[0], 0));
    for deck in &decks {
        deck.unplug();
    }
    let mut gone = [running.hear(), running.hear()].map(|message| match message {
        ToProvider::Hide { item } => item,
        other => panic!("{other:?}"),
    });
    gone.sort();
    assert_eq!(gone, ["b~2", "next"]);
    running.hears_nothing();
}

#[test]
fn every_model_shows_a_page_that_is_too_large_for_it() {
    let keys: Vec<(u8, String)> = (0..40).map(|key| (key, format!("k{key}"))).collect();
    let keys: Vec<(u8, &str)> = keys.iter().map(|(key, id)| (*key, id.as_str())).collect();
    let page = Page {
        strip: vec![widget("w", 0, 5000, &[0])],
        ..on_keys(&keys)
    };
    let expected = [
        ("plus", 8),
        ("plus-xl", 36),
        ("neo", 10),
        ("mini", 6),
        ("mk2", 15),
        ("xl", 32),
        ("pedal", 3),
    ];
    for (model, count) in expected {
        let deck = decks(model).remove(0);
        let info = deck.deck_info();
        assert_eq!(info.keys(), count, "{model}");
        let _running = Running::start_on(&profile(vec![page.clone()]), deck.clone());
        wait(|| (0..count).all(|key| is_red(&deck, key)));
        if let Some((width, height)) = info.strip {
            wait(|| deck.strip().get_pixel_checked(width - 1, height - 1) == Some(&RED));
            assert_eq!(deck.strip().dimensions(), (width, height));
        }
    }
}

#[test]
fn touch_keys_turn_pages_until_something_is_on_them() {
    let pages = vec![
        on_keys(&[(0, "a")]),
        on_keys(&[(1, "b"), (9, "own")]),
        on_keys(&[(2, "c")]),
    ];
    let deck = decks("neo").remove(0);
    let _running = Running::start_on(&profile(pages), deck.clone());
    wait(|| is_red(&deck, 0));
    press(&deck, 8);
    wait(|| is_red(&deck, 2));
    press(&deck, 9);
    wait(|| is_red(&deck, 0));
    press(&deck, 9);
    wait(|| is_red(&deck, 1) && is_red(&deck, 9));
    press(&deck, 9);
    std::thread::sleep(Duration::from_millis(60));
    assert!(is_red(&deck, 1));
}

#[test]
fn the_font_of_an_item_wins_over_the_deck_and_the_deck_over_all() {
    let mut own = on_keys(&[(0, "a"), (1, "b")]);
    let look = &mut own.keys.get_mut(&1).unwrap().look;
    look.font = Some("Other".into());
    let running = Running::start(&profile(vec![own]));
    running.key_becomes(0, RED);
    let settings = |all: &str, deck: &str| {
        let font = |name: &str| Some(name.to_owned()).filter(|name| !name.is_empty());
        let own = DeckSettings {
            font: font(deck),
            ..DeckSettings::default()
        };
        running.call(Call::SaveSettings(Settings {
            font: font(all),
            decks: [("simulated".to_owned(), own)].into(),
            ..Settings::default()
        }));
    };
    settings("Blue", "");
    running.key_becomes(0, BLUE);
    running.key_becomes(1, RED);
    settings("Blue", "Other");
    running.key_becomes(0, RED);
    settings("Other", "Blue");
    running.key_becomes(0, BLUE);
    running.key_becomes(1, RED);
}

#[test]
fn the_deck_gets_as_many_pictures_as_the_user_wants() {
    let running = Running::start(&profile(vec![on_keys(&[(0, "a")])]));
    running.key_becomes(0, RED);
    let count = |rate| {
        running.call(Call::SaveSettings(Settings {
            pictures_per_second: rate,
            ..Settings::default()
        }));
        std::thread::sleep(Duration::from_millis(150));
        running.deck.take_sent();
        let start = Instant::now();
        let mut color = ["red", "blue"].into_iter().cycle();
        while start.elapsed() < Duration::from_secs(1) {
            let message = FromProvider::Draw {
                item: "a".into(),
                drawing: drawing(color.next().unwrap()),
            };
            running.outbox.send(("fake".into(), message)).unwrap();
            std::thread::sleep(Duration::from_millis(3));
        }
        running.deck.take_sent().len()
    };
    // The color is the same half of the time, and a busy computer makes fewer.
    let (slow, fast) = (count(10), count(60));
    assert!((2..=11).contains(&slow), "{slow} pictures");
    assert!(
        (slow + 1..=61).contains(&fast),
        "{slow} and {fast} pictures"
    );
    // Whatever was dropped, the last one is there.
    let last = drawing("blue");
    let message = FromProvider::Draw {
        item: "a".into(),
        drawing: last,
    };
    running.outbox.send(("fake".into(), message)).unwrap();
    running.key_becomes(0, BLUE);
}

const LAST_WAS_XL: &str = r#"{"last":"X","layout":{"id":"X","name":"Large one","columns":8,
    "rows":4,"key_size":96,"dials":0,"strip":null,"simulated":false}}"#;

impl Running {
    /// The deck, the columns of the layout and the problem.
    #[track_caller]
    fn laid_out(&self, reader: &mut BufReader<Stream>) -> (Option<String>, u8, Option<String>) {
        self.ask(1, 1, Call::Status);
        let status: Status = serde_json::from_value(reply(reader).1.unwrap()).unwrap();
        let columns = status.layout().unwrap().columns;
        (status.deck.map(|deck| deck.id), columns, status.problem)
    }
}

#[test]
fn the_layout_is_of_the_blocked_deck() {
    // More keys than a Stream Deck + has.
    let page = Page {
        strip: vec![widget("wide", 0, 1200, &[5])],
        ..on_keys(&[(35, "last")])
    };
    let deck = decks("plus-xl").remove(0);
    deck.set_problem(Some("another program has it"));
    let running = Running::start_with(&profile(vec![page]), vec![deck.clone()], LAST_WAS_XL);
    let mut reader = running.reader(1);
    let problem = || Some("another program has it".to_owned());
    wait_for(|| running.laid_out(&mut reader) == (None, 9, problem()));

    // The editor gets pictures of the last key and of the whole strip.
    running.ask(1, 2, Call::Subscribe);
    let mut shown = [running.hear(), running.hear()].map(|message| shown(&message));
    shown.sort();
    assert_eq!(shown, ["last", "wide"]);
    running.call(Call::Input(Input::DialTurn { dial: 5, steps: 1 }));
    assert!(matches!(
        running.hear(),
        ToProvider::DialTurn { dial: 5, .. }
    ));

    // Nothing changes when the deck is free.
    deck.set_problem(None);
    let id = deck.deck_info().id;
    let mut reader = running.reader(1);
    wait_for(|| running.laid_out(&mut reader) == (Some(id.clone()), 9, None));
}

#[test]
fn the_layout_stays_when_the_deck_is_gone_and_after_a_restart() {
    let deck = decks("plus-xl").remove(0);
    let running = Running::start_on(&two_pages(), deck.clone());
    wait(|| is_red(&deck, 0));
    deck.unplug();
    let mut reader = running.reader(1);
    wait_for(|| running.laid_out(&mut reader) == (None, 9, None));
    let path = running.folder.0.join("state.json");
    let state = std::cell::RefCell::new(String::new());
    drop_and_read(running, &path, |saved| {
        assert_eq!(saved["layout"]["columns"], 9);
        *state.borrow_mut() = saved.to_string();
    });

    let running = Running::start_with(&two_pages(), vec![deck], &state.borrow());
    let mut reader = running.reader(1);
    assert_eq!(running.laid_out(&mut reader), (None, 9, None));
}

#[test]
fn a_blocked_deck_does_not_change_the_layout_of_one_that_works() {
    let decks = decks("plus,xl");
    decks[1].set_problem(Some("another program has it"));
    let running = Running::start_with(&two_pages(), decks.clone(), "{}");
    wait(|| is_red(&decks[0], 0));
    let mut reader = running.reader(1);
    let own = Some("simulated".to_owned());
    assert_eq!(running.laid_out(&mut reader), (own, 4, None));
}

#[test]
fn the_first_start_has_the_layout_of_a_plus() {
    let deck = decks("xl").remove(0);
    deck.unplug();
    let nonsense = LAST_WAS_XL.replace("96", "9999999");
    for state in ["{}", &nonsense] {
        let running = Running::start_with(&two_pages(), vec![deck.clone()], state);
        let mut reader = running.reader(1);
        assert_eq!(running.laid_out(&mut reader), (None, 4, None), "{state}");
    }
}

/// Like `wait`, for what has to be asked for.
#[track_caller]
fn wait_for(mut what: impl FnMut() -> bool) {
    let start = Instant::now();
    while !what() {
        assert!(start.elapsed() < PATIENCE, "it took too long");
        std::thread::sleep(Duration::from_millis(5));
    }
}
