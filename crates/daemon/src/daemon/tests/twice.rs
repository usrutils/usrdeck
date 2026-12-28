// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Double presses, and single ones where a double one would do something else.

use usrdeck_core::action::PressesTwice;
use usrdeck_core::model::{Extra, Link};

use super::*;

/// Shorter than the time that a single press waits.
const SOON: Duration = Duration::from_millis(100);

fn twice(id: &str) -> Vec<Extra> {
    vec![Extra {
        when: Gesture::PressTwice,
        item: item(id, "fake/extra"),
    }]
}

/// Key 0, dial 1 and the widget with dial 3 have something for a double press. Key 1 and dial 0
/// have nothing, and key 5 is linked to the widget.
fn start(pages: Vec<Page>) -> Running {
    let items = pages[0].keys.len() + pages[0].dials.len() + pages[0].strip.len();
    let running = Running::start(&profile(pages));
    // Silence alone does not say that all of them are there, when the computer is busy.
    let mut shown = 0;
    while shown < items {
        let message = running.heard.recv_timeout(Duration::from_secs(20));
        shown += usize::from(matches!(message.unwrap(), ToProvider::Show { .. }));
    }
    while running.heard.recv_timeout(SOON).is_ok() {}
    running
}

fn page() -> Page {
    let mut page = on_keys(&[(0, "key"), (1, "plain")]);
    page.keys.get_mut(&0).unwrap().extras = twice("key-twice");
    page.dials = [
        (0, item("plain-dial", "fake/dial")),
        (1, item("dial", "fake/dial")),
    ]
    .into();
    page.dials.get_mut(&1).unwrap().extras = twice("dial-twice");
    let mut wide = widget("wide", 400, 200, &[3]);
    wide.item.extras = twice("wide-twice");
    wide.item.links = vec![Link::Key(5)];
    page.strip = vec![wide];
    page
}

fn down(item: &str, dial: u8) -> ToProvider {
    let item = item.into();
    ToProvider::DialDown { item, dial }
}

fn up(item: &str, dial: u8) -> ToProvider {
    let item = item.into();
    ToProvider::DialUp { item, dial }
}

fn key_down(item: &str) -> ToProvider {
    ToProvider::KeyDown { item: item.into() }
}

fn key_up(item: &str) -> ToProvider {
    ToProvider::KeyUp { item: item.into() }
}

fn on_key(key: u8) -> [Input; 2] {
    [Input::KeyDown { key }, Input::KeyUp { key }]
}

fn on_dial(dial: u8) -> [Input; 2] {
    [Input::DialDown { dial }, Input::DialUp { dial }]
}

fn tap(x: u32, long: bool) -> Input {
    Input::Tap { x, y: 50, long }
}

impl Running {
    fn use_deck(&self, inputs: &[Input]) {
        inputs.iter().for_each(|input| self.deck.input(*input));
    }

    #[track_caller]
    fn hears_all(&self, messages: &[ToProvider]) {
        for message in messages {
            assert_eq!(self.hear(), *message);
        }
    }

    /// Longer than a single press waits.
    #[track_caller]
    fn hears_no_more(&self) {
        let more = self.heard.recv_timeout(Duration::from_millis(400));
        assert!(more.is_err(), "{more:?}");
    }
}

#[test]
fn a_double_press_starts_its_own_action() {
    let running = start(vec![page()]);
    running.use_deck(&[on_key(0), on_key(0)].concat());
    running.hears_all(&[down("key-twice", 0), up("key-twice", 0)]);
    running.use_deck(&[on_dial(1), on_dial(1)].concat());
    running.hears_all(&[down("dial-twice", 1), up("dial-twice", 1)]);
    // By dial, by the linked key and by finger.
    running.use_deck(&[on_dial(3), on_dial(3)].concat());
    running.hears_all(&[down("wide-twice", 2), up("wide-twice", 2)]);
    running.use_deck(&[on_key(5), on_key(5)].concat());
    running.hears_all(&[down("wide-twice", 2), up("wide-twice", 2)]);
    running.use_deck(&[tap(410, false), tap(590, false)]);
    running.hears_all(&[down("wide-twice", 2), up("wide-twice", 2)]);
    running.hears_no_more();
    // The third press starts from the beginning.
    running.use_deck(&[on_key(0), on_key(0), on_key(0)].concat());
    running.hears_all(&[down("key-twice", 0), up("key-twice", 0)]);
    running.hears_all(&[key_down("key"), key_up("key")]);
}

/// Any of the keys that an item covers.
#[test]
fn a_double_press_works_on_every_covered_key() {
    let mut page = page();
    page.keys.remove(&1);
    page.keys.get_mut(&0).unwrap().size.columns = 2;
    let running = start(vec![page]);
    running.use_deck(&[on_key(1), on_key(1)].concat());
    running.hears_all(&[down("key-twice", 0), up("key-twice", 0)]);
}

#[test]
fn a_single_press_waits_only_where_it_has_to() {
    let running = start(vec![page()]);
    let start = Instant::now();
    running.use_deck(&on_key(1));
    running.hears_all(&[key_down("plain"), key_up("plain")]);
    running.use_deck(&on_dial(0));
    running.hears_all(&[down("plain-dial", 0), up("plain-dial", 0)]);
    running.use_deck(&[tap(410, true)]);
    assert!(matches!(running.hear(), ToProvider::Tap { long: true, .. }));
    assert!(start.elapsed() < Duration::from_millis(200));

    for inputs in [&on_key(0)[..], &on_dial(1), &[tap(410, false)]] {
        let start = Instant::now();
        running.use_deck(inputs);
        let first = running.hear();
        assert!(start.elapsed() >= Duration::from_millis(240), "{first:?}");
        if inputs.len() == 2 {
            running.hear();
        }
    }
    running.hears_no_more();
}

#[test]
fn a_press_that_somebody_holds_is_a_hold() {
    let running = start(vec![page()]);
    running.use_deck(&[Input::KeyDown { key: 0 }]);
    running.hears_all(&[key_down("key")]);
    running.hears_no_more();
    running.use_deck(&[Input::KeyUp { key: 0 }]);
    running.hears_all(&[key_up("key")]);
    // The next one is no second press.
    running.use_deck(&on_key(0));
    running.hears_all(&[key_down("key"), key_up("key")]);
}

#[test]
fn what_comes_after_a_press_finds_it_done() {
    let running = start(vec![page()]);
    running.use_deck(&[Input::DialDown { dial: 1 }]);
    running.use_deck(&[Input::DialTurn { dial: 1, steps: 1 }]);
    running.hears_all(&[down("dial", 1)]);
    assert!(matches!(
        running.hear(),
        ToProvider::DialTurn { pressed: true, .. }
    ));
    running.use_deck(&[Input::DialUp { dial: 1 }]);
    // The settings from the turn come back as well.
    while running.hear() != up("dial", 1) {}

    running.use_deck(&[on_key(0), on_key(1)].concat());
    running.hears_all(&[key_down("key"), key_up("key")]);
    running.hears_all(&[key_down("plain"), key_up("plain")]);
}

#[test]
fn a_press_does_not_reach_another_page() {
    let mut second = on_keys(&[(0, "other")]);
    second.keys.get_mut(&0).unwrap().extras = twice("other-twice");
    let running = start(vec![page(), second]);
    running.use_deck(&on_key(0));
    running.command(Command::NextPage);
    let mut heard = Vec::new();
    while let Ok(message) = running.heard.recv_timeout(Duration::from_millis(400)) {
        heard.push(message);
    }
    let is_press = |message: &ToProvider| {
        matches!(
            message,
            ToProvider::KeyDown { .. } | ToProvider::DialDown { .. }
        )
    };
    assert!(!heard.iter().any(is_press), "{heard:?}");
}

#[test]
fn an_action_can_take_it_itself() {
    let mut page = page();
    // This one is off.
    let mut off = item("off", &page.keys[&1].action);
    off.settings = json!({ "large": "off" });
    page.keys.insert(2, off);
    let own = page.keys[&1].action.clone();
    let running = start(vec![page]);
    let action = |id: &str, presses_twice: bool| ActionInfo {
        id: id.into(),
        name: id.into(),
        category: String::new(),
        note: String::new(),
        icon: String::new(),
        places: vec![Place::Key],
        width: 200,
        fields: vec![],
        settings_page: None,
        help: None,
        menu: None,
        ignores_press: false,
        turns_pressed: false,
        spans_keys: false,
        presses_twice: presses_twice.then(|| PressesTwice {
            setting: Some("large".into()),
            needs_panel: true,
        }),
    };
    let message = FromProvider::Actions {
        actions: vec![action(&own, true), action("fake/extra", false)],
    };
    running.outbox.send(("fake".into(), message)).unwrap();
    std::thread::sleep(SOON);
    running.use_deck(&[on_key(1), on_key(1)].concat());
    let twice = |item: &str| ToProvider::PressedTwice { item: item.into() };
    running.hears_all(&[twice("plain")]);
    running.use_deck(&[on_key(2), on_key(2)].concat());
    let single = [key_down("off"), key_up("off")];
    running.hears_all(&[single.clone(), single].concat());
    // What the user has added comes first.
    running.use_deck(&[on_key(0), on_key(0)].concat());
    running.hears_all(&[down("key-twice", 0), up("key-twice", 0)]);
    running.hears_no_more();
}

#[test]
fn a_place_that_changes_by_a_press_has_both() {
    let slide = |id: &str| {
        let mut item = item(id, "fake/key");
        item.extras = twice(&format!("{id}-twice"));
        Slide {
            keys: [(2, item)].into(),
            ..Slide::default()
        }
    };
    let mut page = page();
    page.shows = vec![Show {
        id: "show".into(),
        keys: vec![2],
        changes_on: vec![Gesture::Press],
        slides: vec![slide("a"), slide("b")],
        ..Show::default()
    }];
    let running = start(vec![page]);
    running.use_deck(&[on_key(2), on_key(2)].concat());
    running.hears_all(&[down("a-twice", 0), up("a-twice", 0)]);
    running.hears_no_more();
    running.use_deck(&on_key(2));
    let shows =
        |message: ToProvider| matches!(message, ToProvider::Show { item, .. } if item == "b");
    while !shows(running.hear()) {}
}
