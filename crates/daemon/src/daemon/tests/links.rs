// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Keys that use a free dial, and widgets that use a free key.

use usrdeck_core::model::{Extra, Link};

use super::*;

fn linked(id: &str, link: Link) -> Item {
    Item {
        links: vec![link],
        ..item(id, "fake/key")
    }
}

/// The dials 0 and 1 belong to the widget, and nothing has the dials 2 and 3.
fn pages() -> Profile {
    let mut first = on_keys(&[(1, "plain")]);
    first.keys.insert(0, linked("timer", Link::Dial(2)));
    let mut song = widget("song", 0, 400, &[1]);
    song.item.links = vec![Link::Key(5)];
    first.strip = vec![song];
    profile(vec![first, on_keys(&[(0, "b")])])
}

fn start(profile: &Profile) -> Running {
    let running = Running::start(profile);
    running.strip_becomes(200, RED);
    running
}

impl Running {
    /// The next message that is about input.
    #[track_caller]
    fn gets(&self) -> ToProvider {
        loop {
            match self.hear() {
                ToProvider::Show { .. }
                | ToProvider::Hide { .. }
                | ToProvider::Away { .. }
                | ToProvider::Settings { .. } => {}
                message => return message,
            }
        }
    }

    #[track_caller]
    fn gets_nothing(&self) {
        while let Ok(message) = self.heard.recv_timeout(Duration::from_millis(60)) {
            let is_input = matches!(
                message,
                ToProvider::KeyDown { .. } | ToProvider::DialDown { .. }
            );
            assert!(!is_input, "{message:?}");
        }
    }

    fn change(&self, change: impl Fn(&mut Profile)) {
        let mut new = pages();
        change(&mut new);
        self.call(Call::SaveProfile(new));
    }
}

fn down(item: &str, dial: u8) -> ToProvider {
    let item = item.into();
    ToProvider::DialDown { item, dial }
}

fn up(item: &str, dial: u8) -> ToProvider {
    let item = item.into();
    ToProvider::DialUp { item, dial }
}

fn turn(item: &str, dial: u8, pressed: bool) -> ToProvider {
    ToProvider::DialTurn {
        item: item.into(),
        dial,
        steps: 1,
        pressed,
    }
}

#[test]
fn a_free_dial_works_for_the_key() {
    let running = start(&pages());
    let input = |input| running.deck.input(input);
    input(Input::DialDown { dial: 2 });
    input(Input::DialTurn { dial: 2, steps: 1 });
    input(Input::DialUp { dial: 2 });
    let all = [down("timer", 2), turn("timer", 2, true), up("timer", 2)];
    assert_eq!([running.gets(), running.gets(), running.gets()], all);
    // Nobody wants this one.
    input(Input::DialTurn { dial: 3, steps: 1 });
    // The key itself stays as it is.
    input(Input::KeyDown { key: 0 });
    let pressed = running.gets();
    assert!(matches!(pressed, ToProvider::KeyDown { item } if item == "timer"));

    // What is on the dial itself wins, a widget or an item.
    running.change(|new| new.pages[0].strip[0].dials = vec![1, 2]);
    std::thread::sleep(Duration::from_millis(50));
    input(Input::DialTurn { dial: 2, steps: 1 });
    assert_eq!(running.gets(), turn("song", 2, false));
    running.change(|new| {
        let own = item("own", "fake/dial");
        new.pinned.dials.insert(2, own);
    });
    std::thread::sleep(Duration::from_millis(50));
    input(Input::DialTurn { dial: 2, steps: 1 });
    assert_eq!(running.gets(), turn("own", 2, false));
}

#[test]
fn the_first_key_wins_and_can_have_extras() {
    let mut pages = pages();
    let keys = &mut pages.pages[0].keys;
    keys.insert(3, linked("late", Link::Dial(2)));
    keys.get_mut(&0).unwrap().extras = vec![Extra {
        when: Gesture::Turn,
        item: item("volume", "fake/extra"),
    }];
    let running = start(&pages);
    running.deck.input(Input::DialTurn { dial: 2, steps: 1 });
    assert_eq!(running.gets(), turn("volume", 2, false));
    running.deck.input(Input::DialDown { dial: 2 });
    assert_eq!(running.gets(), down("timer", 2));
}

#[test]
fn a_free_key_works_like_the_dial_of_the_widget() {
    let running = start(&pages());
    let input = |input| running.deck.input(input);
    // It is held as long as the key.
    input(Input::KeyDown { key: 5 });
    assert_eq!(running.gets(), down("song", 0));
    running.hears_nothing();
    input(Input::KeyUp { key: 5 });
    assert_eq!(running.gets(), up("song", 0));

    // A page that goes away lets go, and the key does nothing on the next one.
    input(Input::KeyDown { key: 5 });
    assert_eq!(running.gets(), down("song", 0));
    running.command(Command::NextPage);
    assert_eq!(running.gets(), up("song", 0));
    input(Input::KeyUp { key: 5 });
    input(Input::KeyDown { key: 5 });
    running.key_becomes(0, RED);
    running.gets_nothing();
}

#[test]
fn a_key_that_only_shows_something_is_free() {
    let running = start(&pages());
    let action = |id: &str, ignores_press| ActionInfo {
        id: id.into(),
        name: id.into(),
        category: String::new(),
        note: String::new(),
        icon: "ph-bold:play".into(),
        places: vec![Place::Key, Place::Strip],
        width: 200,
        fields: vec![],
        settings_page: None,
        help: None,
        menu: None,
        ignores_press,
        turns_pressed: false,
        presses_twice: None,
        spans_keys: false,
    };
    let actions = vec![
        action("fake/key", false),
        action("fake/widget", false),
        action("fake/clock", true),
    ];
    let message = FromProvider::Actions { actions };
    running.outbox.send(("fake".into(), message)).unwrap();
    // Empty, so it shows what it does.
    running.key_becomes(5, SHAPES);
    let press = || {
        std::thread::sleep(Duration::from_millis(50));
        running.deck.input(Input::KeyDown { key: 5 });
        running.deck.input(Input::KeyUp { key: 5 });
        [running.gets(), running.gets()]
    };
    let with = |action: &'static str| {
        running.change(move |new| {
            let mut own = item("own", action);
            own.look.background = Some("blue".into());
            new.pages[0].keys.insert(5, own);
        });
        running.key_becomes(5, BLUE);
    };
    // The look stays its own.
    with("fake/clock");
    assert_eq!(press(), [down("song", 0), up("song", 0)]);
    // Without an action it has only a look.
    with("");
    assert_eq!(press(), [down("song", 0), up("song", 0)]);
    with("fake/key");
    let [down, up] = press();
    assert!(matches!(down, ToProvider::KeyDown { item } if item == "own"));
    assert!(matches!(up, ToProvider::KeyUp { item } if item == "own"));
    // And without a link there is nothing to show.
    running.change(|new| new.pages[0].strip[0].item.links.clear());
    running.key_becomes(5, BLACK);
}

#[test]
fn each_deck_uses_what_it_has() {
    // One without dials, and two that show the same page.
    let decks = Simulated::several("plus,plus-xl,mk2").unwrap();
    let running = Running::start_with(&pages(), decks.clone(), "{}");
    let is_red = |deck: &Simulated| *deck.key(0).unwrap().get_pixel(30, 30) == RED;
    wait(|| {
        decks
            .iter()
            .all(|deck| deck.key(0).is_some() && is_red(deck))
    });
    decks[1].input(Input::DialDown { dial: 2 });
    assert_eq!(running.gets(), down("timer~2", 2));
    decks[0].input(Input::DialTurn { dial: 2, steps: 1 });
    assert_eq!(running.gets(), turn("timer", 2, false));
    decks[1].unplug();
    assert_eq!(running.gets(), up("timer~2", 2));
    // The widget has no place here, so the key does nothing.
    decks[2].input(Input::KeyDown { key: 5 });
    running.gets_nothing();
}

#[test]
fn only_the_open_slide_uses_its_links() {
    let mut profile = slideshow(None, ChangeKind::None);
    let slides = &mut profile.pages[0].shows[0].slides;
    slides[0].keys.get_mut(&1).unwrap().links = vec![Link::Dial(1)];
    slides[1].strip[0].item.links = vec![Link::Key(6)];
    let running = Running::start(&profile);
    running.key_becomes(1, RED);
    running.deck.input(Input::DialDown { dial: 1 });
    assert_eq!(running.gets(), down("a", 1));
    // The next slide does not have it.
    running.command(Command::NextSlide { show: None });
    assert_eq!(running.gets(), up("a", 1));
    running.deck.input(Input::DialUp { dial: 1 });
    running.deck.input(Input::DialDown { dial: 1 });
    running.deck.input(Input::KeyDown { key: 6 });
    assert_eq!(running.gets(), down("d", 2));
}

#[test]
fn a_dial_can_do_something_else_while_it_is_held_down() {
    let mut pages = pages();
    let extra = |when, id: &str| Extra {
        when,
        item: item(id, "fake/extra"),
    };
    let song = &mut pages.pages[0].strip[0].item;
    song.extras = vec![
        extra(Gesture::Press, "press"),
        extra(Gesture::Turn, "volume"),
    ];
    let running = start(&pages);
    let input = |input| running.deck.input(input);
    // Without anything for it, it is a press and a turn as always.
    input(Input::DialDown { dial: 1 });
    assert_eq!(running.gets(), down("press", 1));
    input(Input::DialTurn { dial: 1, steps: 1 });
    assert_eq!(running.gets(), turn("volume", 1, true));
    input(Input::DialUp { dial: 1 });
    assert_eq!(running.gets(), up("press", 1));

    running.change(|new| {
        let song = &mut new.pages[0].strip[0].item;
        song.extras = vec![
            extra(Gesture::Press, "press"),
            extra(Gesture::Turn, "volume"),
            extra(Gesture::TurnPressed, "seek"),
        ];
    });
    std::thread::sleep(Duration::from_millis(100));
    // A press waits for the release, and is none after a turn.
    input(Input::DialDown { dial: 1 });
    running.gets_nothing();
    input(Input::DialUp { dial: 1 });
    assert_eq!(running.gets(), down("press", 1));
    assert_eq!(running.gets(), up("press", 1));
    input(Input::DialDown { dial: 1 });
    input(Input::DialTurn { dial: 1, steps: 1 });
    assert_eq!(running.gets(), turn("seek", 1, true));
    input(Input::DialUp { dial: 1 });
    running.gets_nothing();
    input(Input::DialTurn { dial: 1, steps: 1 });
    assert_eq!(running.gets(), turn("volume", 1, false));

    // A page that goes away is no release.
    input(Input::DialDown { dial: 1 });
    running.command(Command::NextPage);
    running.gets_nothing();
}

#[test]
fn an_action_can_keep_the_turns_of_a_pressed_dial() {
    let mut pages = pages();
    let song = &mut pages.pages[0].strip[0].item;
    song.extras = vec![Extra {
        when: Gesture::Turn,
        item: item("volume", "fake/extra"),
    }];
    let song = song.action.clone();
    let running = start(&pages);
    let action = |id: &str, turns_pressed| ActionInfo {
        id: id.into(),
        name: id.into(),
        category: String::new(),
        note: String::new(),
        icon: "ph-bold:play".into(),
        places: vec![Place::Strip],
        width: 200,
        fields: vec![],
        settings_page: None,
        help: None,
        menu: None,
        ignores_press: false,
        turns_pressed,
        presses_twice: None,
        spans_keys: false,
    };
    let actions = vec![action(&song, true), action("fake/extra", false)];
    let message = FromProvider::Actions { actions };
    running.outbox.send(("fake".into(), message)).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    let input = |input| running.deck.input(input);
    input(Input::DialDown { dial: 1 });
    // It decides itself what a press is.
    assert_eq!(running.gets(), down("song", 1));
    input(Input::DialTurn { dial: 1, steps: 2 });
    let mut wanted = turn("song", 1, true);
    if let ToProvider::DialTurn { steps, .. } = &mut wanted {
        *steps = 2;
    }
    assert_eq!(running.gets(), wanted);
    input(Input::DialUp { dial: 1 });
    assert_eq!(running.gets(), up("song", 1));
    input(Input::DialTurn { dial: 1, steps: 1 });
    assert_eq!(running.gets(), turn("volume", 1, false));
}
