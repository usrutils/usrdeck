// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The whole daemon with a simulated deck and made-up providers.

mod blocks;
mod change;
mod closed;
mod decks;
mod effects;
mod fall;
mod flash;
mod links;
mod look_up;
mod notices;
mod panel;
mod routines;
mod signal;
mod span;
mod standby;
mod times;
mod toggle;
mod twice;

use std::cell::{Cell, RefCell};
use std::fs;
use std::sync::mpsc::{Sender, channel, sync_channel};
use std::thread::JoinHandle;

use image::Rgba;
use serde_json::json;
use usrdeck_core::action::Place;
use usrdeck_core::model::{FORMAT, Item, Menu, Widget};
use usrdeck_core::provider::Outbox;
use usrdeck_core::show::{Change, ChangeKind, Show, Slide, Stretch};
use usrdeck_core::units::{Data, Distance, Temperature, Units};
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
            Some("#ffffff") => Rgba([255; 4]),
            _ if !drawing.shapes.is_empty() => SHAPES,
            Some("red") => RED,
            Some("blue") => BLUE,
            _ => BLACK,
        };
        if drawing.background.as_deref() == Some("halves") {
            let half = |x, _| if x < width / 2 { RED } else { BLUE };
            return RgbaImage::from_fn(width, height, half);
        }
        RgbaImage::from_pixel(width, height, color)
    }

    fn apply(&self, drawing: Drawing, look: &Look, _: u32, _: u32) -> Drawing {
        let accent = look.accent.clone().filter(|accent| accent == "#0000ff");
        let font = look.font.clone().filter(|font| font == "Blue");
        let accent = accent.or(font).map(|_| "blue".to_owned());
        Drawing {
            background: accent.or(look.background.clone()).or(drawing.background),
            ..drawing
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
    fn install(&mut self, _: Package) -> Result<(), String> {
        Err("no plugins".into())
    }

    fn remove(&mut self, _: &str) -> Result<(), String> {
        Err("no plugins".into())
    }
    fn restore(&mut self, _: &str) -> Result<(), String> {
        Err("no plugins".into())
    }
    fn look_at(&mut self, _: BTreeSet<String>) {}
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
                    drawing: drawing(match action.as_str() {
                        "fake/halves" => "halves",
                        _ => "red",
                    }),
                });
            }
            ToProvider::KeyDown { item } if item.starts_with("next") => {
                send(FromProvider::Command {
                    command: Command::NextPage,
                })
            }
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
        ..Drawing::default()
    }
}

struct Running {
    folder: Folder,
    /// The first one.
    deck: Simulated,
    outbox: Outbox,
    heard: Receiver<ToProvider>,
    events: SyncSender<Event>,
    thread: Option<JoinHandle<()>>,
    /// The last ones from `call`.
    settings: RefCell<Settings>,
    marks: Cell<u64>,
}

impl Running {
    fn start(profile: &Profile) -> Self {
        Self::start_on(profile, Simulated::default())
    }

    fn start_on(profile: &Profile, deck: Simulated) -> Self {
        Self::start_with(profile, vec![deck], "{}")
    }

    /// `state` is the file from the last time.
    fn start_with(profile: &Profile, decks: Vec<Simulated>, state: &str) -> Self {
        let folder = Folder::new();
        let profiles = folder.0.join("profiles");
        fs::create_dir_all(&profiles).unwrap();
        let text = serde_json::to_string(profile).unwrap();
        fs::write(profiles.join("test.json"), text).unwrap();
        fs::write(folder.0.join("state.json"), state).unwrap();

        let (events, inbox) = sync_channel(256);
        let sender = events.clone();
        let finder = Decks::start(decks.clone(), move |event| {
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
            settings: folder.0.join("settings.json"),
            stats: folder.0.join("stats"),
            grants: folder.0.join("grants.json"),
            pictures: None,
        };
        let own = events.clone();
        let thread = std::thread::spawn(move || {
            let mut daemon = Daemon::new(
                paths,
                own,
                mailbox,
                finder,
                Box::new(Plain),
                Box::new(NoPlugins),
                None,
            )
            .unwrap();
            daemon.add_providers(vec![Box::new(provider)], false);
            daemon.run(inbox);
        });
        Self {
            folder,
            deck: decks[0].clone(),
            outbox,
            heard,
            events,
            thread: Some(thread),
            settings: RefCell::default(),
            marks: Cell::new(0),
        }
    }

    /// The next message, without the one about units.
    fn hear(&self) -> ToProvider {
        loop {
            let message = self.heard.recv_timeout(PATIENCE).unwrap();
            if !matches!(message, ToProvider::Units(_)) {
                return message;
            }
        }
    }

    /// What the provider heard until the daemon has read everything that providers sent.
    fn until_mail_is_read(&self) -> Vec<ToProvider> {
        let mark = self.marks.get() + 1;
        self.marks.set(mark);
        // It is no call, and gets an answer that says so.
        let (id, item, call) = (mark, None, Value::Null);
        let message = FromProvider::Call { id, item, call };
        self.outbox.send(("fake".into(), message)).unwrap();
        self.hear_until(|message| matches!(message, ToProvider::Reply { id, .. } if *id == mark))
    }

    /// Everything that the provider heard and that comes from what happened until now, however
    /// busy the computer is. Other units go the same way behind it, and change nothing else.
    fn until_now(&self) -> Vec<ToProvider> {
        let mut heard = self.until_mail_is_read();
        let mut settings = self.settings.borrow().clone();
        // No system has the first two together, and the data is different each time.
        let units = Units {
            temperature: Temperature::Fahrenheit,
            distance: Distance::Km,
            data: match settings.units.data {
                Data::Gb => Data::Gib,
                _ => Data::Gb,
            },
            ..Units::default()
        }
        .resolve();
        settings.units = units;
        self.call(Call::SaveSettings(settings));
        heard.extend(self.hear_until(|message| *message == ToProvider::Units(units)));
        heard
    }

    fn hear_until(&self, is_mark: impl Fn(&ToProvider) -> bool) -> Vec<ToProvider> {
        let mut heard = Vec::new();
        loop {
            let message = self.heard.recv_timeout(PATIENCE).unwrap();
            if is_mark(&message) {
                return heard;
            }
            if !matches!(message, ToProvider::Units(_)) {
                heard.push(message);
            }
        }
    }

    #[track_caller]
    fn hears_nothing(&self) {
        assert_eq!(self.until_now(), []);
    }

    fn call(&self, call: Call) {
        if let Call::SaveSettings(settings) = &call {
            *self.settings.borrow_mut() = settings.clone();
        }
        let request = Request { id: 1, call };
        self.events.send(Event::Request(0, request)).unwrap();
    }

    fn command(&self, command: Command) {
        self.call(Call::Command(command));
    }

    #[track_caller]
    fn key_becomes(&self, key: u8, color: Rgba<u8>) {
        wait(|| {
            self.deck
                .key(key)
                .is_some_and(|key| *key.get_pixel(60, 60) == color)
        });
    }

    #[track_caller]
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

#[track_caller]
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
        menu: None,
        links: Vec::new(),
        size: usrdeck_core::span::KeySize::default(),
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
        pinned: Page::default(),
        soundboards: Vec::new(),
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

fn on_keys(items: &[(u8, &str)]) -> Page {
    Page {
        keys: items
            .iter()
            .map(|(key, id)| (*key, item(id, "fake/key")))
            .collect(),
        ..Page::default()
    }
}

fn shows(message: &ToProvider, wanted: &str) {
    assert!(
        matches!(message, ToProvider::Show { item, .. } if item == wanted),
        "{message:?} does not show {wanted}"
    );
}

fn hides(message: &ToProvider, wanted: &str) {
    assert!(
        matches!(message, ToProvider::Hide { item } if item == wanted),
        "{message:?} does not hide {wanted}"
    );
}

#[test]
fn pinned_items_stay_while_pages_change() {
    let mut profile = profile(vec![on_keys(&[(0, "a")]), on_keys(&[(1, "b")])]);
    profile.pinned = on_keys(&[(1, "covered"), (7, "pinned")]);
    let running = Running::start(&profile);
    running.key_becomes(7, RED);
    running.key_becomes(1, RED);
    let mut first: Vec<_> = (0..3).map(|_| format!("{:?}", running.hear())).collect();
    first.sort();
    assert!(first[2].contains("\"pinned\""), "{first:?}");

    running.command(Command::NextPage);
    hides(&running.hear(), "a");
    hides(&running.hear(), "covered");
    shows(&running.hear(), "b");
    running.deck.input(Input::KeyDown { key: 7 });
    let item = "pinned".to_owned();
    assert_eq!(running.hear(), ToProvider::KeyDown { item });
    running.hears_nothing();
}

#[test]
fn folders_have_a_level_of_their_own() {
    let mut profile = profile(vec![
        on_keys(&[(0, "a")]),
        on_keys(&[(1, "b")]),
        on_keys(&[(2, "inside")]),
    ]);
    profile.pages[2].parent = Some("page-0".into());
    let running = Running::start(&profile);
    shows(&running.hear(), "a");
    // Two pages are outside of the folder.
    running.command(Command::PreviousPage);
    hides(&running.hear(), "a");
    shows(&running.hear(), "b");
    let id = "page-2".into();
    running.command(Command::Page { id });
    hides(&running.hear(), "b");
    shows(&running.hear(), "inside");
    running.command(Command::NextPage);
    running.deck.input(Input::Swipe {
        from: (700, 50),
        to: (100, 50),
    });
    running.hears_nothing();
    running.command(Command::ParentPage);
    hides(&running.hear(), "inside");
    shows(&running.hear(), "a");
    running.command(Command::ParentPage);
    running.hears_nothing();
}

#[test]
fn the_accent_of_the_settings_paints_everything_again() {
    let mut first = on_keys(&[(0, "plain"), (1, "own")]);
    first.keys.get_mut(&1).unwrap().look.accent = Some("#ff0000".into());
    let running = Running::start(&profile(vec![first]));
    running.key_becomes(0, RED);
    let save = |accent: &str| {
        running.call(Call::SaveSettings(Settings {
            accent: Some(accent.into()),
            ..Settings::default()
        }));
    };
    // `Plain` paints blue where the accent is blue.
    save("blue is no color");
    save("#0000ff");
    running.key_becomes(0, BLUE);
    running.key_becomes(1, RED);
    let text = fs::read_to_string(running.folder.0.join("settings.json")).unwrap();
    assert!(text.contains("#0000ff"));
}

#[test]
fn units_come_first_and_after_a_change() {
    use usrdeck_core::units::{Temperature, Units};
    let running = Running::start(&profile(vec![on_keys(&[(0, "a")])]));
    let hear = || running.heard.recv_timeout(PATIENCE).unwrap();
    assert_eq!(hear(), ToProvider::Units(Units::default().resolve()));
    shows(&hear(), "a");
    // Another one than this computer has.
    let temperature = match Units::default().resolve().temperature {
        Temperature::Fahrenheit => Temperature::Celsius,
        _ => Temperature::Fahrenheit,
    };
    let units = Units {
        temperature,
        ..Units::default()
    };
    running.call(Call::SaveSettings(Settings {
        units,
        ..Settings::default()
    }));
    assert_eq!(hear(), ToProvider::Units(units.resolve()));
}

#[test]
fn a_new_title_shows_the_item_again() {
    let mut profile = profile(vec![on_keys(&[(0, "a")])]);
    let running = Running::start(&profile);
    shows(&running.hear(), "a");
    let look = &mut profile.pages[0].keys.get_mut(&0).unwrap().look;
    look.title = Some("New".into());
    running.call(Call::SaveProfile(profile.clone()));
    let ToProvider::Show { look, .. } = running.hear() else {
        panic!("no show");
    };
    assert_eq!(look.title.as_deref(), Some("New"));
    let look = &mut profile.pages[0].keys.get_mut(&0).unwrap().look;
    look.color = Some("#123456".into());
    running.call(Call::SaveProfile(profile));
    running.hears_nothing();
}

/// Two slides on the keys 1 and 2 and the right half of the strip.
fn slideshow(every: Option<u32>, kind: ChangeKind) -> Profile {
    let slide = |key: &str, right: &str| Slide {
        keys: [(1, item(key, "fake/key"))].into(),
        strip: vec![widget(right, 400, 400, &[3])],
        picture: None,
        stay: None,
    };
    profile(vec![Page {
        strip: vec![widget("left", 0, 200, &[])],
        shows: vec![Show {
            id: "show".into(),
            keys: vec![1, 2],
            strip: Some(Stretch { x: 400, width: 400 }),
            every,
            change: Change { kind, ms: 200 },
            slides: vec![slide("a", "b"), slide("c", "d")],
            ..Show::default()
        }],
        ..on_keys(&[(0, "fixed")])
    }])
}

#[test]
fn slides_change_by_hand_and_get_input() {
    let running = Running::start(&slideshow(None, ChangeKind::None));
    let first: Vec<_> = (0..4).map(|_| running.hear()).collect();
    assert!(
        first
            .iter()
            .all(|show| matches!(show, ToProvider::Show { .. }))
    );
    running.strip_becomes(500, RED);
    running.command(Command::NextSlide { show: None });
    hides(&running.hear(), "a");
    hides(&running.hear(), "b");
    shows(&running.hear(), "c");
    shows(&running.hear(), "d");
    running.deck.input(Input::KeyDown { key: 1 });
    running.deck.input(Input::DialTurn { dial: 3, steps: 4 });
    let item = "c".to_owned();
    assert_eq!(running.hear(), ToProvider::KeyDown { item });
    assert!(matches!(
        running.hear(),
        ToProvider::DialTurn { item, steps: 4, .. } if item == "d"
    ));
    // What an action saves is in its slide.
    wait(|| {
        let profile = running.saved();
        profile.find("d").unwrap().settings == json!({ "level": 4 })
    });
    let slide = |show: &str, index| Command::Slide {
        show: Some(show.into()),
        index,
    };
    running.command(slide("show", 1));
    running.command(slide("show", 7));
    running.command(slide("other", 0));
    running.hears_nothing();
    // The key is still down.
    running.command(slide("show", 0));
    let item = "c".to_owned();
    assert_eq!(running.hear(), ToProvider::KeyUp { item });
    hides(&running.hear(), "c");
    hides(&running.hear(), "d");
}

#[test]
fn slides_change_by_themselves_while_somebody_sees_them() {
    let running = Running::start(&slideshow(Some(1), ChangeKind::Fade));
    for _ in 0..4 {
        running.hear();
    }
    let start = Instant::now();
    hides(&running.hear(), "a");
    let passed = start.elapsed();
    assert!(passed > Duration::from_millis(700), "{passed:?}");
    hides(&running.hear(), "b");
    shows(&running.hear(), "c");
    shows(&running.hear(), "d");
    running.deck.unplug();
    for _ in 0..4 {
        assert!(matches!(running.hear(), ToProvider::Hide { .. }));
    }
    let more = running.heard.recv_timeout(Duration::from_millis(1300));
    assert!(more.is_err(), "{more:?}");
}

#[test]
fn a_change_moves_only_its_spaces() {
    let mut profile = slideshow(None, ChangeKind::SlideLeft);
    let blue = |item: &mut Item| item.look.background = Some("blue".into());
    let slide = &mut profile.pages[0].shows[0].slides[1];
    slide.items_mut().for_each(blue);
    let running = Running::start(&profile);
    running.key_becomes(1, RED);
    running.strip_becomes(500, RED);
    std::thread::sleep(Duration::from_millis(100));
    running.deck.take_sent();
    running.command(Command::NextSlide { show: None });
    // On its way, the strip has both.
    wait(|| {
        let strip = running.deck.strip();
        let [left, right] = [401, 798].map(|x| *strip.get_pixel(x, 50));
        (left, right) == (RED, BLUE)
    });
    running.key_becomes(1, BLUE);
    running.strip_becomes(400, BLUE);
    std::thread::sleep(Duration::from_millis(100));
    let sent = running.deck.take_sent();
    let is_of_show = |sent: &Sent| match sent {
        Sent::Key(key) => [1, 2].contains(key),
        Sent::Strip { x, .. } => *x >= 400,
        _ => false,
    };
    assert!(sent.iter().all(is_of_show), "{sent:?}");
    let count = sent.iter().filter(|sent| **sent == Sent::Key(1)).count();
    // A busy computer makes fewer.
    assert!((2..=8).contains(&count), "{count} pictures");
    // It is quiet afterwards.
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(running.deck.take_sent(), []);
}

#[test]
fn a_morph_arrives_and_can_turn_back() {
    let mut profile = slideshow(None, ChangeKind::Morph);
    let slide = &mut profile.pages[0].shows[0].slides[1];
    slide.strip[0].x = 600;
    slide.strip[0].width = 200;
    let blue = |item: &mut Item| item.look.background = Some("blue".into());
    slide.items_mut().for_each(blue);
    let running = Running::start(&profile);
    running.key_becomes(1, RED);
    running.strip_becomes(500, RED);
    running.command(Command::NextSlide { show: None });
    running.key_becomes(1, BLUE);
    running.strip_becomes(700, BLUE);
    running.strip_becomes(500, BLACK);
    running.command(Command::NextSlide { show: None });
    std::thread::sleep(Duration::from_millis(80));
    running.command(Command::PreviousSlide { show: None });
    running.key_becomes(1, BLUE);
    running.strip_becomes(500, BLACK);
    running.strip_becomes(700, BLUE);
    running.command(Command::NextSlide { show: None });
    running.strip_becomes(500, RED);
}

#[test]
fn the_strip_background_shows_through() {
    let mut own = widget("own", 200, 200, &[]);
    own.item.look.background = Some("blue".into());
    let mut profile = profile(vec![
        Page {
            strip: vec![widget("clear", 0, 200, &[0]), own],
            ..Page::default()
        },
        Page {
            strip_background: Some(item("other", "gone/action")),
            ..Page::default()
        },
    ]);
    profile.pinned.strip_background = Some(item("behind", "fake/key"));
    let running = Running::start(&profile);
    running.strip_becomes(799, RED);
    // `Plain` leaves the transparent widget out.
    running.strip_becomes(100, RED);
    running.strip_becomes(300, BLUE);
    let hear = || running.hear();
    let first = [hear(), hear(), hear()];
    assert!(first.iter().any(|show| matches!(
        show,
        ToProvider::Show { item, position: 0, width: 800, height: 100, place: Place::Strip, .. }
            if item == "behind"
    )));
    // It has no input: a swipe turns the page there.
    running.deck.input(Input::Tap {
        x: 700,
        y: 5,
        long: false,
    });
    running.hears_nothing();
    running.command(Command::NextPage);
    running.strip_becomes(700, SHAPES);
}

fn with_menu() -> Profile {
    let mut song = widget("song", 200, 300, &[1]);
    song.item.menu = Some(Menu {
        left: Some(Box::new(item("previous", "fake/button"))),
        right: Some(Box::new(item("next", "fake/button"))),
    });
    profile(vec![
        Page {
            strip: vec![song, widget("plain", 600, 200, &[])],
            ..Page::default()
        },
        Page::default(),
    ])
}

#[test]
fn holding_a_widget_opens_its_menu() {
    let running = Running::start(&with_menu());
    for _ in 0..4 {
        running.hear();
    }
    running.strip_becomes(250, RED);
    let touch = |x, long| running.deck.input(Input::Tap { x, y: 50, long });
    let chosen = |name: &str| {
        let item = name.to_owned();
        assert_eq!(running.hear(), ToProvider::DialDown { item, dial: 1 });
        let item = name.to_owned();
        assert_eq!(running.hear(), ToProvider::DialUp { item, dial: 1 });
    };
    touch(210, true);
    running.strip_becomes(250, SHAPES);
    touch(210, false);
    chosen("previous");
    touch(490, false);
    chosen("next");
    let swipe = |from, to| {
        running.deck.input(Input::Swipe {
            from: (from, 50),
            to: (to, 50),
        });
    };
    swipe(450, 220);
    chosen("previous");
    swipe(220, 450);
    chosen("next");
    // The one in the middle closes it.
    touch(350, false);
    running.strip_becomes(250, RED);
    touch(350, false);
    assert!(matches!(running.hear(), ToProvider::Tap { item, long: false, .. } if item == "song"));
    // Others get their long taps.
    touch(700, true);
    assert!(matches!(running.hear(), ToProvider::Tap { item, long: true, .. } if item == "plain"));
    // And another page has no menu.
    touch(210, true);
    running.strip_becomes(250, SHAPES);
    running.command(Command::NextPage);
    running.strip_becomes(250, BLACK);
}

#[test]
fn a_menu_closes_after_a_while() {
    let running = Running::start(&with_menu());
    running.strip_becomes(250, RED);
    running.deck.input(Input::Tap {
        x: 250,
        y: 50,
        long: true,
    });
    running.strip_becomes(250, SHAPES);
    std::thread::sleep(Duration::from_millis(4000));
    running.strip_becomes(250, SHAPES);
    running.strip_becomes(250, RED);
}

#[test]
fn statistics_count_only_what_is_done_on_a_real_deck() {
    let deck = Simulated::new(DeckInfo {
        simulated: false,
        ..Simulated::info()
    });
    let running = Running::start_on(&profile(vec![on_keys(&[(0, "a")])]), deck);
    running.key_becomes(0, RED);
    let press = |key| {
        running.deck.input(Input::KeyDown { key });
        running.deck.input(Input::KeyUp { key });
    };
    press(0);
    running.call(Call::SaveSettings(Settings {
        statistics: true,
        ..Settings::default()
    }));
    std::thread::sleep(Duration::from_millis(50));
    press(0);
    press(3);
    std::thread::sleep(Duration::from_millis(50));
    // Not from the deck.
    running.call(Call::Input(Input::KeyDown { key: 0 }));
    running.call(Call::Input(Input::KeyUp { key: 0 }));
    running.call(Call::Statistics { year: None });
    let file = running.folder.0.join("stats");
    // The new file has another name until it is complete.
    let find = || {
        let mut files = fs::read_dir(&file).ok()?;
        let path = files.next()?.ok()?.path();
        path.extension()
            .is_some_and(|end| end == "json")
            .then_some(path)
    };
    wait(|| find().is_some());
    let path = find().unwrap();
    let year: usrdeck_core::stats::Year = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let day = year.total();
    assert_eq!(day.keys, [(0, 1), (3, 1)].into());
    assert_eq!(day.actions, [("fake/key".to_owned(), 1)].into());
    running.call(Call::DeleteStatistics);
    wait(|| !file.exists());
}
