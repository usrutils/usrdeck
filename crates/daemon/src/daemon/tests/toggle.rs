// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A slideshow whose press also runs the action, with "off" on the first slide.

use usrdeck_core::model::{Extra, Link};
use usrdeck_core::show::Runs;

use super::*;

/// Longer than a long press.
const HELD: Duration = Duration::from_millis(700);

/// On is blue. Key 1 is a toggle, and so is the right half of the strip with the last dial.
fn page(runs: Runs) -> Page {
    let toggle = |id: &str, slide| {
        let mut show = Show::toggle(slide, || format!("{id}-on"));
        for item in show.slides[1].items_mut() {
            item.look.background = Some("blue".into());
        }
        Show {
            id: id.into(),
            runs,
            ..show
        }
    };
    let key = Slide {
        keys: [(1, item("key-off", "fake/key"))].into(),
        ..Slide::default()
    };
    let wide = Slide {
        strip: vec![widget("wide-off", 400, 400, &[3])],
        ..Slide::default()
    };
    Page {
        shows: vec![toggle("key", key), toggle("wide", wide)],
        ..on_keys(&[(0, "fixed")])
    }
}

fn start(profile: &Profile) -> Running {
    let running = Running::start(profile);
    running.key_becomes(1, RED);
    running.strip_becomes(500, RED);
    running
}

/// What the items got, such as `down key-off`.
fn inputs(running: &Running) -> Vec<String> {
    let mut inputs = Vec::new();
    while let Ok(message) = running.heard.recv_timeout(Duration::from_millis(80)) {
        inputs.push(match message {
            ToProvider::KeyDown { item } => format!("down {item}"),
            ToProvider::KeyUp { item } => format!("up {item}"),
            ToProvider::DialDown { item, .. } => format!("dial down {item}"),
            ToProvider::DialUp { item, .. } => format!("dial up {item}"),
            ToProvider::DialTurn { item, .. } => format!("turn {item}"),
            ToProvider::Tap { item, long, .. } => format!("tap {item} {long}"),
            _ => continue,
        });
    }
    inputs
}

#[test]
fn a_short_press_runs_the_action_and_changes() {
    let running = start(&profile(vec![page(Runs::Short)]));
    running.deck.input(Input::KeyDown { key: 1 });
    // It could still get long.
    assert_eq!(inputs(&running), [""; 0]);
    running.deck.input(Input::KeyUp { key: 1 });
    running.key_becomes(1, BLUE);
    assert_eq!(inputs(&running), ["down key-off", "up key-off"]);
    running.deck.input(Input::KeyDown { key: 1 });
    running.deck.input(Input::KeyUp { key: 1 });
    running.key_becomes(1, RED);
    assert_eq!(inputs(&running), ["down key-on", "up key-on"]);
}

#[test]
fn a_long_press_changes_at_once_and_runs_nothing() {
    let running = start(&profile(vec![page(Runs::Short)]));
    running.deck.input(Input::KeyDown { key: 1 });
    // While it is still down.
    running.key_becomes(1, BLUE);
    std::thread::sleep(HELD);
    running.deck.input(Input::KeyUp { key: 1 });
    assert_eq!(inputs(&running), [""; 0]);
    running.key_becomes(1, BLUE);
    // The next short one is as always.
    running.deck.input(Input::KeyDown { key: 1 });
    running.deck.input(Input::KeyUp { key: 1 });
    running.key_becomes(1, RED);
    assert_eq!(inputs(&running), ["down key-on", "up key-on"]);
}

#[test]
fn a_dial_and_a_finger_do_the_same() {
    let running = start(&profile(vec![page(Runs::Short)]));
    running.deck.input(Input::DialDown { dial: 3 });
    running.deck.input(Input::DialUp { dial: 3 });
    running.strip_becomes(500, BLUE);
    assert_eq!(inputs(&running), ["dial down wide-off", "dial up wide-off"]);
    running.deck.input(Input::DialDown { dial: 3 });
    running.strip_becomes(500, RED);
    running.deck.input(Input::DialUp { dial: 3 });
    // Turned while it is down, it is no press at all.
    running.deck.input(Input::DialDown { dial: 3 });
    running.deck.input(Input::DialTurn { dial: 3, steps: 1 });
    running.deck.input(Input::DialUp { dial: 3 });
    assert_eq!(inputs(&running), ["turn wide-off"]);
    running.strip_becomes(500, RED);

    let tap = |long| {
        running.deck.input(Input::Tap {
            x: 600,
            y: 50,
            long,
        })
    };
    tap(false);
    running.strip_becomes(500, BLUE);
    assert_eq!(inputs(&running), ["tap wide-off false"]);
    tap(true);
    running.strip_becomes(500, RED);
    assert_eq!(inputs(&running), [""; 0]);
}

#[test]
fn a_page_change_while_it_is_held_ends_it() {
    let mut pages = profile(vec![page(Runs::Short), on_keys(&[(1, "other")])]);
    pages.pages[1].keys.get_mut(&1).unwrap().look.background = Some("blue".into());
    let running = start(&pages);
    running.deck.input(Input::KeyDown { key: 1 });
    running.command(Command::NextPage);
    running.key_becomes(1, BLUE);
    std::thread::sleep(HELD);
    running.deck.input(Input::KeyUp { key: 1 });
    // And one that ends before it was long.
    running.command(Command::PreviousPage);
    running.key_becomes(1, RED);
    running.deck.input(Input::KeyDown { key: 1 });
    running.command(Command::NextPage);
    running.key_becomes(1, BLUE);
    running.deck.input(Input::KeyUp { key: 1 });
    assert_eq!(inputs(&running), [""; 0]);
    running.command(Command::PreviousPage);
    running.key_becomes(1, RED);
}

#[test]
fn it_can_hold_the_action_as_long_as_the_key() {
    let running = start(&profile(vec![page(Runs::Held)]));
    running.deck.input(Input::KeyDown { key: 1 });
    std::thread::sleep(HELD);
    assert_eq!(inputs(&running), ["down key-off"]);
    running.key_becomes(1, RED);
    running.deck.input(Input::KeyUp { key: 1 });
    running.key_becomes(1, BLUE);
    assert_eq!(inputs(&running), ["up key-off"]);
    running.deck.input(Input::DialDown { dial: 3 });
    running.deck.input(Input::DialUp { dial: 3 });
    running.strip_becomes(500, BLUE);
    assert_eq!(inputs(&running), ["dial down wide-off", "dial up wide-off"]);
}

#[test]
fn without_an_action_it_still_changes() {
    let mut page = page(Runs::Short);
    for item in page.shows[0].slides.iter_mut().flat_map(Slide::items_mut) {
        item.action.clear();
    }
    let running = Running::start(&profile(vec![page]));
    running.strip_becomes(500, RED);
    running.deck.input(Input::KeyDown { key: 1 });
    running.deck.input(Input::KeyUp { key: 1 });
    running.key_becomes(1, BLUE);
    assert_eq!(inputs(&running), [""; 0]);
}

#[test]
fn own_actions_the_menu_and_links_go_with_it() {
    let mut page = page(Runs::Short);
    let off = &mut page.shows[1].slides[0].strip[0].item;
    off.extras = vec![Extra {
        when: Gesture::Press,
        item: item("own", "fake/extra"),
    }];
    off.menu = Some(Menu {
        left: Some(Box::new(item("left", "fake/extra"))),
        right: None,
    });
    off.links = vec![Link::Key(5)];
    page.shows[0].slides[0].keys.get_mut(&1).unwrap().links = vec![Link::Dial(0)];
    let running = start(&profile(vec![page]));
    // A long touch opens the menu, and its middle closes it.
    let tap = |long| {
        running.deck.input(Input::Tap {
            x: 600,
            y: 50,
            long,
        })
    };
    tap(true);
    std::thread::sleep(Duration::from_millis(100));
    tap(false);
    running.strip_becomes(500, RED);
    assert_eq!(inputs(&running), [""; 0]);
    running.deck.input(Input::KeyDown { key: 5 });
    running.deck.input(Input::KeyUp { key: 5 });
    running.strip_becomes(500, BLUE);
    assert_eq!(inputs(&running), ["dial down own", "dial up own"]);
    running.deck.input(Input::DialDown { dial: 0 });
    running.deck.input(Input::DialUp { dial: 0 });
    running.key_becomes(1, BLUE);
    assert_eq!(inputs(&running), ["dial down key-off", "dial up key-off"]);
}
