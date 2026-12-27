// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Mouse and keys in a test window, with a fake daemon.

use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point, size};
use serde_json::json;
use usrdeck_core::action::{Choice, Field, FieldKind};
use usrdeck_core::ipc::Input as Press;
use usrdeck_core::model::DeckInfo;

use super::*;

fn field(key: &str, default: serde_json::Value, kind: FieldKind) -> Field {
    Field {
        key: key.into(),
        label: key.into(),
        note: String::new(),
        default,
        kind,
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
    };
    let all = [Place::Key, Place::Dial, Place::Strip];
    let choice = |name: &str| Choice {
        value: json!(name),
        label: name.into(),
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

fn item(id: &str, action: &str) -> Item {
    Item {
        id: id.into(),
        action: format!("builtin/{action}"),
        settings: json!({}),
        look: Look::default(),
        extras: Vec::new(),
    }
}

/// Two keys, one widget from 200 to 400, and a second page.
fn profile() -> Profile {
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
        }),
        problem: None,
        profile: "one".into(),
        page: page.into(),
        brightness: 70,
    }
}

type Calls = Box<dyn FnMut() -> Vec<Call>>;

struct Test<'a> {
    editor: Entity<Editor>,
    news: async_channel::Sender<News>,
    calls: Calls,
    file: PathBuf,
    cx: &'a mut VisualTestContext,
}

impl Drop for Test<'_> {
    fn drop(&mut self) {
        if let Some(dir) = self.file.parent() {
            std::fs::remove_dir_all(dir).ok();
        }
    }
}

fn open(cx: &mut TestAppContext) -> Test<'_> {
    // Icons are read outside of the test scheduler.
    cx.executor().allow_parking();
    cx.update(crate::keys::bind);
    let (link, calls) = Link::fake();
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

const NONE: Modifiers = Modifiers {
    control: false,
    alt: false,
    shift: false,
    platform: false,
    function: false,
};

impl Test<'_> {
    fn tell(&mut self, news: News) {
        self.news.try_send(news).ok();
        self.cx.run_until_parked();
    }

    fn at(&mut self, name: &str) -> Point<Pixels> {
        let name: &'static str = Box::leak(name.to_string().into_boxed_str());
        let bounds = self.cx.debug_bounds(name);
        bounds
            .unwrap_or_else(|| panic!("{name} is not drawn"))
            .center()
    }

    fn is_drawn(&mut self, name: &'static str) -> bool {
        self.cx.debug_bounds(name).is_some()
    }

    fn click(&mut self, name: &str) {
        self.click_with(name, NONE);
    }

    fn click_with(&mut self, name: &str, modifiers: Modifiers) {
        let at = self.at(name);
        self.cx.simulate_click(at, modifiers);
        self.cx.run_until_parked();
    }

    fn keys(&mut self, keys: &str) {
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

    fn page(&mut self) -> Page {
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

    /// The calls since the last time, after the pause before saving.
    fn calls(&mut self) -> Vec<Call> {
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
    test.tell(News::Profile(saved.clone()));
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
    test.tell(News::Picture(Part::Key(0), picture(9)));
    test.tell(News::Picture(
        Part::Strip,
        RgbaImage::from_fn(800, 100, |x, _| image::Rgba([(x / 200) as u8, 0, 0, 255])),
    ));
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
    test.tell(News::Picture(Part::Key(0), picture(10)));
    assert_eq!(red(&mut test, "a"), Some((120, 10)));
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
