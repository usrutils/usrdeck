// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Several widgets in one place that change when somebody presses it.

use usrdeck_core::model::{Extra, Link};

use super::*;

fn blue(id: &str) -> Item {
    let mut item = item(id, "fake/key");
    item.look.background = Some("blue".into());
    item
}

fn wide(item: Item, dials: &[u8]) -> Slide {
    Slide {
        strip: vec![Widget {
            x: 400,
            width: 400,
            dials: dials.into(),
            item,
        }],
        ..Slide::default()
    }
}

fn on_key(item: Item) -> Slide {
    Slide {
        keys: [(1, item)].into(),
        ..Slide::default()
    }
}

/// Key 1 and the right half of the strip have a red and a blue widget. Only the first one on the
/// strip has a dial and a link, and it has a press of its own.
fn page() -> Page {
    let mut red = item("wide-red", "fake/widget");
    red.links = vec![Link::Key(5)];
    red.extras = vec![Extra {
        when: Gesture::Press,
        item: item("mute", "fake/extra"),
    }];
    let show = Show {
        change: Change {
            kind: ChangeKind::None,
            ms: 0,
        },
        ..Show::default()
    };
    Page {
        shows: vec![
            Show {
                id: "key".into(),
                keys: vec![1],
                changes_on: vec![Gesture::Press],
                slides: vec![on_key(item("red", "fake/key")), on_key(blue("blue"))],
                ..show.clone()
            },
            Show {
                id: "wide".into(),
                strip: Some(Stretch { x: 400, width: 400 }),
                changes_on: vec![Gesture::Press, Gesture::Tap],
                slides: vec![wide(red, &[3]), wide(blue("wide-blue"), &[])],
                ..show
            },
        ],
        ..on_keys(&[(0, "fixed")])
    }
}

fn start(profile: &Profile) -> Running {
    let running = Running::start(profile);
    running.key_becomes(1, RED);
    running.strip_becomes(500, RED);
    running
}

impl Running {
    fn press_key(&self, key: u8) {
        self.deck.input(Input::KeyDown { key });
        self.deck.input(Input::KeyUp { key });
    }

    fn press_dial(&self, dial: u8) {
        self.deck.input(Input::DialDown { dial });
        self.deck.input(Input::DialUp { dial });
    }

    fn tap_at(&self, x: u32, long: bool) {
        self.deck.input(Input::Tap { x, y: 50, long });
    }

    /// Every input that a widget got until now. A press of key 0 goes the same way behind them, so
    /// all of them are there when it arrives, however long the daemon was busy before.
    fn inputs(&self) -> Vec<ToProvider> {
        self.press_key(0);
        let mut inputs = Vec::new();
        loop {
            use ToProvider::{DialDown, DialTurn, DialUp, KeyDown, KeyUp, Tap};
            match self.hear() {
                KeyDown { item } if item == "fixed" => {}
                KeyUp { item } if item == "fixed" => return inputs,
                message @ (DialDown { .. }
                | DialTurn { .. }
                | DialUp { .. }
                | KeyDown { .. }
                | KeyUp { .. }
                | Tap { .. }) => inputs.push(message),
                _ => {}
            }
        }
    }
}

#[test]
fn a_key_goes_around_and_the_widgets_do_not_hear_it() {
    let running = start(&profile(vec![page()]));
    running.press_key(1);
    running.key_becomes(1, BLUE);
    running.press_key(1);
    running.key_becomes(1, RED);
    assert_eq!(running.inputs(), []);
}

#[test]
fn turning_a_dial_goes_to_the_widget_that_is_shown() {
    let running = start(&profile(vec![page()]));
    let turns = |wanted: &str| {
        running.deck.input(Input::DialTurn { dial: 3, steps: 1 });
        let inputs = running.inputs();
        assert!(
            matches!(&inputs[..], [ToProvider::DialTurn { item, .. }] if item == wanted),
            "{inputs:?}"
        );
    };
    turns("wide-red");
    running.press_dial(3);
    running.strip_becomes(500, BLUE);
    // It shares the dial of the first one.
    turns("wide-blue");
    running.press_dial(3);
    running.strip_becomes(500, RED);
    // The linked key does the same, on both.
    running.press_key(5);
    running.strip_becomes(500, BLUE);
    running.press_key(5);
    running.strip_becomes(500, RED);
    assert_eq!(running.inputs(), []);
}

#[test]
fn a_tap_changes_it_and_holding_is_for_the_widget() {
    let running = start(&profile(vec![page()]));
    running.tap_at(600, false);
    running.strip_becomes(500, BLUE);
    running.tap_at(600, true);
    let inputs = running.inputs();
    assert!(
        matches!(&inputs[..], [ToProvider::Tap { item, long: true, .. }] if item == "wide-blue")
    );

    // Only the press, so the widget keeps its taps.
    let mut pages = profile(vec![page()]);
    pages.pages[0].shows[1].changes_on = vec![Gesture::Press];
    running.call(Call::SaveProfile(pages.clone()));
    // At once: it waits for the new page and does not get lost.
    running.tap_at(600, false);
    let inputs = running.inputs();
    assert_eq!(running.saved(), pages);
    assert!(
        matches!(&inputs[..], [ToProvider::Tap { item, long: false, .. }] if item == "wide-blue"),
        "{inputs:?}"
    );
}

#[test]
fn one_widget_alone_keeps_its_press() {
    let mut pages = profile(vec![page()]);
    pages.pages[0].shows[0].slides.truncate(1);
    pages.pages[0].shows[1].slides.truncate(1);
    let running = start(&pages);
    running.press_key(1);
    running.press_dial(3);
    let inputs = running.inputs();
    assert!(
        matches!(
            &inputs[..],
            [
                ToProvider::KeyDown { item: key, .. },
                ToProvider::KeyUp { .. },
                ToProvider::DialDown { item: mute, .. },
                ToProvider::DialUp { .. },
            ] if key == "red" && mute == "mute"
        ),
        "{inputs:?}"
    );
}

#[test]
fn a_turn_while_pressed_does_not_change_it() {
    let mut pages = profile(vec![page()]);
    let Slide { strip, .. } = &mut pages.pages[0].shows[1].slides[0];
    strip[0].item.extras = vec![Extra {
        when: Gesture::TurnPressed,
        item: item("seek", "fake/extra"),
    }];
    let running = start(&pages);
    running.deck.input(Input::DialDown { dial: 3 });
    running.deck.input(Input::DialTurn { dial: 3, steps: 1 });
    running.deck.input(Input::DialUp { dial: 3 });
    let inputs = running.inputs();
    assert!(matches!(&inputs[..], [ToProvider::DialTurn { item, .. }] if item == "seek"));
    running.strip_becomes(500, RED);
    running.press_dial(3);
    running.strip_becomes(500, BLUE);
}

#[test]
fn it_works_in_a_folder_and_when_pinned() {
    let mut folder = page();
    folder.parent = Some("page-0".into());
    let pinned = folder.shows.remove(0);
    let mut pages = profile(vec![on_keys(&[(0, "a")]), folder]);
    pages.pinned.shows = vec![pinned];
    let running = Running::start(&pages);
    running.command(Command::Page {
        id: "page-1".into(),
    });
    running.strip_becomes(500, RED);
    running.press_dial(3);
    running.strip_becomes(500, BLUE);
    running.press_key(1);
    running.key_becomes(1, BLUE);
}

#[test]
fn the_chosen_widget_is_there_after_a_start() {
    let mut pages = profile(vec![page()]);
    pages.pages[0].shows[1].every = Some(3600);
    let running = start(&pages);
    running.press_key(1);
    running.press_dial(3);
    running.key_becomes(1, BLUE);
    running.strip_becomes(500, BLUE);
    let read = |running: &Running| {
        fs::read_to_string(running.folder.0.join("state.json")).unwrap_or_default()
    };
    wait(|| read(&running).contains(r#""key""#));
    let state = read(&running);
    // This one changes by itself.
    assert!(!state.contains(r#""wide""#), "{state}");
    assert_eq!(running.saved(), pages);
    drop(running);

    let running = Running::start_with(&pages, vec![Simulated::default()], &state);
    running.key_becomes(1, BLUE);
    running.strip_becomes(500, RED);
    running.press_key(1);
    running.key_becomes(1, RED);
    wait(|| !read(&running).contains(r#""key""#));
}

#[test]
fn each_deck_changes_its_own() {
    let decks = Simulated::several("plus,plus").unwrap();
    let running = Running::start_with(&profile(vec![page()]), decks.clone(), "{}");
    let color = |deck: &Simulated| deck.key(1).map(|key| *key.get_pixel(60, 60));
    wait(|| decks.iter().all(|deck| color(deck) == Some(RED)));
    decks[1].input(Input::KeyDown { key: 1 });
    wait(|| color(&decks[1]) == Some(BLUE));
    assert_eq!(color(&decks[0]), Some(RED));
    drop(running);
}
