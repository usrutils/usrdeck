// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The whole daemon with a simulated deck and made-up providers.

use std::fs;
use std::sync::mpsc::{Sender, channel, sync_channel};
use std::thread::JoinHandle;

use image::Rgba;
use serde_json::json;
use usrdeck_core::action::Place;
use usrdeck_core::draw::Shape;
use usrdeck_core::model::{FORMAT, Item, Widget};
use usrdeck_core::provider::Outbox;
use usrdeck_device::Sent;

use super::*;
use crate::testing::Folder;

const PATIENCE: Duration = Duration::from_secs(5);
const RED: Rgba<u8> = Rgba([255, 0, 0, 255]);
const BLUE: Rgba<u8> = Rgba([0, 0, 255, 255]);
/// A placeholder or a mark, anything with shapes.
const SHAPES: Rgba<u8> = Rgba([9, 9, 9, 255]);
const BLACK: Rgba<u8> = Rgba([0, 0, 0, 255]);

/// Fills everything with the background.
struct Plain;

impl Painter for Plain {
    fn paint(&mut self, drawing: &Drawing, width: u32, height: u32) -> RgbaImage {
        let color = match drawing.background.as_deref() {
            _ if !drawing.shapes.is_empty() => SHAPES,
            Some("red") => RED,
            Some("blue") => BLUE,
            _ => BLACK,
        };
        RgbaImage::from_pixel(width, height, color)
    }

    fn apply(&self, drawing: Drawing, look: &Look, _: u32, _: u32) -> Drawing {
        Drawing {
            background: look.background.clone().or(drawing.background),
            shapes: drawing.shapes,
        }
    }
}

struct NoPlugins;

impl Plugins for NoPlugins {
    fn list(&self) -> Vec<PluginInfo> {
        vec![]
    }
    fn take_providers(&mut self) -> Vec<Box<dyn Provider>> {
        vec![]
    }
    fn open_settings_page(&mut self, _: &str, _: &str, _: &Value) -> Result<(), String> {
        Err("no plugins".into())
    }
    fn set_deck(&mut self, _: Option<DeckInfo>) {}
    fn reload(&mut self) {}
    fn stop(&mut self) {}
}

/// Draws red at once, passes on what it hears, and does as the action says.
struct Fake {
    outbox: Outbox,
    heard: Sender<ToProvider>,
}

impl Provider for Fake {
    fn name(&self) -> &str {
        "fake"
    }

    fn handle(&mut self, message: ToProvider) {
        let send = |message| self.outbox.send(("fake".into(), message)).unwrap();
        let _ = self.heard.send(message.clone());
        match message {
            ToProvider::Show { item, action, .. } => {
                if action == "fake/crash" {
                    panic!("on purpose");
                }
                send(FromProvider::Draw {
                    item,
                    drawing: drawing("red"),
                });
            }
            ToProvider::KeyDown { item } if item == "next" => send(FromProvider::Command {
                command: Command::NextPage,
            }),
            ToProvider::DialTurn { item, steps, .. } => send(FromProvider::Settings {
                item,
                settings: json!({ "level": steps }),
            }),
            _ => {}
        }
    }
}

fn drawing(color: &str) -> Drawing {
    Drawing {
        background: Some(color.into()),
        shapes: Vec::<Shape>::new(),
    }
}

struct Running {
    folder: Folder,
    deck: Simulated,
    outbox: Outbox,
    heard: Receiver<ToProvider>,
    events: SyncSender<Event>,
    thread: Option<JoinHandle<()>>,
}

impl Running {
    fn start(profile: &Profile) -> Self {
        let folder = Folder::new();
        let profiles = folder.0.join("profiles");
        fs::create_dir_all(&profiles).unwrap();
        let text = serde_json::to_string(profile).unwrap();
        fs::write(profiles.join("test.json"), text).unwrap();

        let (events, inbox) = sync_channel(256);
        let deck = Simulated::default();
        let sender = events.clone();
        let screen = Screen::start(deck.clone(), move |event| {
            let _ = sender.send(Event::Deck(event));
        });
        let sender = events.clone();
        let (mailbox, outbox) = Mailbox::start(move || {
            let _ = sender.send(Event::Mail);
        })
        .unwrap();
        let (sender, heard) = channel();
        let provider = Fake {
            outbox: outbox.clone(),
            heard: sender,
        };
        let paths = Paths {
            profiles,
            state: folder.0.join("state.json"),
        };
        let own = events.clone();
        let thread = std::thread::spawn(move || {
            let mut daemon = Daemon::new(
                paths,
                own,
                mailbox,
                screen,
                Box::new(Plain),
                Box::new(NoPlugins),
            )
            .unwrap();
            daemon.add_providers(vec![Box::new(provider)], false);
            daemon.run(inbox);
        });
        Self {
            folder,
            deck,
            outbox,
            heard,
            events,
            thread: Some(thread),
        }
    }

    fn hear(&self) -> ToProvider {
        self.heard.recv_timeout(PATIENCE).unwrap()
    }

    fn key_becomes(&self, key: u8, color: Rgba<u8>) {
        wait(|| {
            self.deck
                .key(key)
                .is_some_and(|key| *key.get_pixel(60, 60) == color)
        });
    }

    fn strip_becomes(&self, x: u32, color: Rgba<u8>) {
        wait(|| self.deck.strip().get_pixel_checked(x, 50) == Some(&color));
    }

    fn saved(&self) -> Profile {
        let text = fs::read(self.folder.0.join("profiles/test.json")).unwrap();
        serde_json::from_slice(&text).unwrap()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.events.send(Event::Stop);
        let result = self.thread.take().unwrap().join();
        if !std::thread::panicking() {
            result.unwrap();
        }
    }
}

fn wait(what: impl Fn() -> bool) {
    let start = Instant::now();
    while !what() {
        assert!(start.elapsed() < PATIENCE, "it took too long");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn item(id: &str, action: &str) -> Item {
    Item {
        id: id.into(),
        action: action.into(),
        settings: Value::Null,
        look: Look::default(),
        extras: Vec::new(),
    }
}

fn widget(id: &str, x: u32, width: u32, dials: &[u8]) -> Widget {
    Widget {
        x,
        width,
        dials: dials.into(),
        item: item(id, "fake/widget"),
    }
}

fn profile(pages: Vec<Page>) -> Profile {
    let pages = pages.into_iter().enumerate().map(|(index, page)| Page {
        id: format!("page-{index}"),
        name: format!("Page {index}"),
        ..page
    });
    Profile {
        format: FORMAT,
        id: "test".into(),
        name: "Test".into(),
        pages: pages.collect(),
    }
}

#[test]
fn puts_the_strip_together_from_widgets_of_any_width() {
    let running = Running::start(&profile(vec![Page {
        strip: vec![widget("a", 0, 130, &[]), widget("b", 300, 500, &[2])],
        ..Page::default()
    }]));
    running.strip_becomes(799, RED);
    let strip = running.deck.strip();
    let color = |x| *strip.get_pixel(x, 99);
    assert_eq!([color(0), color(129), color(130)], [RED, RED, BLACK]);
    assert_eq!([color(299), color(300)], [BLACK, RED]);
}

#[test]
fn input_goes_to_the_widget_at_its_place() {
    let running = Running::start(&profile(vec![Page {
        dials: [(0, item("dial", "fake/dial"))].into(),
        strip: vec![widget("b", 300, 500, &[2])],
        ..Page::default()
    }]));
    running.strip_becomes(300, RED);
    let mut shows = [running.hear(), running.hear()];
    shows.sort_by_key(|show| format!("{show:?}"));
    assert!(matches!(
        &shows[1],
        ToProvider::Show { place: Place::Dial, item, .. } if item == "dial"
    ));
    assert!(matches!(&shows[0], ToProvider::Show { position: 1, .. }));

    let input = |input| running.deck.input(input);
    input(Input::Tap {
        x: 310,
        y: 20,
        long: true,
    });
    input(Input::Tap {
        x: 10,
        y: 20,
        long: false,
    });
    input(Input::Swipe {
        from: (790, 5),
        to: (100, 6),
    });
    input(Input::DialDown { dial: 2 });
    input(Input::DialTurn { dial: 2, steps: -3 });
    input(Input::DialUp { dial: 2 });
    input(Input::DialTurn { dial: 0, steps: 1 });
    let b = || "b".to_owned();
    let expected = [
        ToProvider::Tap {
            item: b(),
            x: 10,
            y: 20,
            long: true,
        },
        ToProvider::Swipe {
            item: b(),
            from: (490, 5),
            to: (0, 6),
        },
        ToProvider::DialDown { item: b(), dial: 2 },
        ToProvider::DialTurn {
            item: b(),
            dial: 2,
            steps: -3,
            pressed: true,
        },
        ToProvider::DialUp { item: b(), dial: 2 },
        ToProvider::DialTurn {
            item: "dial".into(),
            dial: 0,
            steps: 1,
            pressed: false,
        },
    ];
    for message in expected {
        assert_eq!(running.hear(), message);
    }
    // The settings that the action changed are saved.
    wait(|| running.saved().pages[0].strip[0].item.settings == json!({ "level": -3 }));
}

#[test]
fn extras_get_their_gestures_instead_of_the_item() {
    let mut clock = widget("clock", 200, 200, &[3]);
    let extra = |when, id: &str| usrdeck_core::model::Extra {
        when,
        item: item(id, "fake/extra"),
    };
    clock.item.extras = vec![
        extra(Gesture::Press, "one"),
        extra(Gesture::Press, "two"),
        extra(Gesture::Tap, "tap"),
        extra(Gesture::Swipe, "swipe"),
    ];
    let running = Running::start(&profile(vec![Page {
        strip: vec![clock],
        ..Page::default()
    }]));
    let mut shown: Vec<_> = (0..5)
        .map(|_| match running.hear() {
            ToProvider::Show { item, place, .. } => (item, place),
            other => panic!("{other:?}"),
        })
        .collect();
    shown.sort_by_key(|(item, _)| item.clone());
    assert_eq!(shown[0], ("clock".into(), Place::Strip));
    assert_eq!(shown[1], ("one".into(), Place::Dial));

    let swipe = |from, to| Input::Swipe {
        from: (from, 5),
        to: (to, 5),
    };
    let tap = Input::Tap {
        x: 250,
        y: 20,
        long: false,
    };
    for input in [
        Input::DialDown { dial: 3 },
        Input::DialUp { dial: 3 },
        // Nothing else is there for turning, so the clock gets it.
        Input::DialTurn { dial: 3, steps: 2 },
        tap,
        swipe(390, 210),
        swipe(300, 305),
    ] {
        running.deck.input(input);
    }
    let down = |item: &str, dial| ToProvider::DialDown {
        item: item.into(),
        dial,
    };
    let up = |item: &str, dial| ToProvider::DialUp {
        item: item.into(),
        dial,
    };
    let turn = |item: &str, dial, steps| ToProvider::DialTurn {
        item: item.into(),
        dial,
        steps,
        pressed: false,
    };
    for message in [
        down("one", 3),
        down("two", 3),
        up("one", 3),
        up("two", 3),
        turn("clock", 3, 2),
        down("tap", 1),
        up("tap", 1),
        turn("swipe", 1, 1),
        // Too short for a swipe.
        down("tap", 1),
        up("tap", 1),
    ] {
        assert_eq!(running.hear(), message);
    }
    // An extra can save its settings, too.
    wait(|| {
        let page = &running.saved().pages[0];
        page.find("swipe").unwrap().settings == json!({ "level": 1 })
    });
}

#[test]
fn a_key_is_released_before_its_page_goes() {
    let running = Running::start(&profile(vec![
        Page {
            keys: [(0, item("next", "fake/next"))].into(),
            ..Page::default()
        },
        Page {
            keys: [(1, item("other", "fake/other"))].into(),
            ..Page::default()
        },
    ]));
    running.key_becomes(0, RED);
    assert!(matches!(running.hear(), ToProvider::Show { .. }));
    running.deck.input(Input::KeyDown { key: 0 });
    let next = || "next".to_owned();
    assert_eq!(running.hear(), ToProvider::KeyDown { item: next() });
    assert_eq!(running.hear(), ToProvider::KeyUp { item: next() });
    assert_eq!(running.hear(), ToProvider::Hide { item: next() });
    assert!(matches!(running.hear(), ToProvider::Show { item, .. } if item == "other"));
    running.key_becomes(0, BLACK);
    running.key_becomes(1, RED);
    running.deck.input(Input::KeyUp { key: 0 });
    assert!(
        running
            .heard
            .recv_timeout(Duration::from_millis(50))
            .is_err()
    );
}

#[test]
fn a_moved_item_appears_again_at_its_new_place() {
    let page = |key| {
        profile(vec![Page {
            keys: [(key, item("a", "fake/a"))].into(),
            ..Page::default()
        }])
    };
    let running = Running::start(&page(1));
    running.key_becomes(1, RED);
    assert!(matches!(
        running.hear(),
        ToProvider::Show { position: 1, .. }
    ));
    let call = Call::SaveProfile(page(6));
    let save = Event::Request(0, Request { id: 1, call });
    running.events.send(save).unwrap();
    assert!(matches!(
        running.hear(),
        ToProvider::Show { position: 6, .. }
    ));
    running.key_becomes(6, RED);
    running.key_becomes(1, BLACK);
}

#[test]
fn a_missing_provider_leaves_a_placeholder() {
    let running = Running::start(&profile(vec![Page {
        keys: [(3, item("lost", "gone/action"))].into(),
        ..Page::default()
    }]));
    running.key_becomes(3, SHAPES);
    assert_eq!(running.saved().pages[0].keys[&3].action, "gone/action");
}

#[test]
fn a_crash_leaves_the_daemon_running() {
    let running = Running::start(&profile(vec![Page {
        keys: [(0, item("bad", "fake/crash"))].into(),
        ..Page::default()
    }]));
    running.key_becomes(0, SHAPES);
    running.deck.take_sent();
    running.events.send(brightness(33)).unwrap();
    wait(|| running.deck.brightness() == 33);
}

fn brightness(value: u8) -> Event {
    Event::Request(
        0,
        Request {
            id: 1,
            call: Call::Command(Command::Brightness { value }),
        },
    )
}

#[test]
fn a_flood_is_shown_in_few_pictures() {
    let running = Running::start(&profile(vec![Page {
        keys: [(0, item("a", "fake/a"))].into(),
        ..Page::default()
    }]));
    running.key_becomes(0, RED);
    running.deck.take_sent();
    let start = Instant::now();
    let mut count = 0;
    while start.elapsed() < Duration::from_millis(500) {
        let color = if count % 2 == 0 { "red" } else { "blue" };
        for item in ["a", "nobody"] {
            let drawing = drawing(color);
            let message = FromProvider::Draw {
                item: item.into(),
                drawing,
            };
            running.outbox.send(("fake".into(), message)).unwrap();
        }
        count += 1;
    }
    // Items of others are out of reach.
    let message = FromProvider::Draw {
        item: "a".into(),
        drawing: drawing("red"),
    };
    let last = FromProvider::Draw {
        item: "a".into(),
        drawing: drawing("blue"),
    };
    running.outbox.send(("fake".into(), last)).unwrap();
    running.outbox.send(("stranger".into(), message)).unwrap();
    running.key_becomes(0, BLUE);
    std::thread::sleep(Duration::from_millis(100));
    running.key_becomes(0, BLUE);
    let pictures = running
        .deck
        .take_sent()
        .into_iter()
        .filter(|sent| *sent == Sent::Key(0));
    let pictures = pictures.count();
    assert!(count > 1000, "{count} messages are no flood");
    assert!(pictures <= 40, "{pictures} pictures");
}
