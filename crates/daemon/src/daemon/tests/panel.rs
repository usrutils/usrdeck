// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A large control over the strip.

use usrdeck_core::provider::{PanelChange, PanelEvent};

use super::*;

/// A key and a widget, and the key again on the second page.
fn pages() -> Profile {
    let mut first = on_keys(&[(0, "timer"), (1, "other")]);
    first.strip = vec![widget("wide", 0, 800, &[0, 1, 2, 3])];
    profile(vec![first, on_keys(&[(2, "b")])])
}

impl Running {
    fn panel(&self, item: &str, change: PanelChange) {
        let item = item.into();
        let message = FromProvider::Panel { item, change };
        self.outbox.send(("fake".into(), message)).unwrap();
    }

    fn draw_panel(&self, item: &str) {
        let drawing = drawing("blue");
        self.panel(item, PanelChange::Draw { drawing });
    }

    /// The next message, without those about showing.
    #[track_caller]
    fn hears(&self, wanted: ToProvider) {
        loop {
            match self.hear() {
                ToProvider::Show { .. } | ToProvider::Hide { .. } => {}
                message => return assert_eq!(message, wanted),
            }
        }
    }

    #[track_caller]
    fn hears_event(&self, item: &str, event: PanelEvent) {
        let item = item.into();
        self.hears(ToProvider::Panel { item, event });
    }

    /// Presses the first key of a deck and opens the panel of the item there.
    #[track_caller]
    fn open(&self, deck: &Simulated, id: &str) {
        let item = || id.to_owned();
        deck.input(Input::KeyDown { key: 0 });
        self.hears(ToProvider::KeyDown { item: item() });
        deck.input(Input::KeyUp { key: 0 });
        self.hears(ToProvider::KeyUp { item: item() });
        self.panel(id, PanelChange::Open);
        let (width, height) = deck.deck_info().strip.unwrap();
        let dials = deck.deck_info().dials;
        let opened = PanelEvent::Opened {
            width,
            height,
            dials,
        };
        self.hears_event(id, opened);
        self.draw_panel(id);
        wait(|| *deck.strip().get_pixel(width - 1, 50) == BLUE);
    }
}

fn tap(x: u32) -> Input {
    let (y, long) = (50, false);
    Input::Tap { x, y, long }
}

#[test]
fn gets_touches_and_dials_until_it_closes() {
    let running = Running::start(&pages());
    running.strip_becomes(400, RED);
    running.open(&running.deck, "timer");
    // The key keeps its own picture.
    running.key_becomes(0, RED);

    let input = |input| running.deck.input(input);
    let event = |event| running.hears_event("timer", event);
    input(Input::Tap {
        x: 10,
        y: 20,
        long: true,
    });
    event(PanelEvent::Tap {
        x: 10,
        y: 20,
        long: true,
    });
    let (from, to) = ((10, 20), (700, 25));
    input(Input::Swipe { from, to });
    event(PanelEvent::Swipe { from, to });
    // A finger that slipped.
    input(Input::Swipe {
        from: (400, 50),
        to: (410, 45),
    });
    let (x, y, long) = (400, 50, false);
    event(PanelEvent::Tap { x, y, long });
    input(Input::DialTurn { dial: 3, steps: -2 });
    let (dial, steps) = (3, -2);
    let pressed = false;
    event(PanelEvent::Turn {
        dial,
        steps,
        pressed,
    });
    input(Input::DialDown { dial: 1 });
    event(PanelEvent::Press { dial: 1 });
    input(Input::DialTurn { dial: 1, steps: 1 });
    let (dial, steps, pressed) = (1, 1, true);
    event(PanelEvent::Turn {
        dial,
        steps,
        pressed,
    });
    // Keys go on as always, also its own.
    input(Input::KeyDown { key: 0 });
    let item = "timer".to_owned();
    running.hears(ToProvider::KeyDown { item });

    running.panel("timer", PanelChange::Close);
    event(PanelEvent::Closed);
    running.strip_becomes(400, RED);
    // The widget did not get the press of this dial, so it does not get the release.
    input(Input::DialUp { dial: 1 });
    input(tap(400));
    let item = "wide".to_owned();
    running.hears(ToProvider::Tap { item, x, y, long });
}

#[test]
fn only_a_press_opens_it() {
    let running = Running::start(&pages());
    running.strip_becomes(400, RED);
    let refused = |item: &str| {
        running.panel(item, PanelChange::Open);
        loop {
            match running.hear() {
                ToProvider::Panel {
                    event: PanelEvent::Refused { message },
                    ..
                } => return assert!(message.contains("press"), "{message}"),
                ToProvider::Panel { event, .. } => panic!("{event:?}"),
                _ => {}
            }
        }
    };
    refused("timer");
    running.open(&running.deck, "timer");
    // Another item does not take it over, and one press is not enough for two.
    refused("other");
    running.panel("timer", PanelChange::Close);
    running.hears_event("timer", PanelEvent::Closed);
    refused("timer");
    running.draw_panel("timer");
    running.strip_becomes(400, RED);

    // Somebody else cannot open or draw it.
    running.open(&running.deck, "timer");
    let change = PanelChange::Close;
    let item = "timer".to_owned();
    let message = FromProvider::Panel { item, change };
    running.outbox.send(("evil".into(), message)).unwrap();
    running.hears_nothing();
    running.strip_becomes(400, BLUE);
}

#[test]
fn a_deck_without_a_strip_has_none() {
    let decks = Simulated::several("mk2").unwrap();
    let running = Running::start_with(&pages(), decks.clone(), "{}");
    wait(|| decks[0].key(0).is_some());
    decks[0].input(Input::KeyDown { key: 0 });
    let item = "timer".to_owned();
    running.hears(ToProvider::KeyDown { item });
    running.panel("timer", PanelChange::Open);
    let message = "this deck has no touch strip".to_owned();
    running.hears_event("timer", PanelEvent::Refused { message });
}

#[test]
fn it_goes_away_without_a_drawing_and_with_its_page() {
    let running = Running::start(&pages());
    running.strip_becomes(400, RED);
    running.deck.input(Input::KeyDown { key: 0 });
    let item = "timer".to_owned();
    running.hears(ToProvider::KeyDown { item });
    running.panel("timer", PanelChange::Open);
    let (width, height, dials) = (800, 100, 4);
    let opened = PanelEvent::Opened {
        width,
        height,
        dials,
    };
    running.hears_event("timer", opened);
    let start = Instant::now();
    running.hears_event("timer", PanelEvent::Closed);
    assert!(start.elapsed() > Duration::from_millis(700));

    // While the key is down, it may open another one.
    running.deck.input(Input::KeyUp { key: 0 });
    let item = "timer".to_owned();
    running.hears(ToProvider::KeyUp { item });
    running.open(&running.deck, "timer");
    running.command(Command::NextPage);
    running.hears_event("timer", PanelEvent::Closed);
    running.strip_becomes(400, BLACK);
}

#[test]
fn it_ends_with_its_item_and_with_its_provider() {
    let running = Running::start(&pages());
    running.strip_becomes(400, RED);
    running.open(&running.deck, "timer");
    let mut without = pages();
    without.pages[0].keys.remove(&0);
    running.call(Call::SaveProfile(without));
    // Hide says it all.
    assert!(matches!(running.hear(), ToProvider::Hide { item } if item == "timer"));
    running.strip_becomes(400, RED);
    assert!(matches!(running.hear(), ToProvider::Away { item, .. } if item == "timer"));
    running.hears_nothing();

    running.call(Call::SaveProfile(pages()));
    assert!(matches!(running.hear(), ToProvider::Show { .. }));
    running.open(&running.deck, "timer");
    let mut crash = pages();
    crash.pages[0].keys.insert(5, item("bad", "fake/crash"));
    running.call(Call::SaveProfile(crash));
    // The widget shows that its action is gone.
    running.strip_becomes(400, SHAPES);
}

#[test]
fn each_deck_has_its_own() {
    let decks = Simulated::several("plus,plus-xl").unwrap();
    let running = Running::start_with(&pages(), decks.clone(), "{}");
    wait(|| {
        decks
            .iter()
            .all(|deck| *deck.strip().get_pixel(400, 50) == RED)
    });
    running.open(&decks[1], "timer~2");
    assert_eq!(*decks[0].strip().get_pixel(400, 50), RED);
    decks[0].input(tap(9));
    let (x, y, long) = (9, 50, false);
    let item = "wide".to_owned();
    running.hears(ToProvider::Tap { item, x, y, long });
    decks[1].input(tap(9));
    running.hears_event("timer~2", PanelEvent::Tap { x, y, long });
    // The other deck changes its page, and this one stays.
    running.command(Command::NextPage);
    wait(|| *decks[0].strip().get_pixel(400, 50) == BLACK);
    assert_eq!(*decks[1].strip().get_pixel(400, 50), BLUE);
}

#[test]
fn slideshows_wait_and_the_menu_for_holding_closes() {
    let mut pages = pages();
    let slide = |id: &str| Slide {
        keys: [(3, item(id, "fake/key"))].into(),
        ..Slide::default()
    };
    pages.pages[0].shows = vec![Show {
        id: "show".into(),
        keys: vec![3],
        slides: vec![slide("s1"), slide("s2")],
        every: Some(1),
        ..Show::default()
    }];
    pages.pages[0].strip[0].item.menu = Some(Menu {
        left: Some(Box::new(item("left", "fake/button"))),
        right: None,
    });
    let running = Running::start(&pages);
    running.strip_becomes(400, RED);
    let (x, y, long) = (400, 50, true);
    running.deck.input(Input::Tap { x, y, long });
    running.strip_becomes(400, SHAPES);
    running.open(&running.deck, "timer");
    // Longer than a slide.
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(1600) {
        if let Ok(message) = running.heard.recv_timeout(Duration::from_millis(50)) {
            panic!("{message:?}");
        }
    }
    running.panel("timer", PanelChange::Close);
    running.hears_event("timer", PanelEvent::Closed);
    // Without the menu.
    running.strip_becomes(400, RED);
    let hidden = running.hear();
    assert!(matches!(
        hidden,
        ToProvider::Hide { .. } | ToProvider::Show { .. }
    ));
}
