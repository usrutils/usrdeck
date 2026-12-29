// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Mouse and keys in a test window, with a fake daemon.

use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point, size};
use serde_json::json;
use usrdeck_core::action::{Choice, Field, FieldKind};
use usrdeck_core::ipc::Input as Press;
use usrdeck_core::model::{DeckInfo, Gesture, Link};
use usrdeck_core::provider::{Button as PluginButton, Options};

use super::*;

pub(super) fn field(key: &str, default: serde_json::Value, kind: FieldKind) -> Field {
    Field {
        key: key.into(),
        label: key.into(),
        note: String::new(),
        default,
        advanced: false,
        help: None,
        needs: None,
        first: None,
        kind,
        ask: false,
        only: None,
    }
}

pub fn actions() -> Vec<ActionInfo> {
    let action = |id: &str, name: &str, category: &str, icon: &str, places: &[Place]| ActionInfo {
        id: format!("builtin/{id}"),
        name: name.into(),
        category: category.into(),
        note: String::new(),
        icon: format!("ph-bold:{icon}"),
        places: places.into(),
        width: 200,
        fields: Vec::new(),
        settings_page: None,
        help: None,
        menu: None,
        ignores_press: false,
        turns_pressed: false,
        presses_twice: None,
        spans_keys: false,
    };
    let all = [Place::Key, Place::Dial, Place::Strip];
    let choice = |name: &str| Choice {
        value: json!(name),
        label: name.into(),
        note: String::new(),
    };
    let mut clock = action(
        "clock",
        "Clock",
        "Time",
        "clock",
        &[Place::Key, Place::Strip],
    );
    clock.note = "Shows the time and the date".into();
    clock.fields = vec![
        field("seconds", json!(false), FieldKind::Switch),
        field(
            "size",
            json!(40),
            FieldKind::Number {
                min: 10.,
                max: 90.,
                step: 5.,
            },
        ),
        field(
            "style",
            json!("Digital"),
            FieldKind::Choice {
                options: vec![choice("Digital"), choice("Analog")],
                search: None,
            },
        ),
    ];
    let mut keys = action("keys", "Press keys", "System", "keyboard", &[Place::Key]);
    keys.fields = vec![field("keys", json!(""), FieldKind::Shortcut)];
    let mut open = action(
        "open",
        "Open a file",
        "System",
        "folder-open",
        &[Place::Key],
    );
    open.fields = vec![field(
        "path",
        json!(""),
        FieldKind::File {
            extensions: Vec::new(),
        },
    )];
    let mut volume = action("volume", "Volume", "System", "speaker-high", &all);
    volume.width = 300;
    vec![clock, keys, open, volume]
}

pub(super) fn item(id: &str, action: &str) -> Item {
    Item {
        id: id.into(),
        action: format!("builtin/{action}"),
        settings: json!({}),
        look: Look::default(),
        extras: Vec::new(),
        menu: None,
        links: Vec::new(),
        size: usrdeck_core::span::KeySize::default(),
    }
}

/// Two keys, one widget from 200 to 400, and a second page.
pub(super) fn profile() -> Profile {
    let mut page = crate::document::new_page("Main".into());
    page.id = "main".into();
    page.keys.insert(0, item("a", "clock"));
    page.keys.insert(1, item("b", "keys"));
    page.strip.push(usrdeck_core::model::Widget {
        x: 200,
        width: 200,
        dials: vec![1],
        item: item("w", "volume"),
    });
    let mut second = crate::document::new_page("Second".into());
    second.id = "second".into();
    Profile {
        format: usrdeck_core::model::FORMAT,
        id: "one".into(),
        name: "One".into(),
        pages: vec![page, second],
        pinned: Page::default(),
        soundboards: Vec::new(),
    }
}

fn status(page: &str) -> Status {
    Status {
        version: "1.0.0-r".into(),
        deck: Some(DeckInfo {
            id: "test".into(),
            name: "Stream Deck +".into(),
            columns: 4,
            rows: 2,
            key_size: 120,
            dials: 4,
            strip: Some((800, 100)),
            simulated: true,
            touch_keys: 0,
        }),
        layout: None,
        problem: None,
        profile: "one".into(),
        page: page.into(),
        brightness: 70,
        standby: false,
    }
}

type Calls = Box<dyn FnMut() -> Vec<Call>>;

pub(crate) struct Test<'a> {
    pub(super) editor: Entity<Editor>,
    news: async_channel::Sender<News>,
    calls: Calls,
    file: PathBuf,
    pub(crate) cx: &'a mut VisualTestContext,
}

impl Drop for Test<'_> {
    fn drop(&mut self) {
        if let Some(dir) = self.file.parent() {
            std::fs::remove_dir_all(dir).ok();
        }
    }
}

pub(crate) fn open(cx: &mut TestAppContext) -> Test<'_> {
    // Icons are read outside of the test scheduler.
    cx.executor().allow_parking();
    cx.update(|cx| crate::keymap::apply(&Default::default(), cx));
    let (link, calls) = crate::link::Link::fake();
    let (news, receiver) = async_channel::unbounded();
    let file = std::env::temp_dir()
        .join(format!("usrdeck-editor-{}", spot::new_id()))
        .join("editor.toml");
    let settings = file.clone();
    let (editor, cx) =
        cx.add_window_view(|window, cx| Editor::new((link, receiver), settings, window, cx));
    cx.simulate_resize(size(px(1180.), px(1000.)));
    let mut test = Test {
        editor,
        news,
        calls: Box::new(calls),
        file,
        cx,
    };
    test.tell(News::Connected);
    test.tell(News::Status(status("main")));
    test.tell(News::Actions(actions()));
    test.tell(News::Profiles(vec![profile()]));
    test
}

/// With a real daemon that has a simulated deck, see shots.rs.
pub(super) fn open_with_daemon(cx: &mut TestAppContext) -> Test<'_> {
    // Without it, this could be the daemon that has the real deck.
    assert!(std::env::var_os("USRDECK_HOME").is_some());
    cx.executor().allow_parking();
    cx.update(|cx| crate::keymap::apply(&Default::default(), cx));
    let file = std::env::temp_dir()
        .join(format!("usrdeck-editor-{}", spot::new_id()))
        .join("editor.toml");
    let link = crate::link::Link::open(usrdeck_core::paths::socket());
    let settings = file.clone();
    let (editor, cx) = cx.add_window_view(|window, cx| Editor::new(link, settings, window, cx));
    cx.simulate_resize(size(px(1180.), px(1500.)));
    let mut test = Test {
        editor,
        news: async_channel::unbounded().0,
        calls: Box::new(Vec::new),
        file,
        cx,
    };
    test.settle();
    test
}

/// What the program for the command line says. `USRDECKCTL` is its path.
pub(super) fn ask_ctl(words: &[&str]) -> String {
    let ctl = std::env::var_os("USRDECKCTL").expect("the program is given");
    let output = std::process::Command::new(ctl)
        .args(words)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    format!("{text}{}", String::from_utf8_lossy(&output.stderr))
}

const NONE: Modifiers = Modifiers {
    control: false,
    alt: false,
    shift: false,
    platform: false,
    function: false,
};

impl Test<'_> {
    /// The answers of a real daemon take a moment.
    pub(super) fn settle(&mut self) {
        for _ in 0..60 {
            std::thread::sleep(Duration::from_millis(25));
            self.cx.run_until_parked();
            self.cx.executor().advance_clock(Duration::from_millis(25));
        }
    }

    pub(super) fn tell(&mut self, news: News) {
        self.news.try_send(news).ok();
        self.cx.run_until_parked();
    }

    /// A picture from the deck.
    pub(super) fn show_picture(&mut self, part: Part, picture: RgbaImage) {
        self.editor.update(self.cx, |this, cx| {
            this.hear_pictures(vec![(part, picture)], cx);
        });
        self.cx.run_until_parked();
    }

    /// As if the thread of the connection was gone.
    pub(super) fn end_news(&mut self) {
        self.news.close();
        self.cx.run_until_parked();
    }

    pub(crate) fn at(&mut self, name: &str) -> Point<Pixels> {
        let name: &'static str = Box::leak(name.to_string().into_boxed_str());
        let bounds = self.cx.debug_bounds(name);
        bounds
            .unwrap_or_else(|| panic!("{name} is not drawn"))
            .center()
    }

    pub(crate) fn is_drawn(&mut self, name: &'static str) -> bool {
        self.cx.debug_bounds(name).is_some()
    }

    pub(super) fn is_drawn_by(&mut self, name: &str) -> bool {
        self.is_drawn(Box::leak(name.to_string().into_boxed_str()))
    }

    pub(crate) fn click(&mut self, name: &str) {
        self.click_with(name, NONE);
    }

    fn click_with(&mut self, name: &str, modifiers: Modifiers) {
        let at = self.at(name);
        self.cx.simulate_click(at, modifiers);
        self.cx.run_until_parked();
    }

    pub(crate) fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.cx.run_until_parked();
    }

    fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>, modifiers: Modifiers) {
        let left = Some(MouseButton::Left);
        self.cx.simulate_mouse_down(from, MouseButton::Left, NONE);
        let first = from + point(px(6.), px(0.));
        self.cx.simulate_mouse_move(first, left, NONE);
        self.cx.simulate_modifiers_change(modifiers);
        for part in [0.5, 1.] {
            let at = point(
                from.x + (to.x - from.x) * part,
                from.y + (to.y - from.y) * part,
            );
            self.cx.simulate_mouse_move(at, left, modifiers);
            self.cx.run_until_parked();
        }
        self.cx.simulate_mouse_up(to, MouseButton::Left, modifiers);
        self.cx.simulate_modifiers_change(NONE);
        self.cx.run_until_parked();
    }

    fn drag_to(&mut self, from: &str, to: &str, modifiers: Modifiers) {
        let (from, to) = (self.at(from), self.at(to));
        self.drag(from, to, modifiers);
    }

    /// A place on the strip, in its own pixels.
    fn strip(&mut self, x: f32) -> Point<Pixels> {
        let bounds = self.cx.debug_bounds("strip").unwrap();
        point(
            bounds.left() + bounds.size.width * (x / 800.),
            bounds.center().y,
        )
    }

    pub(super) fn page(&mut self) -> Page {
        self.editor
            .read_with(self.cx, |this, _| this.document.page().unwrap().clone())
    }

    fn on_keys(&mut self) -> Vec<(u8, String)> {
        let keys = self.page().keys.into_iter();
        keys.map(|(key, item)| (key, item.action.replace("builtin/", "")))
            .collect()
    }

    fn widgets(&mut self) -> Vec<(u32, u32)> {
        let widgets = self.page().strip.into_iter();
        widgets.map(|widget| (widget.x, widget.width)).collect()
    }

    fn selected(&mut self) -> Vec<Spot> {
        self.editor
            .read_with(self.cx, |this, _| this.selected.clone())
    }

    pub(crate) fn shortcuts(&mut self) -> Entity<KeymapPage> {
        self.editor
            .read_with(self.cx, |this, _| this.shortcuts.clone())
    }

    pub(crate) fn pages(&mut self) -> usize {
        self.editor.read_with(self.cx, |this, _| {
            this.document.profile().unwrap().pages.len()
        })
    }

    pub(crate) fn saved_settings(&self) -> Settings {
        settings::load(&self.file).unwrap()
    }

    pub(super) fn calls_now(&mut self) -> Vec<Call> {
        (self.calls)()
    }

    /// The calls since the last time, after the pause before saving.
    pub(super) fn calls(&mut self) -> Vec<Call> {
        self.cx.executor().advance_clock(SAVE_AFTER * 2);
        self.cx.run_until_parked();
        (self.calls)()
    }
}

fn key(key: u8, action: &str) -> (u8, String) {
    (key, action.into())
}

#[gpui::test]
fn selects_with_mouse_and_keys(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.click("key 5");
    assert_eq!(test.selected(), [Spot::Key(5)]);
    test.click_with("key 0", Modifiers::control());
    assert_eq!(test.selected(), [Spot::Key(5), Spot::Key(0)]);
    test.click("key 0");
    test.click_with("key 5", Modifiers::shift());
    assert_eq!(test.selected().len(), 4);
    test.keys("right down");
    assert_eq!(test.selected(), [Spot::Gap(500)]);
    test.keys("left down");
    // The dial of the widget is linked, the arrow keys still reach its own place.
    assert_eq!(test.selected(), [Spot::Dial(1)]);
    test.click("dial 1");
    assert_eq!(test.selected(), [Spot::Widget("w".into())]);
    test.keys("up shift-right");
    assert_eq!(test.selected(), [Spot::Key(5), Spot::Key(6)]);
    test.keys("ctrl-a");
    assert_eq!(test.selected().len(), 3);
}

#[gpui::test]
fn sounds_can_be_tried(cx: &mut TestAppContext) {
    let mut test = open(cx);
    let mut clock = actions().remove(0);
    let file = FieldKind::File {
        extensions: Vec::new(),
    };
    let sound = FieldKind::Text {
        placeholder: String::new(),
    };
    clock.fields = vec![
        field("sound", json!("bell"), sound),
        field("sound_file", json!(""), file),
    ];
    test.tell(News::Actions(vec![clock]));
    test.click("key 0");
    test.calls();
    let play = "play sound";
    assert!(test.is_drawn(play));
    assert!(!test.is_drawn("play sound_file"));
    let sent = |settings| [Call::TrySound { settings }];
    test.click(play);
    assert_eq!(test.calls(), sent(json!({"sound": "bell"})));
    // Another click stops it, and the replies of both come after that.
    test.click(play);
    assert_eq!(test.calls(), sent(json!({})));
    test.click(play);
    test.tell(News::SoundOver(None));
    test.tell(News::SoundOver(None));
    let is_playing = |test: &mut Test| {
        let editor = test.editor.clone();
        editor.read_with(test.cx, |this, _| this.trying.is_some())
    };
    assert!(is_playing(&mut test));
    test.tell(News::SoundOver(Some("There is no sound server.".into())));
    assert!(!is_playing(&mut test));
    assert!(test.is_drawn("notice"));
}

#[gpui::test]
fn sounds_of_a_list_play_quietly(cx: &mut TestAppContext) {
    let mut test = open(cx);
    let choice = |name: &str| Choice {
        value: json!(name.to_lowercase()),
        label: name.into(),
        note: String::new(),
    };
    let mut none = choice("None");
    none.value = json!("");
    let options = vec![none, choice("Bell"), choice("Gong"), choice("Siren")];
    let volume = FieldKind::Number {
        min: 1.,
        max: 100.,
        step: 1.,
    };
    let mut clock = actions().remove(0);
    clock.fields = vec![
        field(
            "sound",
            json!(""),
            FieldKind::Choice {
                options,
                search: None,
            },
        ),
        field("sound_volume", json!(80), volume),
    ];
    test.tell(News::Actions(vec![clock]));
    test.click("key 0");
    test.calls();
    let hover = |test: &mut Test<'_>, name: &str, ms: u64| {
        let at = test.at(name);
        test.cx.simulate_mouse_move(at, None, NONE);
        test.cx.executor().advance_clock(Duration::from_millis(ms));
        test.cx.run_until_parked();
        test.calls_now()
    };
    let play = |name: &str| Call::TrySound {
        settings: json!({"sound": name, "sound_volume": 24.}),
    };
    let stop = || Call::TrySound {
        settings: json!({}),
    };
    test.click("select sound");
    // Only passing by.
    assert!(hover(&mut test, "menu Siren", 100).is_empty());
    assert!(hover(&mut test, "menu Gong", 100).is_empty());
    assert_eq!(hover(&mut test, "menu Bell", 300), [play("bell")]);
    // The next one starts only after the last one had time to end.
    assert_eq!(hover(&mut test, "menu Gong", 100), [stop()]);
    assert_eq!(hover(&mut test, "menu Gong", 200), [play("gong")]);
    assert_eq!(hover(&mut test, "menu None", 500), [stop()]);
    hover(&mut test, "menu Bell", 300);
    assert_eq!(hover(&mut test, "key 7", 300), [stop()]);
    // The arrow keys do the same, and Escape ends it.
    test.keys("down down");
    test.cx.executor().advance_clock(Duration::from_millis(300));
    test.cx.run_until_parked();
    assert_eq!(test.calls_now(), [play("bell")]);
    // The rows move away from the mouse.
    let at = test.at("menu Siren");
    assert_eq!(hover(&mut test, "menu Siren", 300), [stop(), play("siren")]);
    test.cx.simulate_event(gpui::ScrollEvent {
        position: at,
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-40.))),
        ..Default::default()
    });
    assert_eq!(test.calls_now(), [stop()]);
    assert_eq!(hover(&mut test, "menu Siren", 300), [play("siren")]);
    test.keys("escape");
    assert_eq!(test.calls_now(), [stop()]);
    // So does choosing, and before the sound starts there is nothing to end.
    test.click("select sound");
    test.click("menu Gong");
    assert!(
        !test
            .calls()
            .iter()
            .any(|call| matches!(call, Call::TrySound { .. }))
    );
    // The button is as loud as the timer.
    test.click("play sound");
    let button = Call::TrySound {
        settings: json!({"sound": "gong"}),
    };
    assert_eq!(test.calls_now(), [button]);
    test.click("select sound");
    assert_eq!(hover(&mut test, "menu Bell", 300), [play("bell")]);
    let is_trying = |test: &mut Test<'_>| {
        test.editor
            .read_with(test.cx, |this, _| this.trying.is_some())
    };
    assert!(!is_trying(&mut test));
    test.tell(News::Offline("gone".into()));
    test.calls();
    assert!(hover(&mut test, "menu Gong", 300).is_empty());
}

#[gpui::test]
fn a_panel_covers_the_widgets(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.click("widget 200");
    assert!(test.is_drawn("left edge 200"));
    test.tell(News::Panel(Some("a".into())));
    assert!(!test.is_drawn("widget 200"));
    assert!(!test.is_drawn("left edge 200"));
    // What is below can still be selected.
    test.click("key 0");
    // The middle of the strip is where the widget ends.
    let at = test.at("strip") - point(px(20.), px(0.));
    test.cx.simulate_click(at, NONE);
    test.cx.run_until_parked();
    assert_eq!(test.selected(), [Spot::Widget("w".into())]);
    test.tell(News::Panel(None));
    assert!(test.is_drawn("widget 200"));
}

#[gpui::test]
fn drags_keys(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.drag_to("key 0", "key 1", NONE);
    assert_eq!(test.on_keys(), [key(0, "keys"), key(1, "clock")]);
    assert_eq!(test.selected(), [Spot::Key(1)]);
    test.drag_to("key 1", "key 6", Modifiers::control());
    assert_eq!(test.on_keys().len(), 3);
    test.keys("ctrl-z ctrl-z");
    assert_eq!(test.on_keys(), [key(0, "clock"), key(1, "keys")]);
    test.keys("ctrl-shift-z");
    assert_eq!(test.on_keys(), [key(0, "keys"), key(1, "clock")]);
    // Both selected keys move together.
    test.click("key 0");
    test.click_with("key 1", Modifiers::shift());
    test.drag_to("key 0", "key 4", NONE);
    assert_eq!(test.on_keys(), [key(4, "keys"), key(5, "clock")]);
    let calls = test.calls();
    assert_eq!(calls.len(), 1, "one save for all of it: {calls:?}");
}

#[gpui::test]
fn drags_actions_from_the_list(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.drag_to("action builtin/volume", "key 7", NONE);
    assert_eq!(test.on_keys()[2], key(7, "volume"));
    test.drag_to("action builtin/volume", "dial 1", NONE);
    let page = test.page();
    assert_eq!(page.dials[&1].action, "builtin/volume");
    assert!(page.strip[0].dials.is_empty());
    // Keys do not fit on a dial.
    test.drag_to("action builtin/keys", "dial 2", NONE);
    assert_eq!(test.page().dials.len(), 1);
    assert!(test.is_drawn("notice"));
    // Into the middle of the free part, with an edge on the line at 600.
    let from = test.at("action builtin/clock");
    let to = test.strip(708.);
    test.drag(from, to, NONE);
    assert_eq!(test.widgets(), [(200, 200), (600, 200)]);
    assert_eq!(test.page().strip[1].dials, [3]);
    let settings = &test.page().strip[1].item.settings;
    assert_eq!(settings["size"], 40, "the defaults are saved with it");
}

#[gpui::test]
fn moves_and_resizes_widgets(cx: &mut TestAppContext) {
    let mut test = open(cx);
    let (from, to) = (test.strip(300.), test.strip(505.));
    test.drag(from, to, NONE);
    assert_eq!(test.widgets(), [(400, 200)]);
    assert_eq!(
        test.page().strip[0].dials,
        [2],
        "the dial below is linked now"
    );
    let (from, to) = (test.strip(500.), test.strip(550.));
    test.drag(from, to, NONE);
    assert_eq!(test.widgets().len(), 1);
    let free = test.widgets()[0].0;
    assert!((445..=455).contains(&free), "{free}");

    // The right edge snaps to the end, the left one stops at the smallest width.
    let bounds = test.cx.debug_bounds("strip").unwrap();
    let right = test.strip((free + 200) as f32 - 4.);
    test.drag(right, point(bounds.right() - px(3.), right.y), NONE);
    assert_eq!(test.widgets(), [(free, 800 - free)]);
    let left = test.strip(free as f32 + 4.);
    test.drag(left, point(bounds.right(), left.y), NONE);
    assert_eq!(test.widgets(), [(800 - strip::MIN_WIDTH, strip::MIN_WIDTH)]);
    test.keys("ctrl-z ctrl-z ctrl-z ctrl-z");
    assert_eq!(test.widgets(), [(200, 200)]);
}

#[gpui::test]
fn shift_turns_snapping_off(cx: &mut TestAppContext) {
    let mut test = open(cx);
    let right = test.strip(396.);
    let to = test.strip(592.);
    test.drag(right, to, NONE);
    assert_eq!(test.widgets(), [(200, 400)]);
    let right = test.strip(596.);
    let to = test.strip(609.);
    test.drag(right, to, Modifiers::shift());
    let width = test.widgets()[0].1;
    assert!((406..=411).contains(&width), "{width}");
}

#[gpui::test]
fn widgets_swap_and_copy(cx: &mut TestAppContext) {
    let mut test = open(cx);
    let (from, to) = (test.strip(300.), test.strip(700.));
    test.drag(from, to, Modifiers::control());
    assert_eq!(test.widgets(), [(200, 200), (600, 200)]);
    let second = test.page().strip[1].item.id.clone();
    let (from, to) = (test.strip(300.), test.strip(700.));
    test.drag(from, to, NONE);
    let page = test.page();
    assert_eq!(page.strip[0].item.id, second);
    assert_eq!(page.strip[1].item.id, "w");
    // Onto a key: the key has nothing for the strip, so it only moves.
    let (from, to) = (test.strip(700.), test.at("key 7"));
    test.drag(from, to, NONE);
    assert_eq!(test.on_keys()[2], key(7, "volume"));
    assert_eq!(test.widgets().len(), 1);
}

#[gpui::test]
fn links_dials_with_a_click(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.click("widget 200");
    test.click("link 3");
    assert_eq!(test.page().strip[0].dials, [1, 3]);
    test.click("link 1");
    assert_eq!(test.page().strip[0].dials, [3]);
    test.click("choice 1");
    assert_eq!(test.page().strip[0].dials, [0, 3]);
    test.keys("ctrl-z ctrl-z ctrl-z");
    assert_eq!(test.page().strip[0].dials, [1]);
}

#[gpui::test]
fn copies_pastes_and_deletes(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.click("key 0");
    test.keys("shift-right ctrl-c");
    test.click("key 6");
    test.keys("ctrl-v");
    assert_eq!(test.on_keys().len(), 4);
    assert_eq!(test.selected(), [Spot::Key(6), Spot::Key(7)]);
    test.keys("delete");
    assert_eq!(test.on_keys().len(), 2);
    test.click("key 0");
    test.keys("ctrl-d");
    assert_eq!(test.selected(), [Spot::Key(2)]);
    test.keys("ctrl-x ctrl-tab ctrl-v");
    assert_eq!(test.on_keys(), [key(0, "clock")], "on the other page");
    // The widget goes away and its place stays selected.
    test.keys("ctrl-shift-tab");
    test.click("widget 200");
    test.keys("backspace");
    assert_eq!(
        (test.widgets().len(), test.selected()),
        (0, vec![Spot::Gap(300)])
    );
}

#[gpui::test]
fn moves_with_the_keyboard(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.click("key 0");
    test.keys("alt-down");
    assert_eq!(test.on_keys(), [key(1, "keys"), key(4, "clock")]);
    test.click("widget 200");
    test.keys("alt-right alt-right alt-shift-right");
    assert_eq!(test.widgets(), [(220, 210)]);
    test.keys("alt-shift-left alt-left");
    assert_eq!(test.widgets(), [(210, 200)]);
}

#[gpui::test]
fn finds_actions_with_the_keyboard(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.click("key 3");
    test.keys("enter");
    test.cx.simulate_input("sys");
    test.keys("down enter");
    assert_eq!(test.on_keys()[2], key(3, "open"));
    // The deck keeps the place, so the next one replaces it.
    test.keys("down enter");
    assert_eq!(test.on_keys()[2], key(3, "volume"));
    test.keys("escape delete");
    assert_eq!(test.on_keys().len(), 2);
    test.keys("ctrl-k");
    test.cx.simulate_input("second");
    test.keys("enter");
    assert_eq!(test.page().name, "Second");
    assert!(!test.is_drawn("quick"));
}

#[gpui::test]
fn settings_change_the_item(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(1500.)));
    test.click("key 0");
    let settings = |test: &mut Test| test.page().keys[&0].settings.clone();
    test.click("switch seconds");
    assert_eq!(settings(&mut test)["seconds"], true);
    test.click("choice Analog");
    assert_eq!(settings(&mut test)["style"], "Analog");
    test.click("setting size 1");
    assert_eq!(settings(&mut test)["size"], 45);
    // The middle of the box is where its buttons begin.
    let at = test.at("field setting size") - point(px(30.), px(0.));
    test.cx.simulate_click(at, NONE);
    test.keys("ctrl-a");
    test.cx.simulate_input("5");
    assert_eq!(settings(&mut test)["size"], 45, "5 is below the minimum");
    test.cx.simulate_input("5");
    assert_eq!(settings(&mut test)["size"], 55);
    test.keys("up");
    assert_eq!(settings(&mut test)["size"], 60);

    test.click("field title");
    test.cx.simulate_input("Now");
    let title = |test: &mut Test| test.page().keys[&0].look.title.clone();
    assert_eq!(title(&mut test).as_deref(), Some("Now"));
    test.keys("ctrl-z");
    assert_eq!(title(&mut test), None, "typing is one step");
    test.click("advanced");
    test.click("swatch color");
    test.click("preset ff7a6e");
    assert_eq!(test.page().keys[&0].look.color.as_deref(), Some("#ff7a6e"));
    test.keys("escape");
    assert!(!test.is_drawn("color picker"));

    test.click("key 1");
    test.click("shortcut keys");
    test.keys("ctrl-shift-m");
    assert_eq!(test.page().keys[&1].settings["keys"], "ctrl+shift+m");
}

#[gpui::test]
fn picks_an_icon(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.click("key 0");
    test.click("button Choose icon…");
    test.cx.simulate_input("play");
    // The packs are read on a thread of their own.
    test.cx.run_until_parked();
    test.click("icon 0");
    let icon = test.page().keys[&0].look.icon.clone().unwrap();
    assert!(icon.starts_with("ph-bold:play"), "{icon}");
    assert!(!test.is_drawn("icon picker"));
    test.click("reset icon");
    assert_eq!(test.page().keys[&0].look.icon, None);
}

#[gpui::test]
fn saves_after_a_pause_and_follows_the_deck(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.calls();
    test.click("key 0");
    test.keys("delete");
    let calls = test.calls();
    let [Call::SaveProfile(saved)] = calls.as_slice() else {
        panic!("{calls:?}");
    };
    assert_eq!(saved.pages[0].keys.len(), 1);
    test.tell(News::Profile(Box::new(saved.clone())));
    assert!(test.calls().is_empty());

    // From here to the deck.
    test.click("page 1");
    let page = Command::Page {
        id: "second".into(),
    };
    assert_eq!(test.calls(), [Call::Command(page)]);
    // An old status does not take the window back.
    let mut old = status("main");
    old.brightness = 10;
    test.tell(News::Status(old));
    assert_eq!(test.page().name, "Second");
    test.tell(News::Status(status("second")));
    // From the deck to here.
    test.tell(News::Status(status("main")));
    assert_eq!(test.page().name, "Main");
    assert!(test.calls().is_empty());
}

#[gpui::test]
fn changes_wait_for_the_daemon(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.calls();
    test.tell(News::Offline("usrdeckd does not answer.".into()));
    assert!(test.is_drawn("status line"));
    test.click("key 0");
    test.keys("delete");
    assert!(test.calls().is_empty());
    test.tell(News::Connected);
    test.tell(News::Status(status("main")));
    test.tell(News::Profiles(vec![profile()]));
    assert_eq!(test.on_keys(), [key(1, "keys")]);
    assert_eq!(test.calls().len(), 1);
}

#[gpui::test]
fn a_press_on_the_deck_selects(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.click("key 0");
    test.tell(News::Input(Press::KeyDown { key: 6 }));
    assert_eq!(test.selected(), [Spot::Key(0)]);
    test.click("settings");
    test.click("settings Deck");
    test.click("select on press");
    test.click("back to the deck");
    test.tell(News::Input(Press::KeyDown { key: 6 }));
    assert_eq!(test.selected(), [Spot::Key(6)]);
    test.tell(News::Input(Press::DialTurn { dial: 1, steps: 1 }));
    assert_eq!(test.selected(), [Spot::Widget("w".into())]);
    let saved = settings::load(&test.file).unwrap();
    assert!(saved.select_on_press);
}

#[gpui::test]
fn pages_and_profiles(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.click("new page");
    assert_eq!(test.page().name, "Page 3");
    test.keys("f2");
    test.cx.simulate_input("Music");
    test.keys("enter");
    assert_eq!(test.page().name, "Music");
    test.drag_to("page 2", "page 0", NONE);
    let names = |test: &mut Test| {
        test.editor.read_with(test.cx, |this, _| {
            let pages = &this.document.profile().unwrap().pages;
            pages
                .iter()
                .map(|page| page.name.clone())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(names(&mut test), ["Music", "Main", "Second"]);
    test.keys("ctrl-z ctrl-z ctrl-z");
    assert_eq!(names(&mut test), ["Main", "Second"]);

    test.click("profile");
    test.click("menu New profile");
    test.cx.simulate_input("Two");
    test.keys("enter");
    assert_eq!(names(&mut test), ["Page 1"]);
    test.click("profile");
    test.click("menu One");
    assert_eq!(names(&mut test), ["Main", "Second"]);
}

#[gpui::test]
fn pictures_stay_with_their_item(cx: &mut TestAppContext) {
    let mut test = open(cx);
    let picture = |shade: u8| RgbaImage::from_pixel(120, 120, image::Rgba([shade, 0, 0, 255]));
    test.show_picture(Part::Key(0), picture(9));
    test.show_picture(
        Part::Strip,
        RgbaImage::from_fn(800, 100, |x, _| image::Rgba([(x / 200) as u8, 0, 0, 255])),
    );
    // Red is last for GPUI.
    let red = |test: &mut Test, id: &str| {
        let id = id.to_string();
        test.editor.read_with(test.cx, |this, _| {
            let picture = this.pictures.get(&id)?;
            Some((picture.pixels.width(), picture.pixels.get_pixel(0, 0).0[2]))
        })
    };
    assert_eq!(red(&mut test, "a"), Some((120, 9)));
    assert_eq!(red(&mut test, "w"), Some((200, 1)));
    test.drag_to("key 0", "key 3", NONE);
    // The deck still has the old page, so a new picture for key 0 belongs to the moved item.
    test.show_picture(Part::Key(0), picture(10));
    assert_eq!(red(&mut test, "a"), Some((120, 10)));
}

#[gpui::test]
fn a_panel_borrows_empty_keys_too(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.tell(News::Panel(Some("a".into())));
    let arrow = RgbaImage::from_pixel(120, 120, image::Rgba([9, 0, 0, 255]));
    test.show_picture(Part::Key(7), arrow);
    assert!(test.is_drawn("picture on key 7"));
    test.tell(News::Panel(None));
    assert!(!test.is_drawn("picture on key 7"));
}

#[gpui::test]
fn the_window_can_be_narrow(cx: &mut TestAppContext) {
    let test = open(cx);
    test.cx.simulate_resize(size(px(760.), px(560.)));
    test.cx.run_until_parked();
    let deck = test.cx.debug_bounds("deck").unwrap();
    let list = test.cx.debug_bounds("actions").unwrap();
    assert!(deck.right() < list.left(), "{deck:?} {list:?}");
    let inspector = test.cx.debug_bounds("inspector").unwrap();
    assert!(inspector.size.height > px(120.), "{inspector:?}");
}

fn extras(test: &Test<'_>) -> Vec<(Gesture, String)> {
    let page = test
        .editor
        .read_with(&*test.cx, |this, _| this.document.page().cloned());
    let extras = page.unwrap().strip[0].item.extras.clone();
    let extras = extras.into_iter();
    extras
        .map(|extra| (extra.when, extra.item.action.replace("builtin/", "")))
        .collect()
}

#[gpui::test]
fn dials_get_their_own_actions(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(1500.)));
    test.click("widget 200");
    let (press, turn) = (Gesture::Press, Gesture::Turn);
    // From the search.
    test.click("add Press");
    test.cx.simulate_input("vol");
    test.keys("enter");
    assert_eq!(extras(&test), [(press, "volume".into())]);
    // From the list on the right. The clock does not fit on a dial.
    test.drag_to("action builtin/volume", "gesture Turn", NONE);
    test.drag_to("action builtin/clock", "gesture Turn", NONE);
    let volume = || "volume".to_string();
    assert_eq!(extras(&test), [(press, volume()), (turn, volume())]);
    test.keys("ctrl-z");
    assert_eq!(extras(&test), [(press, volume())]);
    test.keys("ctrl-shift-z");
    assert_eq!(extras(&test).len(), 2);
    let id = test.page().strip[0].item.extras[0].item.id.clone();
    test.click(&format!("remove {id}"));
    assert_eq!(extras(&test), [(turn, volume())]);
}

#[gpui::test]
fn a_dial_turns_while_it_is_held(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(1200.)));
    test.drag_to("action builtin/volume", "dial 3", NONE);
    let list = "action builtin/volume";
    test.drag_to(list, "gesture Press", NONE);
    assert!(!test.is_drawn("late press"));
    test.drag_to(list, "gesture Press and turn", NONE);
    assert!(test.is_drawn("late press"));
    let page = test.page();
    let mut held = page.dials[&3].extras_for(Gesture::TurnPressed);
    assert_eq!(held.next().unwrap().action, "builtin/volume");
    // Widgets have it too.
    test.click("widget 200");
    assert!(test.is_drawn("gesture Press and turn"));
}

#[gpui::test]
fn a_double_press_has_actions_too(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(1500.)));
    test.click("key 0");
    test.click("add Double press");
    test.cx.simulate_input("vol");
    assert!(!test.is_drawn("slower press"));
    test.keys("enter");
    assert!(test.is_drawn("slower press"));
    let extras = &test.page().keys[&0].extras;
    assert_eq!(extras.len(), 1);
    assert_eq!(extras[0].when, Gesture::PressTwice);
    test.click("widget 200");
    assert!(test.is_drawn("gesture Double press"));
}

#[gpui::test]
fn extras_have_their_own_settings_and_order(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(1500.)));
    let mut all = actions();
    all[3].fields = vec![
        field("mute", json!(false), FieldKind::Switch),
        field(
            "step",
            json!(5),
            FieldKind::Number {
                min: 1.,
                max: 20.,
                step: 1.,
            },
        ),
    ];
    test.tell(News::Actions(all));
    test.click("widget 200");
    test.drag_to("action builtin/volume", "gesture Press", NONE);
    test.drag_to("action builtin/volume", "gesture Press", NONE);
    let ids = |test: &mut Test<'_>| -> Vec<String> {
        let page = test.page();
        let extras = page.strip[0].item.extras.iter();
        extras.map(|extra| extra.item.id.clone()).collect()
    };
    let first = ids(&mut test);
    // The new one is open. The widget has the same settings.
    test.click(&format!("switch {} mute", first[1]));
    test.click(&format!("setting {} step 1", first[1]));
    let item = test.page().strip[0].item.clone();
    assert_eq!(item.settings, json!({}));
    assert_eq!(
        item.extras[0].item.settings,
        json!({"mute": false, "step": 5})
    );
    assert_eq!(
        item.extras[1].item.settings,
        json!({"mute": true, "step": 6})
    );
    test.click(&format!("Move up {}", first[1]));
    assert_eq!(ids(&mut test), [first[1].clone(), first[0].clone()]);
    // A copy is not the same item.
    test.click("widget 200");
    test.keys("ctrl-d");
    let page = test.page();
    let copy = page
        .strip
        .iter()
        .find(|widget| widget.item.id != "w")
        .unwrap();
    assert_eq!(copy.item.extras.len(), 2);
    assert!(
        copy.item
            .extras
            .iter()
            .all(|extra| !first.contains(&extra.item.id))
    );
}

#[gpui::test]
fn a_widget_without_a_dial_can_get_one(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(1200.)));
    test.click("widget 200");
    test.click("link 1");
    assert!(test.page().strip[0].dials.is_empty());
    assert!(!test.is_drawn("gesture Press"));
    assert!(test.is_drawn("gesture Tap"));
    // The row of the gestures is the last with this name.
    test.click("choice 3");
    assert_eq!(test.page().strip[0].dials, [2]);
    assert!(test.is_drawn("gesture Press"));
}

#[gpui::test]
fn advanced_stays_open(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(1500.)));
    assert!(!test.is_drawn("field accent"));
    test.click("advanced");
    test.click("field accent");
    test.cx.simulate_input("ff8800");
    test.click("field icon color");
    test.cx.simulate_input("00aaff");
    test.click("key 1");
    assert!(test.is_drawn("field accent"));
    let page = test.page();
    assert_eq!(page.keys[&0].look.accent.as_deref(), Some("#ff8800"));
    assert_eq!(page.keys[&0].look.icon_color.as_deref(), Some("#00aaff"));
    assert_eq!(page.keys[&1].look.accent, None);
}

#[gpui::test]
fn help_opens_in_the_browser(cx: &mut TestAppContext) {
    let mut test = open(cx);
    assert!(!test.is_drawn("help"));
    let mut all = actions();
    all[0].help = Some("https://deck.usrutils.org/guide/clock/".into());
    all[1].help = Some("file:///etc/passwd".into());
    all[0].fields[2].help = Some("https://deck.usrutils.org/guide/clock/#styles".into());
    test.tell(News::Actions(all));
    test.click("help style");
    let opened = test.cx.opened_url();
    assert!(opened.is_some_and(|address| address.ends_with("#styles")));
    test.click("help");
    let opened = test.cx.opened_url();
    assert_eq!(
        opened.as_deref(),
        Some("https://deck.usrutils.org/guide/clock/")
    );
    test.click("key 1");
    assert!(!test.is_drawn("help"));
}

#[gpui::test]
fn the_logo_can_be_chosen(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.click("settings");
    test.click("choice #u");
    let logo = |test: &Test<'_>| {
        test.editor
            .read_with(&*test.cx, |this, _| this.settings.logo)
    };
    assert_eq!(logo(&test), crate::settings::Logo::Short);
    let saved = settings::load(&test.file).unwrap();
    assert_eq!(saved.logo, crate::settings::Logo::Short);
}

#[gpui::test]
fn the_deck_gets_the_accent_color(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.click("settings");
    test.click("accent Violet");
    (test.calls)();
    let sent = |test: &mut Test<'_>| -> Vec<Option<String>> {
        let calls = (test.calls)().into_iter();
        let settings = calls.filter_map(|call| match call {
            Call::SaveSettings(settings) => Some(settings.accent),
            _ => None,
        });
        settings.collect()
    };
    // It was chosen before the daemon said what it has.
    test.tell(News::Settings(DaemonSettings::default()));
    assert_eq!(sent(&mut test), [Some("#8b61e3".to_string())]);
    test.click("accent Teal");
    assert_eq!(sent(&mut test), [Some("#068888".to_string())]);
    // Somebody else changed it.
    test.tell(News::Settings(DaemonSettings::default()));
    assert!(sent(&mut test).is_empty());
    let accent = |test: &Test<'_>| {
        let settings = |this: &Editor, _: &gpui::App| this.settings.accent.clone();
        test.editor.read_with(&*test.cx, settings)
    };
    assert_eq!(accent(&test), None);
}

#[gpui::test]
fn a_click_on_nothing_clears_the_selection(cx: &mut TestAppContext) {
    let mut test = open(cx);
    let deck = test.cx.debug_bounds("deck").unwrap();
    let around = test.cx.debug_bounds("around the deck").unwrap();
    let (one, other) = (test.at("key 0"), test.at("key 5"));
    let between = point((one.x + other.x) / 2., (one.y + other.y) / 2.);
    let places = [
        around.origin + point(px(5.), px(5.)),
        deck.origin + point(px(3.), px(40.)),
        between,
    ];
    for at in places {
        test.click("key 1");
        test.cx.simulate_click(at, NONE);
        assert_eq!(test.selected(), [], "{at:?}");
    }
    // The keyboard starts at the first key again, and nothing lands there by accident.
    let before = test.page();
    test.click("action builtin/volume");
    test.keys("ctrl-f enter");
    assert_eq!(test.page(), before);
    test.click("key 1");
    test.cx.simulate_click(between, NONE);
    test.keys("right");
    assert_eq!(test.selected(), [Spot::Key(0)]);
    // What is empty can be selected, also below the settings of something else.
    test.click("key 6");
    assert_eq!(test.selected(), [Spot::Key(6)]);
    test.click("dial 3");
    assert_eq!(test.selected(), [Spot::Dial(3)]);
    let at = test.cx.debug_bounds("inspector").unwrap();
    test.cx
        .simulate_click(at.bottom_right() - point(px(20.), px(8.)), NONE);
    assert_eq!(test.selected(), [Spot::Dial(3)]);
}

#[gpui::test]
fn closing_and_dragging_keep_the_selection(cx: &mut TestAppContext) {
    let mut test = open(cx);
    let around = test.cx.debug_bounds("around the deck").unwrap();
    let empty = around.origin + point(px(5.), px(5.));
    test.click("key 1");
    let at = test.at("key 1");
    test.cx.simulate_mouse_down(at, MouseButton::Right, NONE);
    test.cx.simulate_mouse_up(at, MouseButton::Right, NONE);
    test.cx.run_until_parked();
    let is_open = |test: &Test<'_>| {
        test.editor
            .read_with(&*test.cx, |this, _| this.menu.is_some())
    };
    assert!(is_open(&test));
    test.cx.simulate_click(empty, NONE);
    test.cx.run_until_parked();
    assert!(!is_open(&test));
    assert_eq!(test.selected(), [Spot::Key(1)]);
    test.drag(at, empty, NONE);
    assert_eq!(test.selected(), [Spot::Key(1)]);
    let edge = test.at("right edge 200");
    test.drag(edge, point(edge.x + px(60.), empty.y), NONE);
    assert_eq!(test.selected(), [Spot::Widget("w".into())]);
}

#[gpui::test]
fn a_gap_without_room_is_nothing(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.editor.update(&mut *test.cx, |this, cx| {
        this.document.change_page(None, |page| {
            let mut other = page.strip[0].clone();
            other.item.id = "x".into();
            other.dials.clear();
            other.x = 410;
            page.strip.push(other);
        });
        this.changed(cx);
    });
    test.cx.run_until_parked();
    test.click("key 1");
    let at = test.strip(405.);
    test.cx.simulate_click(at, NONE);
    assert_eq!(test.selected(), []);
}

impl Test<'_> {
    fn right_click(&mut self, name: &str) {
        let at = self.at(name);
        self.cx.simulate_mouse_down(at, MouseButton::Right, NONE);
        self.cx.simulate_mouse_up(at, MouseButton::Right, NONE);
        self.cx.run_until_parked();
    }

    fn is_renaming(&mut self) -> bool {
        self.cx.debug_bounds("name field").is_some()
    }

    fn start_rename(&mut self, way: &str) {
        match way {
            "menu" => {
                self.right_click("page 0");
                self.keys("down enter");
            }
            "double click" => {
                let at = self.at("page 0");
                for click_count in [1, 2] {
                    let button = MouseButton::Left;
                    self.cx.simulate_event(gpui::MouseDownEvent {
                        position: at,
                        modifiers: NONE,
                        button,
                        click_count,
                        first_mouse: false,
                    });
                    self.cx.simulate_event(gpui::MouseUpEvent {
                        position: at,
                        modifiers: NONE,
                        button,
                        click_count,
                    });
                }
                self.cx.run_until_parked();
            }
            _ => self.keys("f2"),
        }
        assert!(self.is_renaming(), "{way}");
        self.cx.simulate_input("New");
    }
}

#[gpui::test]
fn renaming_always_ends(cx: &mut TestAppContext) {
    let mut test = open(cx);
    for way in ["menu", "double click", "f2"] {
        for end in [
            "enter",
            "escape",
            "nothing",
            "key 1",
            "page 1",
            "actions",
            "menu",
            "menu enter",
            "menu escape",
        ] {
            test.start_rename(way);
            match end {
                "enter" | "escape" => test.keys(end),
                "nothing" => {
                    let around = test.cx.debug_bounds("around the deck").unwrap();
                    test.cx
                        .simulate_click(around.origin + point(px(5.), px(5.)), NONE);
                }
                "menu" => test.right_click("key 1"),
                "menu enter" | "menu escape" => {
                    test.right_click("key 1");
                    test.keys("escape");
                    if test.is_renaming() {
                        test.keys(&end[5..]);
                    }
                }
                place => test.click(place),
            }
            test.cx.run_until_parked();
            assert!(!test.is_renaming(), "{way}, then {end}");
            let kept = end != "escape";
            let name = test.editor.read_with(test.cx, |this, _| {
                this.document.profile().unwrap().pages[0].name.clone()
            });
            assert_eq!(name, if kept { "New" } else { "Main" }, "{way}, then {end}");
            match end {
                "key 1" => assert_eq!(test.selected(), [Spot::Key(1)]),
                "page 1" => assert_eq!(test.page().name, "Second"),
                _ => {}
            }
            test.keys("escape");
            test.editor.update(&mut *test.cx, |this, cx| {
                this.open_page("main", cx);
                this.document
                    .change_page(None, |page| page.name = "Main".into());
                this.changed(cx);
            });
            test.cx.run_until_parked();
        }
    }
}

#[gpui::test]
fn an_empty_name_is_not_kept(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.keys("f2");
    test.keys("backspace enter");
    assert_eq!(test.page().name, "Main");
    // Another window is in front now.
    test.keys("f2");
    test.cx.simulate_input("New");
    test.cx.update(|window, _| window.activate_window());
    test.cx.run_until_parked();
    test.cx.deactivate_window();
    test.cx.run_until_parked();
    assert_eq!(test.page().name, "New");
    assert!(!test.is_renaming());
}

#[gpui::test]
fn a_click_leaves_a_field(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.click("key 0");
    test.click("field title");
    test.cx.simulate_input("Now");
    let inspector = test.cx.debug_bounds("inspector").unwrap();
    test.cx
        .simulate_click(inspector.bottom_right() - point(px(20.), px(8.)), NONE);
    test.cx.run_until_parked();
    // The arrow keys belong to the deck again.
    test.keys("right");
    assert_eq!(test.selected(), [Spot::Key(1)]);
    let title = test.page().keys[&0].look.title.clone();
    assert_eq!(title.as_deref(), Some("Now"));
}

#[gpui::test]
fn options_go_back_to_their_defaults(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(1500.)));
    let mut all = actions();
    all[0]
        .fields
        .push(field("tint", json!(""), FieldKind::Color));
    all[0].fields.push(field(
        "zone",
        json!(""),
        FieldKind::Text {
            placeholder: String::new(),
        },
    ));
    test.tell(News::Actions(all));
    let settings = |test: &mut Test<'_>| test.page().keys[&0].settings.clone();
    test.click("key 0");
    for name in ["seconds", "size", "style", "tint", "zone"] {
        assert!(
            !test.is_drawn_by(&format!("reset setting {name}")),
            "{name}"
        );
    }
    test.click("switch seconds");
    test.click("setting size 1");
    test.click("choice Analog");
    for (name, text) in [("tint", "ff8800"), ("zone", "UTC")] {
        // Beside the small buttons at the ends of the field.
        let at = test.at(&format!("field setting {name}"));
        test.cx.simulate_click(at, NONE);
        test.cx.simulate_input(text);
        test.cx.run_until_parked();
    }
    let changed = json!({
        "seconds": true, "size": 45, "style": "Analog", "tint": "#ff8800", "zone": "UTC",
    });
    assert_eq!(settings(&mut test), changed);
    let names = ["zone", "tint", "style", "size", "seconds"];
    for (ix, name) in names.iter().enumerate() {
        test.click(&format!("reset setting {name}"));
        let left = settings(&mut test);
        assert_eq!(
            left.as_object().unwrap().len(),
            names.len() - ix - 1,
            "{name}"
        );
        assert!(left.get(name).is_none());
        assert!(
            !test.is_drawn_by(&format!("reset setting {name}")),
            "{name}"
        );
    }
    let text = test
        .editor
        .read_with(&*test.cx, |this, cx| this.field_texts(cx));
    assert!(
        !text.iter().any(|text| text == "UTC" || text == "#ff8800"),
        "{text:?}"
    );
    // Each was one step.
    test.keys("ctrl-z ctrl-z");
    assert_eq!(settings(&mut test), json!({"seconds": true, "size": 45}));
}

#[gpui::test]
fn the_look_goes_back_too(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(1500.)));
    test.tell(News::Fonts(vec!["Hack".into(), "Noto Sans".into()]));
    test.click("key 0");
    test.click("field title");
    test.cx.simulate_input("Now");
    test.click("advanced");
    test.click("field accent");
    test.cx.simulate_input("ff8800");
    test.click("font");
    test.cx.simulate_input("noto");
    test.keys("enter");
    let look = |test: &mut Test<'_>| test.page().keys[&0].look.clone();
    let changed = Look {
        title: Some("Now".into()),
        accent: Some("#ff8800".into()),
        font: Some("Noto Sans".into()),
        effect: Some(usrdeck_core::effect::Effect::Off),
        ..Look::default()
    };
    test.click("select effect");
    test.keys("down down enter");
    assert_eq!(look(&mut test), changed);
    test.click("reset all");
    let expected = Look {
        title: Some("Now".into()),
        ..Look::default()
    };
    assert_eq!(look(&mut test), expected);
    test.click("reset title");
    assert_eq!(look(&mut test), Look::default());
    test.keys("ctrl-z ctrl-z");
    assert_eq!(look(&mut test), changed);
    test.click("reset font");
    assert_eq!(look(&mut test).font, None);
    test.click("reset effect");
    assert_eq!(look(&mut test).effect, None);
}

fn open_page(test: &mut Test<'_>, name: &str) {
    if !test.is_drawn("back to the deck") {
        test.editor
            .update(test.cx, |this, cx| this.toggle_settings(cx));
        test.cx.run_until_parked();
    }
    test.click(&format!("settings {name}"));
}

fn saved(test: &mut Test<'_>) -> Vec<DaemonSettings> {
    let calls = (test.calls)().into_iter();
    let saved = calls.filter_map(|call| match call {
        Call::SaveSettings(settings) => Some(settings),
        _ => None,
    });
    saved.collect()
}

#[gpui::test]
fn settings_of_the_daemon_go_there_and_back(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(1800.)));
    open_page(&mut test, "Deck");
    assert!(!test.is_drawn("rate 10"));
    let default = DaemonSettings::default();
    test.tell(News::Settings(default.clone()));
    (test.calls)();
    for name in ["rate", "limit", "Temperature", "font of all"] {
        assert!(!test.is_drawn_by(&format!("reset {name}")), "{name}");
    }
    test.click("tray");
    test.click("rate 10");
    assert!(!test.is_drawn("limit 60"));
    test.click("slow when busy");
    test.click("limit 60");
    test.click("slow rate 10");
    test.click("Temperature °F");
    let expected = DaemonSettings {
        tray: false,
        pictures_per_second: 10,
        slow_when_busy: true,
        busy_limit: 60,
        slow_rate: 10,
        units: usrdeck_core::units::Units {
            temperature: usrdeck_core::units::Temperature::Fahrenheit,
            ..Default::default()
        },
        ..default.clone()
    };
    assert_eq!(saved(&mut test).last(), Some(&expected));
    for name in [
        "reset rate",
        "reset limit",
        "reset slow rate",
        "reset Temperature",
    ] {
        test.click(name);
    }
    let expected = DaemonSettings {
        tray: false,
        slow_when_busy: true,
        ..default
    };
    assert_eq!(saved(&mut test).last(), Some(&expected));
}

#[gpui::test]
fn the_time_is_announced_and_shown_at_once(cx: &mut TestAppContext) {
    use usrdeck_core::signal::{DigitAnimation, TimeSignal};
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(1500.)));
    test.tell(News::Settings(DaemonSettings::default()));
    open_page(&mut test, "Deck");
    (test.calls)();
    assert!(!test.is_drawn("Change of the digits Fade"));
    test.click("Announce the time Quarter");
    test.click("Change of the digits Fade");
    test.click("Seconds before 15");
    test.click("Seconds after 5");
    let expected = DaemonSettings {
        time_signal: TimeSignal::Quarter,
        time_signal_animation: DigitAnimation::Fade,
        time_signal_before: 15,
        time_signal_after: 5,
        ..DaemonSettings::default()
    };
    assert_eq!(saved(&mut test).last(), Some(&expected));
    test.click("button Show it now");
    assert_eq!((test.calls)(), [Call::ShowTime]);
    test.click("reset Change of the digits");
    test.click("reset Seconds before");
    test.click("reset Seconds after");
    test.click("reset Announce the time");
    assert_eq!(saved(&mut test).pop(), Some(DaemonSettings::default()));
}

#[gpui::test]
fn effects_of_the_deck_and_of_an_item(cx: &mut TestAppContext) {
    use usrdeck_core::effect::Effect;
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(1800.)));
    test.tell(News::Settings(DaemonSettings::default()));
    open_page(&mut test, "Deck");
    assert!(!test.is_drawn("samples of effects"));
    test.click("Effect of keys Push");
    test.click("Effect of dials and touch Glow");
    let expected = DaemonSettings {
        key_effect: Effect::Push,
        dial_effect: Effect::Glow,
        ..DaemonSettings::default()
    };
    assert_eq!(saved(&mut test).last(), Some(&expected));
    assert!(test.is_drawn("samples of effects"));
    let colored = DaemonSettings {
        effect_color: Some("#ff8800".into()),
        ..expected
    };
    test.tell(News::Settings(colored));
    test.click("reset color of effects");
    test.click("reset Effect of keys");
    test.click("reset Effect of dials and touch");
    assert_eq!(saved(&mut test).pop(), Some(DaemonSettings::default()));
    assert!(!test.is_drawn("samples of effects"));
}

#[gpui::test]
fn fonts_of_all_decks_and_of_one(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(2000.)));
    test.tell(News::Fonts(vec!["Hack".into(), "Noto Sans".into()]));
    test.tell(News::Settings(DaemonSettings::default()));
    open_page(&mut test, "Deck");
    test.click("font of all");
    test.cx.simulate_input("noto");
    test.keys("enter");
    test.click("font of deck");
    test.cx.simulate_input("hack");
    test.keys("enter");
    let last = saved(&mut test).pop().unwrap();
    assert_eq!(last.font.as_deref(), Some("Noto Sans"));
    assert_eq!(last.decks["test"].font.as_deref(), Some("Hack"));
    test.click("reset font of deck");
    test.click("reset font of all");
    assert_eq!(saved(&mut test).pop(), Some(DaemonSettings::default()));
}

fn statistics(days: &[(&str, u64)]) -> Statistics {
    use usrdeck_core::stats::{Day, Year};
    let days = days.iter().map(|(name, presses)| {
        let day = Day {
            keys: [(0, *presses), (5, 1)].into(),
            actions: [("builtin/clock".to_string(), *presses)].into(),
            ..Day::default()
        };
        (name.to_string(), day)
    });
    Statistics {
        is_on: true,
        years: vec![2025, 2026],
        year: Year {
            year: 2026,
            days: days.collect(),
            ..Year::default()
        },
    }
}

#[gpui::test]
fn statistics_ask_before_they_are_deleted(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(1800.)));
    test.tell(News::Settings(DaemonSettings::default()));
    (test.calls)();
    open_page(&mut test, "Statistics");
    let asked = |test: &mut Test<'_>| -> Vec<Call> {
        let calls = (test.calls)().into_iter();
        let about = |call: &Call| matches!(call, Call::Statistics { .. } | Call::DeleteStatistics);
        calls.filter(about).collect()
    };
    assert_eq!(asked(&mut test), [Call::Statistics { year: None }]);
    test.click("statistics");
    assert!(saved(&mut test).pop().unwrap().statistics);
    test.tell(News::Statistics(Box::new(statistics(&[
        ("03-01", 12),
        ("03-02", 3),
    ]))));
    test.click("button Delete…");
    test.click("button Keep");
    assert!(asked(&mut test).is_empty());
    test.click("button Delete…");
    test.click("button Delete for good");
    let expected = [Call::DeleteStatistics, Call::Statistics { year: None }];
    assert_eq!(asked(&mut test), expected);
    // Nothing is asked any more when the page is closed.
    test.click("back to the deck");
    test.cx.executor().advance_clock(Duration::from_secs(60));
    test.cx.run_until_parked();
    assert!(asked(&mut test).is_empty());
}

#[gpui::test]
fn chooses_between_decks_and_tells_about_one(cx: &mut TestAppContext) {
    let mut test = open(cx);
    let deck = |id: &str, is_chosen| DeckStatus {
        deck: DeckInfo {
            id: id.into(),
            ..status("main").deck.unwrap()
        },
        problem: None,
        is_chosen,
        profile: "one".into(),
        page: "main".into(),
    };
    test.tell(News::Decks(vec![
        deck("AAAA1111", true),
        deck("BBBB2222", false),
    ]));
    test.click("deck state");
    test.keys("down down enter");
    let uses = |call: &Call| matches!(call, Call::UseDeck { .. });
    let used: Vec<_> = (test.calls)().into_iter().filter(uses).collect();
    let second = Call::UseDeck {
        deck: Some("BBBB2222".into()),
    };
    assert_eq!(used, [second]);
    test.click("deck state");
    test.keys("down down down enter");
    let details = |test: &mut Test<'_>| {
        let calls = (test.calls)().into_iter();
        calls.filter(|call| *call == Call::DeckDetails).count()
    };
    assert_eq!(details(&mut test), 1);
    test.tell(News::Details(Some(Box::new(DeckDetails {
        deck: status("main").deck.unwrap(),
        facts: Default::default(),
        traffic: Default::default(),
        limit: 30,
        is_slowed: false,
        processor: None,
    }))));
    test.click("button Copy");
    let text = test.cx.read_from_clipboard().and_then(|item| item.text());
    assert!(text.unwrap().contains("Serial number: test\n"));
    test.cx.executor().advance_clock(Duration::from_secs(1));
    test.cx.run_until_parked();
    assert_eq!(details(&mut test), 1);
}

impl Test<'_> {
    /// Opens the menu of something and chooses an entry by its name.
    fn choose(&mut self, on: &str, entry: &str) {
        self.right_click(on);
        self.click(&format!("menu {entry}"));
    }

    fn show(&mut self) -> usrdeck_core::show::Show {
        self.editor.read_with(self.cx, |this, _| {
            let profile = this.document.profile().unwrap();
            profile.pages[0].shows[0].clone()
        })
    }

    fn profile(&mut self) -> Profile {
        self.editor.read_with(self.cx, |this, _| {
            let profile = this.document.profile().unwrap();
            (**profile).clone()
        })
    }
}

#[gpui::test]
fn keys_become_a_slideshow(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.click("key 0");
    test.click_with("key 1", Modifiers::control());
    test.choose("key 1", "Make a slideshow");
    let show = test.show();
    assert_eq!((show.keys, show.every), (vec![0, 1], Some(10)));
    assert_eq!(show.slides[0].keys.len(), 2);
    assert!(show.slides[1].keys.is_empty());

    // An action goes on the slide that is open.
    test.click("slide 2");
    assert_eq!(test.on_keys(), []);
    test.drag_to("action builtin/volume", "key 1", NONE);
    let show = test.show();
    assert_eq!(show.slides[1].keys[&1].action, "builtin/volume");
    assert_eq!(show.slides[0].keys[&1].action, "builtin/keys");

    test.click("add slide");
    assert_eq!(test.show().slides.len(), 3);
    test.click("slide 1");
    assert_eq!(test.on_keys(), [key(0, "clock"), key(1, "keys")]);
    // The deck goes along.
    let slides: Vec<_> = test
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            Call::Command(Command::Slide { index, .. }) => Some(index),
            _ => None,
        })
        .collect();
    assert_eq!(slides, [1, 2, 0]);

    for _ in 0..4 {
        test.keys("ctrl-z");
    }
    let shows = test.profile().pages[0].shows.len();
    assert_eq!(shows, 0);
    assert_eq!(test.on_keys(), [key(0, "clock"), key(1, "keys")]);
}

#[gpui::test]
fn slides_move_and_go(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.choose("key 0", "Make a slideshow");
    test.click("slide menu");
    test.click("menu Duplicate slide");
    let show = test.show();
    assert_eq!(show.slides.len(), 3);
    assert_ne!(show.slides[0].keys[&0].id, show.slides[1].keys[&0].id);
    test.click("slide menu");
    test.click("menu Move forward");
    assert!(test.show().slides[1].keys.is_empty());
    test.click("slide menu");
    test.click("menu Remove slide");
    assert_eq!(test.show().slides.len(), 2);
    test.click("slide 1");
    test.click("slide menu");
    test.click("menu End slideshow, keep this slide");
    assert!(test.profile().pages[0].shows.is_empty());
    assert_eq!(test.on_keys(), [key(0, "clock"), key(1, "keys")]);
}

#[gpui::test]
fn the_window_follows_a_slideshow_only_from_outside(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.choose("key 0", "Make a slideshow");
    let id = test.show().id;
    let tell = |test: &mut Test<'_>, index| {
        let show = id.clone();
        test.tell(News::Slide { show, index });
    };
    tell(&mut test, 1);
    assert_eq!(test.on_keys(), [key(0, "clock"), key(1, "keys")]);
    test.click("key 1");
    tell(&mut test, 1);
    assert_eq!(test.on_keys(), [key(1, "keys")]);
}

#[gpui::test]
fn a_part_of_the_strip_becomes_a_slideshow(cx: &mut TestAppContext) {
    let mut test = open(cx);
    let at = test.strip(300.);
    test.cx.simulate_click(at, NONE);
    test.editor.update(test.cx, |this, cx| this.make_show(cx));
    test.cx.run_until_parked();
    let part = test.show().strip.unwrap();
    assert_eq!((part.x, part.width), (200, 200));
    // Its edges are walls.
    let right = test.strip(396.);
    let to = test.strip(592.);
    test.drag(right, to, NONE);
    assert_eq!(test.widgets(), [(200, 200)]);
}

#[gpui::test]
fn a_slideshow_has_settings(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.choose("key 0", "Make a slideshow");
    test.click("change");
    test.click("menu Slide up");
    test.click("choice Slow");
    let change = test.show().change;
    assert_eq!(
        (change.kind, change.ms),
        (usrdeck_core::show::ChangeKind::SlideUp, 800)
    );
    test.click("choice Only by hand");
    assert_eq!(test.show().every, None);
    test.click("choice By itself");
    assert_eq!(test.show().every, Some(10));
    test.keys("ctrl-z ctrl-z ctrl-z ctrl-z");
    assert_eq!(test.show().change, usrdeck_core::show::Change::default());
}

/// With the folder of the daemon.
fn with_folders(test: &mut Test<'_>) {
    let mut all = actions();
    let mut folder = all[1].clone();
    folder.id = crate::folders::FOLDER.into();
    folder.name = "Folder".into();
    folder.fields = vec![field(
        "page",
        json!(""),
        FieldKind::Text {
            placeholder: String::new(),
        },
    )];
    all.push(folder);
    test.tell(News::Actions(all));
}

#[gpui::test]
fn a_folder_has_a_page_inside(cx: &mut TestAppContext) {
    let mut test = open(cx);
    with_folders(&mut test);
    test.drag_to("action builtin/folder", "key 2", NONE);
    let profile = test.profile();
    assert_eq!(profile.pages.len(), 3);
    assert_eq!(profile.pages[2].parent.as_deref(), Some("main"));
    assert!(test.is_drawn("page 1") && !test.is_drawn("page 2"));
    // The page is no setting that somebody types.
    assert!(!test.is_drawn("field setting page"));

    assert!(test.is_drawn("field folder name"));
    test.choose("key 2", "Open folder");
    assert_eq!(test.on_keys(), [key(0, "folder-back")]);
    assert!(!test.is_drawn("page 1"));
    test.click("out of the folder");
    assert_eq!(test.page().id, "main");

    // Cut and pasted on another page it keeps what is inside.
    test.click("key 2");
    test.keys("ctrl-x");
    assert_eq!(test.profile().pages.len(), 2);
    test.click("page 1");
    test.click("key 5");
    test.keys("ctrl-v");
    let profile = test.profile();
    assert_eq!(profile.pages.len(), 3);
    assert_eq!(profile.pages[2].parent.as_deref(), Some("second"));
    assert_eq!(profile.pages[2].keys.len(), 1);
    test.keys("ctrl-z");
    assert_eq!(test.profile().pages.len(), 2);
}

#[gpui::test]
fn pinned_items_are_on_all_pages(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.choose("key 0", "Pin to all pages");
    test.click("page 1");
    assert_eq!(test.on_keys(), [key(0, "clock")]);
    test.choose("key 0", "Unpin");
    test.click("page 0");
    assert_eq!(test.on_keys(), [key(1, "keys")]);
    test.keys("ctrl-z ctrl-z");
    assert_eq!(test.on_keys(), [key(0, "clock"), key(1, "keys")]);
}

fn menu_of(test: &mut Test<'_>) -> Option<usrdeck_core::model::Menu> {
    test.page().strip[0].item.menu.clone()
}

#[gpui::test]
fn holding_a_widget_opens_a_menu(cx: &mut TestAppContext) {
    use usrdeck_core::action::{MenuHint, Suggestion};
    let mut test = open(cx);
    let suggestion = |title: &str| Suggestion {
        action: "builtin/volume".into(),
        settings: json!({"step": 5}),
        title: title.into(),
        icon: "ph-bold:clock".into(),
    };
    test.cx.simulate_resize(size(px(1180.), px(1700.)));
    let mut all = actions();
    all[3].menu = Some(MenuHint {
        left: suggestion("Previous"),
        right: suggestion("Next"),
        is_on: false,
    });
    test.tell(News::Actions(all.clone()));
    let at = test.strip(300.);
    test.cx.simulate_click(at, NONE);
    test.click("hold menu");
    let menu = menu_of(&mut test).unwrap();
    let left = menu.left.unwrap();
    assert_eq!(left.look.title.as_deref(), Some("Previous"));
    assert_eq!(left.settings, json!({"step": 5}));

    test.click(&format!("remove {}", left.id));
    assert!(menu_of(&mut test).unwrap().left.is_none());
    test.drag_to("action builtin/volume", "gesture Left", NONE);
    assert!(menu_of(&mut test).unwrap().left.is_some());
    test.click("hold menu");
    assert_eq!(menu_of(&mut test), None);
    test.keys("ctrl-z ctrl-z ctrl-z");
    assert_eq!(menu_of(&mut test).unwrap().left.unwrap().id, left.id);

    // New widgets have it at once when the action says so.
    all[3].menu.as_mut().unwrap().is_on = true;
    test.tell(News::Actions(all));
    let (from, to) = (test.at("action builtin/volume"), test.strip(700.));
    test.drag(from, to, NONE);
    assert!(test.page().strip[1].item.menu.is_some());
}

#[gpui::test]
fn sizes_and_looks_can_be_pasted(cx: &mut TestAppContext) {
    let mut test = open(cx);
    let (from, to) = (test.at("action builtin/volume"), test.strip(700.));
    test.drag(from, to, NONE);
    let ids: Vec<_> = test
        .page()
        .strip
        .iter()
        .map(|w| w.item.id.clone())
        .collect();
    test.editor.update(test.cx, |this, cx| {
        this.document
            .change_page(None, |page| page.strip[1].width = 100);
        this.copied_width = Some(300);
        this.select(ids.iter().cloned().map(Spot::Widget).collect(), cx);
        this.paste_size(cx);
    });
    test.cx.run_until_parked();
    let widgets = test.widgets();
    let second = widgets[1];
    assert_eq!(widgets[0], (200, 300.min(second.0 - 200)));
    assert_eq!(second.0 + second.1, 800);
}

#[gpui::test]
fn the_strip_has_a_background(cx: &mut TestAppContext) {
    let mut test = open(cx);
    let at = test.strip(100.);
    test.cx.simulate_click(at, NONE);
    test.click("strip background");
    test.cx.simulate_input("volume");
    test.cx.run_until_parked();
    test.keys("enter");
    let background = test.page().strip_background.unwrap();
    assert_eq!(background.action, "builtin/volume");
    assert_eq!(test.selected(), [Spot::Background]);
    test.keys("delete");
    assert_eq!(test.page().strip_background, None);
    test.keys("ctrl-z");
    assert!(test.page().strip_background.is_some());
    // The same with the mouse, from its settings and from those of the empty strip.
    test.click("remove background");
    assert_eq!(test.page().strip_background, None);
    assert!(test.selected().is_empty());
    test.keys("ctrl-z");
    test.cx.simulate_click(at, NONE);
    test.click("remove background");
    assert_eq!(test.page().strip_background, None);
}

fn plugin(id: &str, kind: usrdeck_core::ipc::PluginKind) -> PluginInfo {
    PluginInfo {
        id: id.into(),
        name: id.into(),
        version: "1".into(),
        author: String::new(),
        kind,
        running: true,
        problem: None,
        removed: false,
        changed: false,
        options: None,
        wants: Vec::new(),
        granted: None,
        hash: String::new(),
        apis: Vec::new(),
    }
}

#[gpui::test]
fn standby_is_set_up_in_the_settings(cx: &mut TestAppContext) {
    use usrdeck_core::standby::{Standby, StandbyShows};
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(1900.)));
    test.tell(News::Settings(DaemonSettings::default()));
    open_page(&mut test, "Deck");
    test.calls();
    let last = |test: &mut Test<'_>| saved(test).pop().expect("saved");
    assert!(!test.is_drawn("After 5"));
    test.click("standby");
    assert!(last(&mut test).standby.on);
    test.click("After 5");
    assert_eq!(last(&mut test).standby.minutes, 5);
    // The field follows, and takes a number of its own.
    let field = |test: &mut Test<'_>| {
        test.editor
            .read_with(test.cx, |this, cx| this.standby_texts(cx))
    };
    assert_eq!(field(&mut test), ["5", "15"]);
    test.click("standby min");
    test.keys("ctrl-a 4 2");
    assert_eq!(last(&mut test).standby.minutes, 42);
    test.keys("up");
    assert_eq!(last(&mut test).standby.minutes, 43);
    // What is no number is not saved, and does not stay.
    test.keys("ctrl-a 0");
    assert!(saved(&mut test).is_empty());
    assert_eq!(field(&mut test)[0], "0");
    test.keys("enter");
    assert_eq!(field(&mut test)[0], "43");
    test.click("reset After");
    assert_eq!(last(&mut test).standby.minutes, 10);
    assert_eq!(field(&mut test)[0], "10");
    test.click("After Only by button");
    assert_eq!(last(&mut test).standby.minutes, 0);
    assert_eq!(field(&mut test)[0], "");
    test.click("standby min");
    test.keys("7");
    assert_eq!(last(&mut test).standby.minutes, 7);
    test.click("After 10");
    test.calls();
    test.click("standby %");
    test.keys("ctrl-a 8");
    assert_eq!(last(&mut test).standby.brightness, 8);
    // Black has no brightness.
    test.click("Shows Black");
    assert!(!test.is_drawn("standby %"));
    assert!(!test.is_drawn("items work"));
    test.click("Shows Another profile");
    test.click("items work");
    let standby = last(&mut test).standby;
    assert!(standby.items_work);
    assert_eq!(standby.shows, StandbyShows::Profile);
    // Only for this deck: the common ones stay.
    test.click("standby of deck");
    test.click("After 30");
    let settings = last(&mut test);
    let own = settings.decks.values().next().unwrap().standby.as_ref();
    assert_eq!(own.unwrap().minutes, 30);
    assert_eq!(settings.standby.minutes, 10);
    test.click("standby of deck");
    let settings = last(&mut test);
    assert!(settings.decks.is_empty());
    assert_ne!(settings.standby, Standby::default());
    assert_eq!(field(&mut test)[0], "10");
}

#[gpui::test]
fn a_profile_for_standby_is_made_and_chosen(cx: &mut TestAppContext) {
    use usrdeck_core::standby::StandbyShows;
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(1900.)));
    let mut settings = DaemonSettings::default();
    settings.standby.on = true;
    settings.standby.shows = StandbyShows::Profile;
    settings.standby.profile = Some("deleted".into());
    test.tell(News::Settings(settings));
    open_page(&mut test, "Deck");
    let before = test.page();
    test.calls();
    test.click("button Make one with a clock");
    let calls = test.calls();
    let new = calls.iter().position(|call| match call {
        Call::SaveProfile(profile) => profile.name == "Standby",
        _ => false,
    });
    let named = calls.iter().position(|call| match call {
        Call::SaveSettings(settings) => settings.standby.profile.is_some(),
        _ => false,
    });
    assert!(new.unwrap() < named.unwrap());
    // Neither here nor on the deck does it open.
    assert!(!calls.iter().any(|call| matches!(call, Call::Command(_))));
    assert_eq!(test.page().id, before.id);
    assert!(!test.is_drawn("button Make one with a clock"));
    test.click("standby profile");
    test.click("menu One");
    let chosen = saved(&mut test).pop().unwrap().standby.profile;
    assert_eq!(chosen.as_deref(), Some("one"));
}

#[gpui::test]
fn the_view_of_a_closed_deck_is_set_up(cx: &mut TestAppContext) {
    use usrdeck_core::closed::{Closed, ClosedShows};
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(2400.)));
    test.tell(News::Settings(DaemonSettings::default()));
    open_page(&mut test, "Deck");
    test.calls();
    let last = |test: &mut Test<'_>| saved(test).pop().expect("saved");
    let shows = |name: &str| format!("When usrdeck is closed {name}");
    let brightness = "Brightness when closed 15";
    assert!(!test.is_drawn(brightness) && !test.is_drawn("closed of deck"));
    // Nobody knows how the logo looks.
    assert!(test.is_drawn("closed preview") && test.is_drawn("closed logo"));
    test.click(&shows("Black"));
    assert_eq!(last(&mut test).closed.shows, ClosedShows::Black);
    assert!(!test.is_drawn("closed logo") && !test.is_drawn("part 0"));
    test.click("button Show on the deck");
    let black = Closed {
        shows: ClosedShows::Black,
        ..Closed::default()
    };
    let closed = Some(black);
    assert_eq!(test.calls(), [Call::ShowClosed { closed }]);
    // The page as it is now.
    let key = image::RgbaImage::from_pixel(120, 120, image::Rgba([9, 0, 0, 255]));
    test.show_picture(Part::Key(0), key);
    assert!(!test.is_drawn(brightness));
    test.click(&shows("Last view"));
    assert!(test.is_drawn("part 0"));
    test.click(brightness);
    assert_eq!(last(&mut test).closed.brightness, Some(15));
    test.click("reset Brightness when closed");
    assert_eq!(last(&mut test).closed.brightness, None);

    test.click(&shows("Own picture"));
    assert!(test.is_drawn("closed logo"));
    let file = test.file.with_file_name("closed.png");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    image::RgbaImage::from_pixel(300, 100, image::Rgba([9, 80, 200, 255]))
        .save(&file)
        .unwrap();
    test.click("button Choose…");
    // The deck gets settings of its own before the file is chosen. The picture goes there.
    test.click("closed of deck");
    test.calls();
    test.cx.simulate_path_prompt_response(|_| Some(vec![file]));
    test.cx.run_until_parked();
    let settings = last(&mut test);
    let own = settings.decks.values().next().unwrap().closed.clone();
    let own = own.unwrap();
    assert!(own.picture.is_some());
    assert_eq!(settings.closed.picture, None);
    // Every key and the strip has its part.
    let parts = test
        .editor
        .read_with(test.cx, |this, _| this.closed_parts());
    let parts = parts.unwrap().unwrap();
    assert_eq!(parts.len(), 9);
    assert!(parts[8].width > parts[0].width * 5);
    assert!(test.is_drawn("part 8"));

    test.click("closed of deck");
    assert!(last(&mut test).decks.is_empty());
    test.click(&format!("reset {}", shows("").trim()));
    assert_eq!(last(&mut test).closed, Closed::default());

    // A picture that is gone.
    let gone = Closed {
        shows: ClosedShows::Picture,
        picture: Some(format!("image:{}", "0".repeat(32))),
        brightness: None,
    };
    test.tell(News::Settings(DaemonSettings {
        closed: gone,
        ..DaemonSettings::default()
    }));
    assert!(test.is_drawn("closed logo") && !test.is_drawn("part 0"));
    test.click("reset closed picture");
    assert_eq!(last(&mut test).closed.picture, None);

    // Another program has the deck.
    let mut blocked = status("main");
    blocked.layout = blocked.deck.take();
    test.tell(News::Status(blocked));
    assert!(test.is_drawn("closed preview") && !test.is_drawn("button Show on the deck"));
}

#[cfg(not(windows))]
#[gpui::test]
fn notifications_have_to_be_turned_on(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(2600.)));
    test.tell(News::Settings(DaemonSettings::default()));
    open_page(&mut test, "Deck");
    assert!(!test.is_drawn("Seconds on the deck 8"));
    test.click("Notifications on the deck");
    assert!(saved(&mut test).pop().unwrap().notices.on);
    // The page asks for the apps when it opens.
    test.tell(News::NoticeApps(vec!["Mail".into(), "Chat".into()]));
    test.click("Seconds on the deck 8");
    test.click("leave out Chat");
    let notices = saved(&mut test).pop().unwrap().notices;
    let chat = ["Chat".to_owned()];
    assert_eq!((notices.seconds, &notices.without[..]), (8, &chat[..]));
    test.click("leave out Chat");
    let settings = saved(&mut test).pop().unwrap();
    assert!(settings.notices.without.is_empty());
    test.click("button Show an example");
    assert_eq!(test.calls(), [Call::ShowNotice]);
}

#[gpui::test]
fn snow_has_to_be_turned_on(cx: &mut TestAppContext) {
    use usrdeck_core::sky::{Amount, ChosenHalf, Half, HalfFrom, Kind, SnowWhen, Winter};
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(2600.)));
    test.tell(News::Settings(DaemonSettings::default()));
    open_page(&mut test, "Deck");
    assert!(!test.is_drawn("How much snow Much"));
    test.calls();
    test.click("Snow on the deck In winter");
    // Another choice can mean another winter.
    assert!(matches!(
        test.calls().as_slice(),
        [Call::SaveSettings(_), Call::Winter]
    ));
    test.tell(News::Winter(Winter {
        half: Some(Half::North),
        from: HalfFrom::Zone,
        is_winter: true,
    }));
    test.click("How much snow Much");
    test.click("Where you live South");
    let snow = saved(&mut test).pop().unwrap().snow;
    assert_eq!(
        (snow.when, snow.amount, snow.half),
        (SnowWhen::InWinter, Amount::Much, ChosenHalf::South)
    );
    test.click("button Let it snow");
    assert_eq!(test.calls(), [Call::ShowFall { kind: Kind::Snow }]);
}

#[gpui::test]
fn a_deck_in_standby_can_be_woken(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.tell(News::Settings(DaemonSettings::default()));
    assert!(!test.is_drawn("button Wake"));
    open_page(&mut test, "Deck");
    test.cx.simulate_resize(size(px(1180.), px(1900.)));
    test.calls();
    let turn = |is_on| [Call::Command(Command::Standby { is_on })];
    // Also while it is off.
    test.click("button Start standby");
    assert_eq!(test.calls(), turn(true));
    let mut resting = status("a");
    resting.standby = true;
    test.tell(News::Status(resting));
    test.click("button Wake");
    assert_eq!(test.calls(), turn(false));
    test.editor
        .update(test.cx, |this, cx| this.toggle_settings(cx));
    test.cx.run_until_parked();
    test.click("button Wake");
    assert_eq!(test.calls(), turn(false));
    test.tell(News::Status(status("a")));
    assert!(!test.is_drawn("status line"));
}

#[gpui::test]
fn plugins_run_while_their_settings_are_open(cx: &mut TestAppContext) {
    use usrdeck_core::ipc::PluginKind;
    let mut test = open(cx);
    let mut weather = plugin("weather", PluginKind::BuiltIn);
    weather.changed = true;
    weather.problem = Some("Its files were changed, so it is off.".into());
    let all = vec![
        plugin("discord", PluginKind::BuiltIn),
        plugin("other", PluginKind::Native),
        weather.clone(),
    ];
    test.tell(News::Plugins(all.clone()));
    let looks = |test: &mut Test<'_>| {
        let calls = test.calls().into_iter().filter_map(|call| match call {
            Call::LookAtPlugins { ids } => Some(ids),
            _ => None,
        });
        calls.collect::<Vec<_>>()
    };
    assert!(looks(&mut test).is_empty());
    open_page(&mut test, "Plugins");
    assert_eq!(looks(&mut test), [["discord"]]);
    assert!(!test.is_drawn("restore discord"));
    test.click("restore weather");
    let add = Call::AddPlugin {
        id: "weather".into(),
    };
    assert!(test.calls().contains(&add));
    let mut restored = all;
    (restored[2].changed, restored[2].problem) = (false, None);
    test.tell(News::Plugins(restored));
    assert_eq!(looks(&mut test), [["discord", "weather"]]);
    test.keys("escape");
    assert_eq!(looks(&mut test), [Vec::<String>::new()]);
}

#[gpui::test]
fn plugins_hear_that_the_settings_of_their_item_are_open(cx: &mut TestAppContext) {
    use usrdeck_core::ipc::PluginKind;
    let mut test = open(cx);
    test.tell(News::Plugins(vec![
        plugin("builtin", PluginKind::BuiltIn),
        plugin("weather", PluginKind::BuiltIn),
    ]));
    let looks = |test: &mut Test<'_>| {
        let calls = test.calls().into_iter().filter_map(|call| match call {
            Call::LookAtPlugins { ids } => Some(ids),
            _ => None,
        });
        calls.collect::<Vec<_>>().pop()
    };
    test.click("key 5");
    looks(&mut test);
    test.click("key 0");
    assert_eq!(looks(&mut test), Some(vec!["builtin".into()]));
    test.click("key 5");
    assert_eq!(looks(&mut test), Some(Vec::new()));
}

#[gpui::test]
fn plugins_have_settings_and_can_be_removed(cx: &mut TestAppContext) {
    use usrdeck_core::ipc::PluginKind;
    let mut test = open(cx);
    let mut discord = plugin("discord", PluginKind::BuiltIn);
    let text = FieldKind::Text {
        placeholder: String::new(),
    };
    discord.options = Some(Options {
        status: "Connected".into(),
        fields: vec![
            field("client", json!(""), text),
            field("quiet", json!(false), FieldKind::Switch),
        ],
        buttons: vec![PluginButton {
            id: "login".into(),
            label: "Sign in".into(),
            note: String::new(),
            is_on: true,
        }],
        ..Options::default()
    });
    test.tell(News::Plugins(vec![discord.clone()]));
    test.editor.update(test.cx, |this, cx| {
        this.open_settings(Category::Plugins, cx)
    });
    test.cx.run_until_parked();
    test.calls();

    // Not every letter, but before a button that may need it.
    test.click("field setting plugin discord client");
    test.cx.simulate_input("1234");
    test.click("button Sign in");
    test.click("switch plugin discord quiet");
    let calls = test.calls();
    let options: Vec<_> = calls
        .iter()
        .filter_map(|call| match call {
            Call::SetPluginOptions { id, values } => Some((id.as_str(), values.clone())),
            _ => None,
        })
        .collect();
    let map = |value: serde_json::Value| value.as_object().unwrap().clone();
    assert_eq!(
        options,
        [
            ("discord", map(json!({"client": "1234"}))),
            ("discord", map(json!({"quiet": true}))),
        ]
    );
    let is_press = |call: &Call| matches!(call, Call::PressPluginButton { .. });
    assert!(calls.iter().any(is_press));

    test.click("remove discord");
    assert!(
        !test
            .calls()
            .iter()
            .any(|call| matches!(call, Call::RemovePlugin { .. }))
    );
    test.click("button Remove");
    assert!(
        test.calls()
            .iter()
            .any(|call| matches!(call, Call::RemovePlugin { .. }))
    );
    discord.removed = true;
    test.tell(News::Plugins(vec![discord]));
    test.click("add discord");
    assert!(
        test.calls()
            .iter()
            .any(|call| matches!(call, Call::AddPlugin { .. }))
    );
}

#[gpui::test]
fn code_runs_only_after_a_yes(cx: &mut TestAppContext) {
    use usrdeck_core::grant::{CodeState, Permission, SubjectKind};
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(1700.)));
    let state = CodeState {
        subject: "a".into(),
        kind: SubjectKind::Item,
        name: "Clock".into(),
        profile: Some("one".into()),
        hash: "abc".into(),
        wants: vec![Permission::System, Permission::Commands],
        granted: None,
    };
    test.tell(News::Code(vec![state.clone()]));
    test.click("key 1");
    assert!(!test.is_drawn("grants a"));
    test.click("key 0");
    test.click("button Run it");
    let granted = |calls: Vec<Call>| {
        calls.into_iter().find_map(|call| match call {
            Call::Grant {
                hash, permissions, ..
            } => Some((hash, permissions)),
            _ => None,
        })
    };
    // Commands are not ticked.
    let expected = ("abc".to_string(), vec![Permission::System]);
    assert_eq!(granted(test.calls()), Some(expected));

    // A tick belongs to the code that was seen.
    test.click("allow commands");
    test.tell(News::Code(vec![CodeState {
        hash: "other".into(),
        ..state
    }]));
    test.click("button Run it");
    let expected = ("other".to_string(), vec![Permission::System]);
    assert_eq!(granted(test.calls()), Some(expected));
}

#[gpui::test]
fn a_slide_stays_for_its_own_time(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.choose("key 0", "Make a slideshow");
    let stays = |test: &mut Test<'_>| -> Vec<Option<u32>> {
        test.show().slides.iter().map(|slide| slide.stay).collect()
    };
    let shown = |test: &mut Test<'_>| {
        let is_stay = |key: &inspector::Key| *key == inspector::Key::Stay;
        test.editor
            .read_with(test.cx, |this, cx| this.text_in(is_stay, cx))
    };
    assert_eq!(shown(&mut test).as_deref(), Some("10"));
    test.click("stay 1");
    test.click("stay 1");
    assert_eq!(stays(&mut test), [Some(12), None]);
    test.click("slide 2");
    assert_eq!(shown(&mut test).as_deref(), Some("10"));
    test.click("slide 1");
    assert_eq!(shown(&mut test).as_deref(), Some("12"));

    // It goes along with its slide, and with a copy.
    test.click("slide menu");
    test.click("menu Move forward");
    assert_eq!(stays(&mut test), [None, Some(12)]);
    test.click("slide menu");
    test.click("menu Duplicate slide");
    assert_eq!(stays(&mut test), [None, Some(12), Some(12)]);
    test.click("reset stay");
    assert_eq!(stays(&mut test), [None, Some(12), None]);
    assert!(!test.is_drawn("reset stay"));
    test.keys("ctrl-z");
    assert_eq!(stays(&mut test), [None, Some(12), Some(12)]);

    // Nothing to wait for when somebody changes the slides by hand. The times stay saved.
    test.click("choice Only by hand");
    assert!(!test.is_drawn("field stay"));
    assert_eq!(stays(&mut test), [None, Some(12), Some(12)]);
}

#[gpui::test]
fn a_press_changes_to_another_widget(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(1500.)));
    test.click("widget 200");
    let (press, tap) = (Gesture::Press, Gesture::Tap);
    test.drag_to("action builtin/volume", "gesture Press", NONE);
    let before = test.page();
    let old = before.strip[0].clone();
    // Without a choice, nothing happens.
    test.click("button Add another widget here…");
    test.keys("escape");
    assert_eq!(test.page(), before);
    test.click("button Add another widget here…");
    test.cx.simulate_input("clock");
    test.keys("enter");
    let show = test.show();
    assert_eq!((show.every, show.changes_on), (None, vec![press, tap]));
    assert_eq!(show.keys, [0; 0]);
    let new = &show.slides[1].strip[0];
    assert_eq!(new.item.action, "builtin/clock");
    assert_eq!((new.x, new.width), (old.x, old.width));
    // The second one is open, here and on the deck.
    assert_eq!(test.page().strip[0].item.id, new.item.id);
    let calls = test.calls().into_iter();
    let is_second = |call: &Call| matches!(call, Call::Command(Command::Slide { index: 1, .. }));
    assert_eq!(calls.filter(is_second).count(), 1);
    // More of them, in the same slideshow.
    test.click("button Add another widget here…");
    test.cx.simulate_input("clock");
    test.keys("enter");
    assert_eq!(test.show().slides.len(), 3);

    // Without the tap, an own action for a press can go there.
    test.click("slide 1");
    assert!(!test.is_drawn("button Use its press for a tap"));
    test.click("slideshow settings");
    test.click("change on tap");
    assert_eq!(test.show().changes_on, [press]);
    test.click("button Use its press for a tap");
    assert_eq!(test.show().slides[0].strip[0].item.extras[0].when, tap);
    test.click("change on press");
    assert!(test.show().changes_on.is_empty());
    test.keys("ctrl-z ctrl-z ctrl-z ctrl-z ctrl-z");
    assert!(test.page().shows.is_empty());
    assert_eq!(test.page().strip, before.strip);
}

#[gpui::test]
fn only_a_place_of_its_own_takes_another_widget(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(1500.)));
    test.click("key 0");
    test.click("button Add another widget here…");
    test.cx.simulate_input("vol");
    test.keys("enter");
    let show = test.show();
    assert_eq!(
        (show.keys, show.changes_on),
        (vec![0], vec![Gesture::Press])
    );
    test.click("slideshow settings");
    assert!(test.is_drawn("change on press"));
    assert!(!test.is_drawn("change on tap"));
    test.keys("ctrl-z");
    // One slideshow for two keys.
    test.click("key 0");
    test.click_with("key 1", Modifiers::control());
    test.choose("key 1", "Make a slideshow");
    test.click("key 0");
    assert!(!test.is_drawn("button Add another widget here…"));
    test.keys("ctrl-z");
    // Conditions.
    test.click("key 0");
    test.editor
        .update(test.cx, |this, cx| this.make_block("when/page", true, cx));
    test.cx.run_until_parked();
    assert!(test.is_drawn("turns"));
    assert!(!test.is_drawn("button Add another widget here…"));
}

#[gpui::test]
fn a_toggle_has_two_pictures_and_one_action(cx: &mut TestAppContext) {
    use usrdeck_core::show::Runs;
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(1700.)));
    let before = test.page();
    test.choose("key 0", "Make a toggle");
    let show = test.show();
    assert_eq!((show.keys.clone(), show.runs), (vec![0], Runs::Short));
    assert!(test.is_drawn("toggle bar") && !test.is_drawn("slide bar"));
    assert!(!test.is_drawn("turns"));
    test.click("state On");
    test.click("field title");
    test.cx.simulate_input("On");
    test.drag_to("action builtin/volume", "key 0", NONE);
    let titles = |show: &usrdeck_core::show::Show| {
        let titles = show
            .slides
            .iter()
            .map(|slide| slide.keys[&0].look.title.clone());
        titles.collect::<Vec<_>>()
    };
    let show = test.show();
    let actions = show
        .slides
        .iter()
        .map(|slide| slide.keys[&0].action.as_str());
    assert_eq!(actions.collect::<Vec<_>>(), ["builtin/volume"; 2]);
    // What the deck adds to show that it is on does not get into the profile.
    assert!(
        show.slides
            .iter()
            .all(|slide| slide.keys[&0].look.color.is_none())
    );
    assert_eq!(titles(&show)[0], before.keys[&0].look.title);

    test.click("toggle One for each");
    test.drag_to("action builtin/clock", "key 0", NONE);
    let show = test.show();
    assert_eq!(show.slides[0].keys[&0].action, "builtin/volume");
    assert_eq!(show.slides[1].keys[&0].action, "builtin/clock");
    test.click("toggle The same for both");
    assert_eq!(test.show().slides[0].keys[&0].action, "builtin/clock");
    test.click("toggle Holds the action");
    assert_eq!(test.show().runs, Runs::Held);

    // A condition decides, with the same two looks.
    test.editor.update(test.cx, |this, cx| {
        this.let_condition_decide("when/page", cx)
    });
    test.cx.run_until_parked();
    let page = test.page();
    assert!(page.shows.is_empty() && page.blocks.len() == 1);
    test.keys("ctrl-z");
    assert_eq!(test.show().runs, Runs::Held);
    test.click("key 0");
    test.keys("delete");
    assert!(test.page().shows.is_empty());
}

#[gpui::test]
fn a_toggle_on_an_empty_place_is_one_step(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(1500.)));
    let before = test.page();
    let empty = (0..8).find(|key| !before.keys.contains_key(key)).unwrap();
    test.drag_to("action toggle", &format!("key {empty}"), NONE);
    let show = test.show();
    assert_eq!(show.keys, [empty]);
    assert!(
        show.slides
            .iter()
            .all(|slide| slide.keys[&empty].action.is_empty())
    );
    test.keys("ctrl-z");
    assert_eq!(test.page(), before);
}

#[gpui::test]
fn single_items_go_to_files_and_back(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.cx.executor().allow_parking();
    test.cx.simulate_resize(size(px(1180.), px(1500.)));
    test.click("key 0");
    test.click("field title");
    test.cx.simulate_input("Hello");
    let before = test.page();
    let empty = (0..8).find(|key| !before.keys.contains_key(key)).unwrap();
    test.choose("key 0", "Export…");
    assert!(test.is_drawn("sharing"));
    // The question is about this place only.
    test.click("key 1");
    assert!(!test.is_drawn("sharing"));
    test.choose("key 0", "Export…");
    let folder = std::env::temp_dir().join(format!("usrdeck-share-{}", spot::new_id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("hello.usrdeckitem");
    test.click("save item");
    let chosen = file.clone();
    test.cx
        .simulate_new_path_selection(move |_| Some(chosen.clone()));
    test.cx.run_until_parked();
    assert!(file.exists() && !test.is_drawn("sharing"));
    assert_eq!(test.page(), before);

    let drop = |test: &mut Test, key: u8| {
        test.editor.update(test.cx, |this, cx| {
            this.select(vec![Spot::Key(key)], cx);
            this.read_item_file(file.clone(), cx);
        });
        test.cx.run_until_parked();
    };
    drop(&mut test, empty);
    assert!(test.is_drawn("sharing"));
    assert_eq!(test.page(), before);
    test.click("import item");
    let old = &before.keys[&0];
    let new = test.page().keys[&empty].clone();
    assert_eq!((&new.action, &new.look), (&old.action, &old.look));
    assert_ne!(new.id, old.id);
    test.keys("ctrl-z");
    assert_eq!(test.page(), before);

    // Something is there already.
    drop(&mut test, 0);
    test.click("import item");
    assert_eq!(test.page(), before);
    test.click("import item");
    assert_ne!(test.page().keys[&0].id, old.id);
    assert_eq!(test.page().keys[&0].look, old.look);
    drop(&mut test, 1);
    test.keys("escape");
    assert!(!test.is_drawn("sharing"));
    std::fs::remove_dir_all(folder).ok();
}

#[gpui::test]
fn morph_takes_longer(cx: &mut TestAppContext) {
    use usrdeck_core::show::ChangeKind;
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(1500.)));
    test.choose("key 0", "Make a slideshow");
    let choose = |test: &mut Test<'_>, name: &str| {
        test.click("change");
        test.click(&format!("menu {name}"));
        let change = test.show().change;
        (change.kind, change.ms)
    };
    assert_eq!(choose(&mut test, "Morph"), (ChangeKind::Morph, 600));
    test.click("choice Slow");
    assert_eq!(choose(&mut test, "Fade"), (ChangeKind::Fade, 800));
}

impl Test<'_> {
    fn links(&mut self, spot: &Spot) -> Vec<Link> {
        spot::item(&self.page(), spot).unwrap().links.clone()
    }
}

#[gpui::test]
fn a_free_dial_controls_a_key(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.click("key 1");
    // Dial 2 has the widget.
    test.click("link to Dial 2");
    assert_eq!(test.links(&Spot::Key(1)), []);
    assert!(test.is_drawn("gesture Double press") && !test.is_drawn("gesture Press"));
    test.click("link to Dial 1");
    assert_eq!(test.links(&Spot::Key(1)), [Link::Dial(0)]);
    // The turns of the dial can do something else.
    assert!(test.is_drawn("gesture Press") && test.is_drawn("gesture Turn"));

    // From the dial, there is a way to the key.
    test.click("dial 0");
    assert_eq!(test.selected(), [Spot::Dial(0)]);
    assert!(test.is_drawn("controls"));
    test.click("button Go there");
    assert_eq!(test.selected(), [Spot::Key(1)]);

    // Another key cannot have the same one, and a copy does not take it.
    test.click("key 0");
    test.click("link to Dial 1");
    assert_eq!(test.links(&Spot::Key(0)), []);
    test.click("key 1");
    test.keys("ctrl-d");
    assert_eq!(test.links(&Spot::Key(2)), []);
    // A moved one keeps it.
    test.drag_to("key 1", "key 6", NONE);
    assert_eq!(test.links(&Spot::Key(6)), [Link::Dial(0)]);

    // An own action of the dial wins, and the link stays.
    test.drag_to("action builtin/volume", "dial 0", NONE);
    test.click("key 6");
    assert!(test.is_drawn("link problem"));
    assert_eq!(test.links(&Spot::Key(6)), [Link::Dial(0)]);
    test.click("reset link");
    assert_eq!(test.links(&Spot::Key(6)), []);
    test.keys("ctrl-z");
    assert_eq!(test.links(&Spot::Key(6)), [Link::Dial(0)]);
}

#[gpui::test]
fn a_free_key_controls_a_widget(cx: &mut TestAppContext) {
    let mut test = open(cx);
    let widget = Spot::Widget("w".into());
    test.click("widget 200");
    test.click("link to Key 1");
    assert_eq!(test.links(&widget), []);
    test.click("link to Key 4");
    assert_eq!(test.links(&widget), [Link::Key(3)]);
    test.click("key 3");
    assert_eq!(test.selected(), [Spot::Key(3)]);
    assert!(test.is_drawn("controls"));

    // Something that only shows a picture leaves the press to the widget.
    test.drag_to("action ", "key 3", NONE);
    assert_eq!(test.page().keys[&3].action, "");
    assert!(test.is_drawn("controls"));
    test.drag_to("action builtin/keys", "key 3", NONE);
    assert!(!test.is_drawn("controls"));
    test.click("widget 200");
    assert!(test.is_drawn("link problem"));
    test.click("link to Key 4");
    assert_eq!(test.links(&widget), []);

    // On a key it would mean nothing.
    test.click("link to Key 6");
    test.drag_to("widget 200", "key 7", NONE);
    assert_eq!(test.links(&Spot::Key(7)), []);
}

#[gpui::test]
fn no_dials_to_link_without_dials(cx: &mut TestAppContext) {
    let mut test = open(cx);
    let mut small = status("main");
    let deck = small.deck.as_mut().unwrap();
    (deck.dials, deck.strip) = (0, None);
    test.tell(News::Status(small));
    test.click("key 0");
    assert!(!test.is_drawn("link places"));
}

#[gpui::test]
fn the_layout_stays_without_a_deck(cx: &mut TestAppContext) {
    let mut test = open(cx);
    let mut gone = status("main");
    gone.layout = gone.deck.take();
    let layout = gone.layout.as_mut().unwrap();
    (layout.columns, layout.rows, layout.dials) = (9, 4, 6);
    layout.strip = Some((1200, 100));
    test.tell(News::Status(gone.clone()));
    assert!(test.is_drawn("key 35"));
    // An older daemon does not say it.
    gone.layout = None;
    test.tell(News::Status(gone));
    assert!(test.is_drawn("key 35"));
}

#[gpui::test]
fn programs_fill_in_their_command(cx: &mut TestAppContext) {
    let mut test = open(cx);
    let text = FieldKind::Text {
        placeholder: String::new(),
    };
    let target = FieldKind::Program {
        placeholder: "https://usrutils.org".into(),
        files: true,
    };
    let mut all = actions();
    all[2].fields = vec![
        field("target", json!(""), target),
        field("name", json!(""), text),
    ];
    test.tell(News::Actions(all));
    let program = |name: &str, command: &str| Program {
        name: name.into(),
        command: command.into(),
        icon: None,
    };
    test.editor.update(test.cx, |editor, _| {
        let all = vec![program("Files", "files --new"), program("Web", "web")];
        editor.programs.source = Arc::new(move |sender| {
            sender.try_send(all.clone()).ok();
        });
    });
    test.drag_to("action builtin/open", "key 2", NONE);
    let settings = |test: &mut Test| test.page().keys[&2].settings.clone();
    test.click("programs target");
    test.cx.run_until_parked();
    test.cx.simulate_input("we");
    test.keys("enter");
    let web = json!({"target": "web", "name": "Web"});
    assert_eq!(settings(&mut test), web);

    // The name of the last program makes room, one that somebody typed stays.
    test.click("programs target");
    test.cx.run_until_parked();
    test.keys("enter");
    let files = json!({"target": "files --new", "name": "Files"});
    assert_eq!(settings(&mut test), files);
    test.keys("ctrl-z");
    assert_eq!(settings(&mut test), web);
    test.click("field setting name");
    test.keys("ctrl-a");
    test.cx.simulate_input("Mine");
    test.click("programs target");
    test.cx.run_until_parked();
    test.keys("enter");
    let own = json!({"target": "files --new", "name": "Mine"});
    assert_eq!(settings(&mut test), own);

    // Only programs with an icon can give one.
    test.editor
        .update_in(test.cx, |editor, window, cx| editor.pick_icon(window, cx));
    test.click("icon of program");
    test.cx.run_until_parked();
    assert!(test.is_drawn("quick") && !test.is_drawn("goal 0"));
}

/// Programs that come when the test says so.
type Slow = Arc<std::sync::Mutex<Vec<async_channel::Sender<Vec<Program>>>>>;

fn slow_programs(test: &mut Test) -> Slow {
    let senders = Slow::default();
    let own = senders.clone();
    test.editor.update(test.cx, |editor, _| {
        editor.programs.source = Arc::new(move |sender| own.lock().unwrap().push(sender));
    });
    senders
}

fn program(name: &str, icon: bool) -> Program {
    Program {
        name: name.into(),
        command: name.to_lowercase(),
        icon: icon.then(|| PathBuf::from(format!("/none/{name}.png"))),
    }
}

#[gpui::test]
fn the_search_for_programs_opens_before_they_are_known(cx: &mut TestAppContext) {
    let mut test = open(cx);
    let mut all = actions();
    let target = all.iter_mut().find(|info| info.id == "builtin/open");
    let kind = FieldKind::Program {
        files: true,
        placeholder: String::new(),
    };
    target.unwrap().fields = vec![field("target", json!(""), kind)];
    test.tell(News::Actions(all));
    let senders = slow_programs(&mut test);
    test.drag_to("action builtin/open", "key 2", NONE);
    // The load after the start is the one that the search waits for.
    test.editor
        .update(test.cx, |editor, cx| editor.load_programs_soon(cx));
    test.cx.executor().advance_clock(Duration::from_secs(3));
    test.cx.run_until_parked();
    assert_eq!(senders.lock().unwrap().len(), 1);

    test.click("programs target");
    assert!(test.is_drawn("quick waits") && !test.is_drawn("goal 0"));
    assert_eq!(senders.lock().unwrap().len(), 1);
    test.cx.simulate_input("we");
    let tell = |test: &mut Test, list: &[Program]| {
        let sender = senders.lock().unwrap()[0].clone();
        sender.try_send(list.to_vec()).unwrap();
        test.cx.run_until_parked();
    };
    let names = ["Files", "Weather", "Web"];
    tell(&mut test, &names.map(|name| program(name, false)));
    // Names are enough for this search.
    assert!(!test.is_drawn("quick waits"));
    assert!(test.is_drawn("goal 1") && !test.is_drawn("goal 2"));
    test.keys("down");
    // The chosen one stays when others come before it.
    let more = ["Files", "Weather", "Weaving", "Web"];
    tell(&mut test, &more.map(|name| program(name, true)));
    assert!(test.is_drawn("goal 2"));
    test.keys("enter");
    assert_eq!(test.page().keys[&2].settings, json!({"target": "web"}));

    // Now there is a list, which is read again behind the open search.
    senders.lock().unwrap().clear();
    test.cx.run_until_parked();
    test.click("programs target");
    assert!(test.is_drawn("goal 3") && !test.is_drawn("quick waits"));
    assert_eq!(senders.lock().unwrap().len(), 1);
    tell(&mut test, &[program("Files", true)]);
    assert!(!test.is_drawn("goal 1"));
}

#[gpui::test]
fn icons_of_programs_come_one_after_the_other(cx: &mut TestAppContext) {
    let mut test = open(cx);
    let senders = slow_programs(&mut test);
    test.editor
        .update_in(test.cx, |editor, window, cx| editor.pick_icon(window, cx));
    test.click("icon of program");
    assert!(test.is_drawn("quick waits"));
    let sender = senders.lock().unwrap().pop().unwrap();
    for (icons, is_drawn) in [(false, false), (true, true)] {
        let list = vec![program("Files", icons), program("Web", false)];
        sender.try_send(list).unwrap();
        test.cx.run_until_parked();
        assert_eq!(test.is_drawn("goal 0"), is_drawn);
        assert!(test.is_drawn("quick waits") && !test.is_drawn("goal 1"));
    }
    drop(sender);
    test.cx.run_until_parked();
    assert!(test.is_drawn("goal 0") && !test.is_drawn("quick waits"));

    // The next one reads the list again, but nobody has to wait for that.
    test.keys("escape");
    test.editor
        .update_in(test.cx, |editor, window, cx| editor.pick_icon(window, cx));
    test.click("icon of program");
    assert_eq!(senders.lock().unwrap().len(), 1);
    assert!(test.is_drawn("goal 0") && !test.is_drawn("quick waits"));
}

#[gpui::test]
fn an_exported_profile_can_be_shown_in_its_folder(cx: &mut TestAppContext) {
    let mut test = open(cx);
    let folder = test.file.parent().unwrap().to_path_buf();
    std::fs::create_dir_all(&folder).unwrap();
    test.editor.update(test.cx, |editor, cx| {
        editor.export(usrdeck_convert::Format::Usrdeck, false, cx);
    });
    let path = folder.join("mine.usrdeck");
    let answer = path.clone();
    test.cx
        .simulate_new_path_selection(move |_| Some(answer.clone()));
    test.cx.run_until_parked();
    assert!(path.exists());
    assert!(test.is_drawn("button Open folder"));
    test.editor.update(test.cx, |editor, cx| {
        let notice = editor.notice.as_ref().unwrap();
        assert_eq!(notice.file.as_deref(), Some(path.as_path()));
        // Other messages have no file.
        editor.tell("Copied.", false, cx);
    });
    test.cx.run_until_parked();
    assert!(!test.is_drawn("button Open folder"));
}

#[path = "editor_ask_tests.rs"]
mod ask_tests;
#[path = "editor_block_tests.rs"]
mod block_tests;
#[path = "editor_browser_tests.rs"]
pub(crate) mod browser;
#[path = "editor_finder_tests.rs"]
mod finder;

#[path = "editor_routine_tests.rs"]
mod routines;
#[path = "editor_sound_tests.rs"]
mod sounds;
#[path = "editor_span_tests.rs"]
mod span_tests;
