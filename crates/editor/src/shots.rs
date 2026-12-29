// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Draws the window into picture files, to look at it without a desktop. It shows what a
//! simulated deck has:
//!
//! ```sh
//! export USRDECK_HOME=/tmp/usrdeck
//! usrdeckd --simulate &
//! USRDECK_SHOTS=folder cargo test -p usrdeck shots -- --ignored
//! ```

use gpui::{HeadlessAppContext, WindowHandle, point, size};

use super::*;

struct Shots {
    cx: HeadlessAppContext,
    window: WindowHandle<Editor>,
    folder: PathBuf,
    name: String,
}

impl Shots {
    fn new(theme: &str, width: f32, height: f32) -> Self {
        let text = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("DejaVu Sans"));
        let mut cx = HeadlessAppContext::with_platform(text, Arc::new(()), || {
            gpui_platform::current_headless_renderer()
        });
        cx.allow_parking();
        cx.update(|cx| {
            theme::load_fonts(cx).unwrap();
            crate::keymap::apply(&Default::default(), cx);
        });
        let folder = PathBuf::from(std::env::var_os("USRDECK_SHOTS").expect("a folder is given"));
        std::fs::create_dir_all(&folder).unwrap();
        let settings = std::env::temp_dir().join(format!("usrdeck-shots-{theme}.toml"));
        std::fs::write(&settings, format!("theme = \"{theme}\"\n")).unwrap();
        // Without it, this could be the daemon that has the real deck.
        assert!(std::env::var_os("USRDECK_HOME").is_some());
        let link = Link::open(usrdeck_core::paths::socket());
        let window = cx
            .open_window(size(px(width), px(height)), |window, cx| {
                cx.new(|cx| Editor::new(link, settings, window, cx))
            })
            .unwrap();
        let mut this = Self {
            cx,
            window,
            folder,
            name: format!("{theme}-{width}"),
        };
        this.settle(40);
        this
    }

    /// Icons and news come from other threads, and movements take a moment.
    fn settle(&mut self, times: usize) {
        for _ in 0..times {
            std::thread::sleep(Duration::from_millis(25));
            self.cx.run_until_parked();
            self.cx.advance_clock(Duration::from_millis(25));
        }
    }

    fn act(&mut self, act: impl FnOnce(&mut Editor, &mut Window, &mut Context<Editor>)) {
        self.cx
            .update(|cx| self.window.update(cx, act))
            .expect("the window is open");
        self.settle(4);
    }

    fn take(&mut self, what: &str) {
        // No screen asks for the next step of a movement here.
        for _ in 0..12 {
            self.cx
                .update_window(self.window.into(), |_, window, _| window.refresh())
                .unwrap();
            self.settle(2);
        }
        let picture = self.cx.capture_screenshot(self.window.into()).unwrap();
        let file = self.folder.join(format!("{}-{what}.png", self.name));
        picture.save(file).unwrap();
    }
}

#[test]
#[ignore = "needs a simulated deck, see above"]
fn shots() {
    for theme in ["dark", "light"] {
        let mut shots = Shots::new(theme, 1180., 820.);
        shots.act(|this, _, cx| this.select(vec![Spot::Key(3)], cx));
        shots.take("key");
        shots.act(|this, _, cx| {
            let widget = first_widget(this);
            this.select(vec![widget], cx);
        });
        shots.take("widget");
        shots.act(|this, _, cx| this.select(vec![Spot::Key(5)], cx));
        shots.take("empty");
        shots.act(|this, _, cx| this.select(vec![Spot::Key(0), Spot::Key(1)], cx));
        shots.take("two");
        shots.act(|this, window, cx| {
            this.item_menu(Spot::Key(1), point(px(330.), px(190.)), window, cx);
        });
        shots.take("menu");
        shots.act(|this, window, cx| {
            this.close_popups(window, cx);
            this.profile_menu(point(px(14.), px(46.)), window, cx);
        });
        shots.take("profiles");
        shots.act(|this, window, cx| {
            this.close_popups(window, cx);
            this.select(vec![Spot::Key(3)], cx);
            this.pick_icon(window, cx);
        });
        shots.take("icons");
        shots.act(|this, window, cx| this.quick_search(&QuickSearch, window, cx));
        shots.take("quick");
        shots.act(|this, window, cx| {
            this.close_popups(window, cx);
            this.pick_color(inspector::Key::Color, point(px(150.), px(560.)), window, cx);
        });
        shots.take("color");
        for (name, open) in [
            ("appearance", Category::Appearance),
            ("deck", Category::Deck),
            ("plugins", Category::Plugins),
            ("shortcuts", Category::Shortcuts),
            ("about", Category::About),
        ] {
            shots.act(|this, window, cx| {
                this.close_popups(window, cx);
                this.settings_open = Some(open);
                cx.notify();
            });
            shots.take(name);
        }
        let mut narrow = Shots::new(theme, 760., 560.);
        narrow.act(|this, _, cx| this.select(vec![Spot::Key(3)], cx));
        narrow.take("key");
        narrow.act(|this, window, cx| this.pick_icon(window, cx));
        narrow.take("icons");
        narrow.act(|this, window, cx| {
            this.close_popups(window, cx);
            this.settings_open = Some(Category::Appearance);
            cx.notify();
        });
        narrow.take("appearance");
    }
}

#[test]
#[ignore = "needs a simulated deck, see above"]
fn a_daemon_saves_and_follows() {
    let mut test = Shots::new("dark", 1180., 820.);
    let look = |test: &mut Shots| {
        test.settle(80);
        test.cx.update(|cx| {
            let this = test.window.read(cx).unwrap();
            assert!(this.document.unsaved().is_empty(), "not saved");
            assert_eq!(this.on_deck, Some(this.open_ids()));
            let page = this.document.page().unwrap();
            (page.name.clone(), page.items().count())
        })
    };
    let (home, count) = look(&mut test);
    test.act(|this, _, cx| {
        let clock = this.actions.iter().find(|info| info.id == "builtin/clock");
        this.add(&Rc::new(clock.unwrap().clone()), Some(Spot::Key(7)), cx);
    });
    assert_eq!(look(&mut test), (home.clone(), count + 1));
    test.cx.update(|cx| {
        let this = test.window.read(cx).unwrap();
        let id = &this.item(&Spot::Key(7)).unwrap().id;
        assert!(
            this.pictures.contains_key(id),
            "no picture of the new clock"
        );
    });
    test.act(|this, window, cx| this.undo(&Undo, window, cx));
    assert_eq!(look(&mut test), (home.clone(), count));
    test.act(|this, _, cx| this.step_page(1, cx));
    assert_ne!(look(&mut test).0, home);
    test.act(|this, _, cx| this.step_page(-1, cx));
    assert_eq!(look(&mut test), (home, count));
}

/// Lines from dials to widgets that end a little or far beside them.
#[test]
#[ignore = "needs a simulated deck, see above"]
fn link_shots() {
    for (theme, width, height) in [
        ("dark", 1180., 820.),
        ("light", 1180., 820.),
        ("dark", 760., 560.),
    ] {
        let mut shots = Shots::new(theme, width, height);
        shots.act(|this, _, cx| {
            this.document.change_page(None, |page| {
                page.dials.clear();
                let item = page.strip[0].item.clone();
                let widget = |x, width, dials: &[u8]| usrdeck_core::model::Widget {
                    x,
                    width,
                    dials: dials.into(),
                    item: spot::copy_of(&item),
                };
                page.strip = vec![
                    widget(0, 98, &[0]),
                    widget(110, 180, &[1]),
                    widget(525, 40, &[2, 3]),
                ];
            });
            this.select(vec![Spot::Key(3)], cx);
        });
        shots.take("links");
        shots.act(|this, window, cx| this.undo(&Undo, window, cx));
    }
}

#[test]
#[ignore = "needs a simulated deck, see above"]
fn gesture_shots() {
    use usrdeck_core::model::Gesture;
    for (theme, width, height) in [
        ("dark", 1180., 980.),
        ("light", 1180., 980.),
        ("dark", 760., 700.),
    ] {
        let mut shots = Shots::new(theme, width, height);
        shots.act(|this, _, cx| {
            let widget = first_widget(this);
            this.select(vec![widget], cx);
        });
        shots.take("gestures-none");
        shots.act(|this, _, cx| {
            let find = |id: &str| this.actions.iter().find(|info| info.id == id).cloned();
            let (volume, brightness) = (find("builtin/volume"), find("builtin/brightness"));
            this.add_extra(Gesture::Turn, &brightness.unwrap(), cx);
            this.add_extra(Gesture::Turn, &volume.unwrap(), cx);
        });
        shots.settle(8);
        shots.act(|this, _, cx| {
            let end = this.inspector_scroll.max_offset().y;
            let at = point(px(0.), -(end - px(170.)).max(px(0.)));
            this.inspector_scroll.set_offset(at);
            cx.notify();
        });
        shots.take("gestures");
        shots.act(|this, _, cx| {
            this.open_extra = None;
            this.advanced_open = true;
            this.inspector_scroll.scroll_to_bottom();
            cx.notify();
        });
        shots.take("advanced");
        shots.act(|this, window, cx| {
            this.undo(&Undo, window, cx);
            this.undo(&Undo, window, cx);
            this.advanced_open = false;
            this.select(Vec::new(), cx);
        });
        shots.take("nothing");
    }
}

/// A year with more use on some keys and in some weeks.
fn busy_year() -> Statistics {
    use usrdeck_core::stats::{Day, Dial, Year};
    let mut days = std::collections::BTreeMap::new();
    let first = jiff::civil::date(2026, 1, 1);
    for (ix, date) in first
        .series(jiff::Span::new().days(1))
        .take(340)
        .enumerate()
    {
        let some = |step: u64| (ix as u64 * 7919 + step * 104_729) % 97;
        if some(1) < 25 {
            continue;
        }
        let dial = |at: u64| Dial {
            turns: some(at) / 8,
            steps: some(at) * 3,
            presses: some(at) / 20,
        };
        let day = Day {
            on: 3600 * 8,
            keys: (0..7)
                .map(|key: u8| (key, some(u64::from(key)) / (u64::from(key) * 3 + 2)))
                .collect(),
            dials: [(0, dial(3)), (1, dial(4)), (3, dial(9))].into(),
            taps: (4..19).map(|x| (x, some(u64::from(x)) / 30)).collect(),
            swipes: some(5) / 40,
            actions: [
                ("builtin/clock".to_string(), some(2) / 9),
                ("builtin/volume".to_string(), some(3) / 2),
                ("builtin/open".to_string(), some(6) / 5),
                ("builtin/hotkey".to_string(), some(7) / 7),
            ]
            .into(),
        };
        days.insert(date.strftime("%m-%d").to_string(), day);
    }
    Statistics {
        is_on: true,
        years: vec![2025, 2026],
        year: Year {
            year: 2026,
            days,
            ..Year::default()
        },
    }
}

#[test]
#[ignore = "needs a simulated deck, see above"]
fn settings_shots() {
    for (theme, width, height) in [
        ("dark", 1180., 1700.),
        ("light", 1180., 1700.),
        ("dark", 760., 1700.),
    ] {
        let mut shots = Shots::new(theme, width, height);
        shots.name += "-settings";
        shots.act(|this, _, cx| {
            this.select(vec![Spot::Key(0)], cx);
            this.change_item(
                "test",
                |item| {
                    item.look.title = Some("Now".into());
                    item.look.color = Some("#ff8800".into());
                    item.look.accent = Some("#8b61e3".into());
                },
                cx,
            );
            this.advanced_open = true;
            cx.notify();
        });
        shots.take("resets");
        shots.act(|this, window, cx| this.undo(&Undo, window, cx));
        for category in [Category::Appearance, Category::Deck, Category::Details] {
            shots.act(|this, _, cx| this.open_settings(category, cx));
            shots.act(|this, _, _| {
                if let Some(settings) = &mut this.daemon {
                    settings.slow_when_busy = true;
                    settings.pictures_per_second = 15;
                    settings.key_effect = usrdeck_core::effect::Effect::Ripple;
                    settings.dial_effect = usrdeck_core::effect::Effect::Glow;
                }
            });
            shots.take(&format!("{category:?}").to_lowercase());
        }
        shots.act(|this, _, cx| this.open_settings(Category::Statistics, cx));
        shots.take("statistics-off");
        shots.act(|this, _, cx| {
            this.daemon.as_mut().unwrap().statistics = true;
            this.statistics = Some(Box::new(busy_year()));
            cx.notify();
        });
        shots.take("statistics");
        shots.act(|this, _, cx| this.open_settings(Category::About, cx));
        shots.take("about");
        shots.act(|this, window, cx| {
            this.toggle_settings(cx);
            this.deck_menu(point(px(width - 420.), px(44.)), window, cx);
        });
        shots.take("decks");
    }
}

fn first_widget(editor: &Editor) -> Spot {
    let page = editor.document.page().unwrap();
    Spot::Widget(page.strip[0].item.id.clone())
}

/// The question when something leaves a slideshow or a block, and an empty branch.
#[test]
#[ignore = "needs a simulated deck, see above"]
fn ask_shots() {
    for (theme, width, height) in [("dark", 1180., 900.), ("light", 760., 900.)] {
        let mut shots = Shots::new(theme, width, height);
        shots.name += "-ask";
        shots.act(|this, window, cx| {
            this.document.change_page(None, |page| {
                page.shows.clear();
                page.blocks.clear();
            });
            for (key, id) in [(0, "builtin/clock"), (1, "builtin/open")] {
                let info = this.actions.iter().find(|info| info.id == id);
                let info = Rc::new(info.cloned().unwrap());
                this.add(&info, Some(Spot::Key(key)), cx);
            }
            this.select(vec![Spot::Key(0)], cx);
            this.make_show(cx);
            let step = super::ask::Move::One {
                from: Spot::Key(0),
                to: Spot::Key(1),
                copy: false,
            };
            this.ask_and_move(step, point(px(300.), px(170.)), window, cx);
        });
        shots.settle(40);
        shots.take("slides");
        shots.act(|this, window, cx| {
            this.close_popups(window, cx);
            this.undo(&Undo, window, cx);
            this.select(vec![Spot::Key(0)], cx);
            this.make_block("when/page", true, cx);
            this.branch_menu(0, point(px(width - 560.), px(560.)), window, cx);
        });
        shots.settle(40);
        shots.take("branch");
        shots.act(|this, window, cx| {
            this.close_popups(window, cx);
            this.undo(&Undo, window, cx);
            this.select(vec![Spot::Key(0)], cx);
            this.item_menu(Spot::Key(0), point(px(200.), px(150.)), window, cx);
        });
        shots.settle(20);
        shots.take("menu");
        shots.act(|this, window, cx| {
            this.close_popups(window, cx);
            this.save_now(cx);
        });
        shots.settle(20);
    }
}

/// Slideshows, folders, pins, the menu of a widget and what is behind the strip.
#[test]
#[ignore = "needs a simulated deck, see above"]
fn place_shots() {
    for (theme, width, height) in [
        ("dark", 1180., 980.),
        ("light", 1180., 980.),
        ("dark", 760., 900.),
    ] {
        let mut shots = Shots::new(theme, width, height);
        shots.name += "-places";
        shots.act(|this, _, cx| {
            let find = |id: &str| this.actions.iter().find(|info| info.id == id).cloned();
            let (folder, clock) = (find("builtin/folder"), find("builtin/clock"));
            this.add(&Rc::new(folder.unwrap()), Some(Spot::Key(7)), cx);
            this.document
                .pin(&[this.item(&Spot::Key(7)).unwrap().id.clone()], true);
            this.select(vec![Spot::Key(0), Spot::Key(1), Spot::Key(2)], cx);
            this.make_show(cx);
            let widget = first_widget(this);
            this.select(vec![widget], cx);
            this.make_show(cx);
            this.select(vec![Spot::Key(1)], cx);
            this.add(&Rc::new(clock.unwrap()), Some(Spot::Background), cx);
            this.select(vec![Spot::Key(1)], cx);
        });
        shots.settle(60);
        shots.take("slideshow");
        shots.act(|this, _, cx| {
            this.show_open = false;
            let widget = first_widget(this);
            this.select(vec![widget], cx);
        });
        shots.take("strip");
        shots.act(|this, window, cx| {
            this.item_menu(Spot::Key(3), point(px(330.), px(120.)), window, cx);
        });
        shots.take("menu");
        shots.act(|this, window, cx| {
            this.close_popups(window, cx);
            this.select(vec![Spot::Key(7)], cx);
        });
        shots.take("folder");
        shots.act(|this, _, cx| {
            let folder = this.folder().unwrap().to_string();
            this.open_page(&folder, cx);
        });
        shots.take("inside");
        shots.act(|this, window, cx| {
            let first = this.document.profile().unwrap().pages[0].id.clone();
            this.open_page(&first, cx);
            let widget = first_widget(this);
            this.select(vec![widget], cx);
            let volume = this.actions.iter().find(|info| info.id == "builtin/volume");
            let volume = volume.cloned().unwrap();
            this.set_button(true, &volume, cx);
            this.set_button(false, &volume, cx);
            window.refresh();
        });
        shots.settle(8);
        shots.act(|this, _, cx| {
            let end = this.inspector_scroll.max_offset().y;
            let at = point(px(0.), -(end - px(60.)).max(px(0.)));
            this.inspector_scroll.set_offset(at);
            cx.notify();
        });
        shots.take("hold");
        shots.act(|this, window, cx| {
            for _ in 0..12 {
                this.undo(&Undo, window, cx);
            }
        });
        shots.settle(20);
    }
}

/// Links between places, and slides with their own time.
#[test]
#[ignore = "needs a simulated deck, see above"]
fn end_shots() {
    use usrdeck_core::model::Link;
    for (theme, width, height) in [
        ("dark", 1180., 980.),
        ("light", 1180., 980.),
        ("light", 760., 900.),
    ] {
        let mut shots = Shots::new(theme, width, height);
        shots.name += "-links";
        shots.act(|this, _, cx| {
            this.document.change_page(None, |page| {
                for widget in &mut page.strip {
                    widget.dials.retain(|dial| *dial != 3);
                }
                page.dials.remove(&3);
                page.keys.remove(&6);
                page.keys.get_mut(&0).unwrap().links = vec![Link::Dial(3)];
                page.strip[0].item.links = vec![Link::Key(6)];
            });
            this.changed(cx);
            this.select(vec![Spot::Key(0)], cx);
        });
        shots.settle(40);
        shots.take("key");
        shots.act(|this, _, cx| this.select(vec![Spot::Dial(3)], cx));
        shots.take("dial");
        shots.act(|this, _, cx| {
            let id = this.document.page().unwrap().strip[0].item.id.clone();
            this.select(vec![Spot::Widget(id)], cx);
        });
        shots.take("widget");
        shots.act(|this, _, cx| {
            this.select(vec![Spot::Key(1), Spot::Key(2)], cx);
            this.make_show(cx);
            this.set_stay("stay", Some(25), cx);
            let morph = |show: &mut usrdeck_core::show::Show| {
                show.change.kind = usrdeck_core::show::ChangeKind::Morph;
                show.change.ms = 600;
            };
            this.change_show("change", morph, cx);
        });
        shots.take("slides");
        shots.act(|this, _, cx| {
            let timer = this.actions.iter().find(|info| info.id == "builtin/timer");
            let timer = Rc::new(timer.cloned().unwrap());
            this.add(&timer, Some(Spot::Key(7)), cx);
            this.change_item("sound", |item| item.settings["sound"] = "bell".into(), cx);
            this.select(vec![Spot::Key(7)], cx);
        });
        shots.settle(30);
        shots.take("timer");
        shots.act(|this, _, cx| {
            let widget = first_widget(this);
            this.select(vec![widget], cx);
            this.hear(News::Panel(Some("timer".into())), cx);
        });
        shots.take("panel");
        shots.act(|this, _, cx| this.hear(News::Panel(None), cx));
        shots.act(|this, window, cx| {
            for _ in 0..8 {
                this.undo(&Undo, window, cx);
            }
        });
        shots.settle(20);
    }
}

/// The settings of the standby, and what the window says meanwhile.
#[test]
#[ignore = "needs a simulated deck, see above"]
fn standby_shots() {
    use usrdeck_core::standby::StandbyShows;
    for (theme, width) in [("dark", 1180.), ("light", 1180.), ("light", 760.)] {
        let mut shots = Shots::new(theme, width, 1900.);
        shots.name += "-standby";
        shots.act(|this, _, cx| {
            this.open_settings(Category::Deck, cx);
            this.change_daemon(
                |settings| {
                    settings.standby = Default::default();
                    settings.standby.on = true;
                    settings.standby.minutes = 42;
                    settings.standby.shows = StandbyShows::Profile;
                },
                cx,
            );
        });
        shots.settle(20);
        shots.take("settings");
        shots.act(|this, _, cx| {
            this.change_daemon(|settings| settings.standby.minutes = 0, cx);
        });
        shots.settle(20);
        shots.take("button");
        shots.act(|this, _, cx| {
            this.change_daemon(|settings| settings.standby = Default::default(), cx);
            this.toggle_settings(cx);
            this.turn_standby(true);
        });
        shots.settle(20);
        shots.take("note");
        shots.act(|this, _, _| this.turn_standby(false));
        shots.settle(20);
    }
}

/// Snow on the deck.
#[test]
#[ignore = "needs a simulated deck, see above"]
fn snow_shots() {
    use usrdeck_core::sky::{Snow, SnowWhen};

    use super::inspector::SettingKey;
    for (theme, width) in [("dark", 1180.), ("light", 1180.), ("light", 760.)] {
        let mut shots = Shots::new(theme, width, 2600.);
        shots.act(|this, _, cx| this.open_settings(Category::Deck, cx));
        for (name, when) in [("winter", SnowWhen::InWinter), ("off", SnowWhen::Off)] {
            shots.act(|this, _, cx| {
                let snow = Snow {
                    when,
                    ..Snow::default()
                };
                this.change_daemon(|settings| settings.snow = snow, cx);
            });
            shots.settle(20);
            shots.take(&format!("snow-{name}"));
        }
        // The switch of the weather that needs a place first.
        shots.act(|this, _, cx| this.open_settings(Category::Plugins, cx));
        shots.settle(40);
        shots.act(|this, window, cx| {
            let key = SettingKey {
                extra: Some("plugin weather".into()),
                key: "sky".into(),
            };
            assert!(this.leads_to(&key, "place", window, cx));
        });
        shots.settle(40);
        shots.take("sky-needs-place");
    }
}

/// The page that makes a soundboard. `USRDECK_SOUNDS` is a folder with sounds in folders.
#[test]
#[ignore = "needs a simulated deck, see above"]
fn soundboard_shots() {
    let folder = std::env::var_os("USRDECK_SOUNDS").expect("there are sounds");
    let folder = PathBuf::from(folder);
    for (theme, width) in [("dark", 1180.), ("light", 1180.), ("light", 760.)] {
        let mut shots = Shots::new(theme, width, 1500.);
        shots.act(|this, _, cx| {
            this.new_soundboard(soundboard::Goes::NewProfile, Vec::new(), cx);
        });
        shots.settle(20);
        shots.take("board-empty");
        let paths = vec![folder.clone()];
        shots.act(|this, _, cx| this.collect_sounds(paths, cx));
        shots.settle(120);
        shots.take("board-new");
        shots.act(|this, _, cx| this.try_soundboard_for_tests(cx));
        shots.settle(40);
        shots.take("board-colors");
        shots.act(|this, _, cx| {
            this.leave_soundboard(cx);
        });
    }
}

/// Notifications on the deck.
#[test]
#[ignore = "needs a simulated deck, see above"]
fn notice_shots() {
    for (theme, width) in [("dark", 1180.), ("light", 1180.), ("light", 760.)] {
        let mut shots = Shots::new(theme, width, 2600.);
        shots.act(|this, _, cx| this.open_settings(Category::Deck, cx));
        shots.act(|this, _, cx| {
            let turn_on = |settings: &mut DaemonSettings| {
                settings.notices.on = true;
                settings.notices.without = vec!["Files".into()];
            };
            this.change_daemon(turn_on, cx);
            this.notice_apps = ["Chat", "Mail", "Calendar"].map(String::from).into();
        });
        shots.settle(20);
        shots.take("notices");
        shots.act(|this, _, cx| {
            this.change_daemon(|settings| settings.notices = Default::default(), cx);
        });
        shots.settle(10);
    }
}

/// What the deck shows while usrdeck is closed.
#[test]
#[ignore = "needs a simulated deck, see above"]
fn closed_shots() {
    use usrdeck_core::closed::{Closed, ClosedShows};
    let file = std::env::temp_dir().join("usrdeck-shots-closed.png");
    image::RgbaImage::from_fn(900, 600, |x, y| {
        let is_round = (x as f32 - 450.).hypot(y as f32 - 300.) < 220.;
        image::Rgba(match is_round {
            true => [240, 170, 40, 255],
            false => [30, (y / 6) as u8 + 40, 150, 255],
        })
    })
    .save(&file)
    .unwrap();
    for (theme, width) in [("dark", 1180.), ("light", 1180.), ("light", 760.)] {
        let mut shots = Shots::new(theme, width, 2400.);
        shots.act(|this, _, cx| this.open_settings(Category::Deck, cx));
        for (name, shows) in [
            ("logo", ClosedShows::Logo),
            ("black", ClosedShows::Black),
            ("last", ClosedShows::Last),
            ("no-picture", ClosedShows::Picture),
            ("picture", ClosedShows::Picture),
        ] {
            shots.act(|this, _, cx| {
                let closed = Closed {
                    shows,
                    ..Closed::default()
                };
                this.change_daemon(|settings| settings.closed = closed, cx);
                if name == "picture" {
                    this.keep_files(std::slice::from_ref(&file), cx, |this, names, cx| {
                        let name = names.into_iter().next();
                        this.change_daemon(|settings| settings.closed.picture = name, cx);
                    });
                }
            });
            shots.settle(40);
            shots.take(&format!("closed-{name}"));
        }
        shots.act(|this, _, cx| {
            this.change_daemon(|settings| settings.closed = Closed::default(), cx);
        });
        shots.settle(10);
    }
}

/// A toggle on a key and one on the strip.
#[test]
#[ignore = "needs a simulated deck, see above"]
fn toggle_shots() {
    for (theme, width) in [("dark", 1180.), ("light", 1180.), ("light", 760.)] {
        let mut shots = Shots::new(theme, width, 1400.);
        shots.act(|this, _, cx| {
            let volume = this.info("builtin/volume").cloned().unwrap();
            this.add(&volume, Some(Spot::Gap(100)), cx);
            this.make_toggle(cx);
            let key = this.info("builtin/key").or(this.info("builtin/open"));
            let key = key.cloned().unwrap();
            this.add(&key, Some(Spot::Key(0)), cx);
            this.make_toggle(cx);
            this.go_to_slide(1, cx);
        });
        shots.settle(20);
        shots.take("toggle-new");
        shots.act(|this, _, cx| {
            this.change_item(
                "look",
                |item| {
                    item.look.title = Some("Muted".into());
                    item.look.icon = Some("ph-bold:microphone-slash".into());
                    item.look.color = Some("#ff5050".into());
                },
                cx,
            );
        });
        shots.settle(30);
        shots.take("toggle-look");
        shots.act(|this, window, cx| {
            while this.document.undo() {}
            this.close_popups(window, cx);
            this.changed(cx);
            this.save_now(cx);
        });
        shots.settle(10);
    }
}

/// Routines, with some of everything. The daemon does not have to know them.
#[test]
#[ignore = "needs a simulated deck, see above"]
fn routine_shots() {
    use serde_json::json;
    use usrdeck_core::routine::{Routine, RoutineState, TopicInfo};

    let id = |name: &str| format!("{}-{name}", spot::new_id());
    let actions = json!([
        {"step": "action", "id": id("a"), "action": "builtin/brightness"},
        {"step": "wait", "time": 1500},
        {"step": "action", "id": id("b"), "action": "builtin/open"},
    ]);
    let program = |test: &str| json!({"id": id(test), "kind": "when/program"});
    let all: Vec<Routine> = serde_json::from_value(json!([
        {"id": "work", "name": "Start of work", "on": true, "triggers": [
            {"id": "t1", "when": "time", "at": "07:30", "days": [1, 2, 3, 4, 5]},
            {"id": "t2", "when": "every", "minutes": 15},
            {"id": "t3", "when": "key", "key": 2},
            {"id": "t4", "when": "event", "topic": "player", "of": "title", "to": "Intro"},
            {"id": "t5", "when": "becomes", "condition": program("c1")},
        ], "only_if": {"not": program("c2")}, "does": {"do": "actions", "steps": actions}},
        {"id": "night", "name": "Darker at night", "on": true, "triggers": [
            {"id": "t1", "when": "time", "at": "22:00"},
        ], "does": {"do": "script", "js": "usrdeck.deck;\n", "wants": ["deck"]}},
        {"id": "hand", "name": "Big red screen", "does": {"do": "actions", "steps": []}},
    ]))
    .unwrap();
    let states: Vec<RoutineState> = serde_json::from_value(json!([
        {"id": "work", "is_running": false, "next": 1_798_527_600_000_i64,
            "last": {"at": 1_798_441_200_000_i64, "trigger": "t1", "error": null}},
        {"id": "night", "is_running": false,
            "last": {"at": 1_798_441_200_000_i64, "trigger": "t1",
                "error": "TypeError: usrdeck.deck.dim is not a function, line 2"}},
    ]))
    .unwrap();
    let topics: Vec<TopicInfo> = serde_json::from_value(json!([
        {"topic": "player", "name": "Music", "parts": [["title", "The title"]]},
    ]))
    .unwrap();
    let code = usrdeck_core::grant::CodeState {
        subject: "night".into(),
        kind: usrdeck_core::grant::SubjectKind::Routine,
        name: "Darker at night".into(),
        profile: None,
        hash: "1".into(),
        wants: vec![usrdeck_core::grant::Permission::Deck],
        granted: None,
    };
    for (theme, width) in [("dark", 1180.), ("light", 1180.), ("light", 760.)] {
        let mut shots = Shots::new(theme, width, 1300.);
        shots.act(|this, _, cx| {
            this.hear(News::Routines(all.clone()), cx);
            this.hear(News::RoutineStates(states.clone()), cx);
            this.hear(News::Topics(topics.clone()), cx);
            this.hear(News::Code(vec![code.clone()]), cx);
            this.open_settings(Category::Routines, cx);
        });
        shots.take("routines");
        for name in ["work", "night"] {
            shots.act(|this, _, cx| {
                this.routines.open = Some(name.into());
                this.refresh_fields(cx);
                cx.notify();
            });
            shots.take(&format!("routine-{name}"));
        }
    }
}

/// The list with plugins of others, and the question before an installation.
#[test]
#[ignore = "needs a simulated deck, see above"]
fn browser_shots() {
    use super::tests::browser::{browser, catalog, question};
    use usrdeck_core::catalog::Replaced;
    for (theme, width) in [("dark", 1180.), ("light", 1180.), ("light", 760.)] {
        let mut shots = Shots::new(theme, width, 1000.);
        shots.act(|this, _, cx| {
            this.hear(News::Browser(browser(true)), cx);
            this.open_settings(Category::Plugins, cx);
        });
        shots.take("browser-row");
        shots.act(|this, _, cx| {
            this.shelf.is_open = true;
            this.hear(News::Catalog(Ok(Box::new(catalog()))), cx);
            let picture = image::RgbaImage::from_pixel(400, 90, image::Rgba([40, 90, 160, 255]));
            this.hear(News::Preview("lamps".into(), Some(picture)), cx);
        });
        shots.take("browser-list");
        shots.act(|this, _, cx| this.show_entry_for_tests("lamps", cx));
        shots.take("browser-entry");
        let mut update = question();
        update.author = "Bob Example".into();
        update.hosts[0].is_new = true;
        update.replaces = Some(Replaced {
            version: "1.1".into(),
            author: "Ada Example".into(),
            license: Some("MIT".into()),
        });
        for (name, question) in [("new", question()), ("update", update)] {
            shots.act(|this, _, cx| {
                this.show_question_for_tests(question.clone(), cx);
            });
            shots.take(&format!("install-{name}"));
        }
    }
}

/// What is in a file with a slideshow, before it goes out and before it comes in.
#[test]
#[ignore = "needs a simulated deck, see above"]
fn share_shots() {
    let file = std::env::temp_dir().join("usrdeck-shots.usrdeckitem");
    for (theme, width) in [("dark", 1180.), ("light", 1180.), ("light", 760.)] {
        let mut shots = Shots::new(theme, width, 1200.);
        shots.act(|this, _, cx| {
            let command = this.info("builtin/command").or(this.info("builtin/run"));
            let command = command.cloned().unwrap();
            this.add(&command, Some(Spot::Key(0)), cx);
            let field = command.fields.first().unwrap().key.clone();
            this.change_item(
                "command",
                |item| {
                    let text =
                        "notify-send --icon=dialog-information \"Build\" \"All tests passed\"";
                    inspector::set_setting(item, &field, text.into());
                },
                cx,
            );
            this.make_show(cx);
            let open = this.info("builtin/open").cloned().unwrap();
            this.add_another(&open, cx);
            this.show_open = false;
            this.ask_to_export(true, cx);
        });
        shots.settle(20);
        shots.take("share-export");
        let path = file.clone();
        shots.act(move |this, _, cx| {
            if let Some(share::Sharing::Export { shared, .. }) = &this.sharing {
                shared.write(&path).unwrap();
            }
            this.select(vec![Spot::Key(5)], cx);
            this.read_item_file(path.clone(), cx);
        });
        shots.settle(20);
        shots.take("share-import");
        shots.act(|this, window, cx| {
            this.sharing = None;
            while this.document.undo() {}
            this.close_popups(window, cx);
            this.changed(cx);
            this.save_now(cx);
        });
        shots.settle(10);
    }
    std::fs::remove_file(file).ok();
}

/// Several widgets for one place of the strip, a key, and a place with conditions.
#[test]
#[ignore = "needs a simulated deck, see above"]
fn turn_shots() {
    use usrdeck_core::model::Gesture;
    for (theme, width) in [("dark", 1180.), ("light", 1180.), ("light", 760.)] {
        let mut shots = Shots::new(theme, width, 1400.);
        let another = |shots: &mut Shots, id: &str| {
            shots.act(|this, _, cx| {
                let info = this.info(id).cloned().unwrap();
                this.add_another(&info, cx);
            });
            shots.settle(20);
        };
        shots.act(|this, _, cx| {
            let volume = this.info("builtin/volume").cloned().unwrap();
            this.add(&volume, Some(Spot::Gap(100)), cx);
        });
        shots.settle(20);
        shots.take("turns-one");
        another(&mut shots, "builtin/volume");
        shots.act(|this, _, cx| {
            this.show_open = true;
            cx.notify();
        });
        shots.take("turns-two");
        shots.act(|this, _, cx| {
            let volume = this.info("builtin/volume").cloned().unwrap();
            this.add_extra(Gesture::PressTwice, &volume, cx);
            this.show_open = false;
        });
        shots.settle(20);
        shots.take("turns-twice");
        shots.act(|this, _, cx| {
            this.show_open = false;
            let clock = this.info("builtin/clock").cloned().unwrap();
            this.add(&clock, Some(Spot::Key(0)), cx);
            this.select(vec![Spot::Key(0)], cx);
            this.make_block("when/page", true, cx);
        });
        shots.settle(20);
        shots.take("turns-conditions");
        shots.act(|this, window, cx| {
            while this.document.undo() {}
            this.close_popups(window, cx);
            this.changed(cx);
            this.save_now(cx);
        });
        shots.settle(10);
    }
}

/// The list of plugins with options, a question and permissions. `USRDECK_SHOTS_PLUGIN` can name a
/// plugin file to install.
#[test]
#[ignore = "needs a simulated deck, see above"]
fn plugin_shots() {
    use usrdeck_core::action::{Field, FieldKind};
    use usrdeck_core::grant::{CodeState, Permission, SubjectKind};
    use usrdeck_core::ipc::PluginKind;
    use usrdeck_core::provider::{Button, Options};
    let plugin = |id: &str, name: &str, kind| PluginInfo {
        id: id.into(),
        name: name.into(),
        version: "1.2.0".into(),
        author: "Somebody".into(),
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
    };
    let text = |key: &str, label: &str, note: &str| Field {
        key: key.into(),
        label: label.into(),
        note: note.into(),
        default: serde_json::json!(""),
        advanced: false,
        help: (key == "id").then(|| "https://deck.usrutils.org/guide/discord/".into()),
        needs: None,
        first: None,
        kind: FieldKind::Text {
            placeholder: String::new(),
        },
        ask: false,
        only: None,
    };
    let mut discord = plugin("discord", "Discord", PluginKind::BuiltIn);
    discord.options = Some(Options {
        status: "Not signed in".into(),
        fields: vec![
            text("id", "Client ID", ""),
            text("secret", "Client secret", ""),
        ],
        buttons: vec![Button {
            id: "login".into(),
            label: "Sign in".into(),
            note: "Discord asks you in its own window".into(),
            is_on: true,
        }],
        ..Options::default()
    });
    let mut openxlr = plugin("openxlr", "OpenXLR", PluginKind::BuiltIn);
    openxlr.removed = true;
    let mut weather = plugin("weather", "Weather", PluginKind::BuiltIn);
    weather.running = false;
    weather.changed = true;
    weather.problem = Some(
        "Its files were changed, so it is off. Restore it, or rename its folder to keep yours."
            .into(),
    );
    let mut spotify = plugin("spotify", "Spotify", PluginKind::BuiltIn);
    spotify.running = false;
    let plugins = vec![
        spotify,
        weather,
        discord,
        plugin("lights", "Lights", PluginKind::Web),
        openxlr,
    ];
    let state = |subject: &str, kind, wants: Vec<Permission>| CodeState {
        subject: subject.into(),
        kind,
        name: "Lights".into(),
        profile: None,
        hash: "1".into(),
        wants,
        granted: None,
    };
    for (theme, width) in [("dark", 1180.), ("light", 1180.), ("dark", 760.)] {
        let mut shots = Shots::new(theme, width, 980.);
        shots.name += "-plugins";
        shots.act(|this, _, cx| {
            let item = this.item(&Spot::Key(0)).unwrap().id.clone();
            this.code = vec![
                state(
                    "lights",
                    SubjectKind::Plugin,
                    vec![Permission::Deck, Permission::Network("192.168.0.9".into())],
                ),
                state(
                    &item,
                    SubjectKind::Item,
                    vec![Permission::System, Permission::Commands],
                ),
            ];
            this.hear_plugins(plugins.clone(), cx);
            this.removes_plugin = None;
            this.open_settings(Category::Plugins, cx);
            this.removes_plugin = Some("spotify".into());
        });
        shots.take("list");
        shots.act(|this, _, cx| {
            this.toggle_settings(cx);
            this.select(vec![Spot::Key(0)], cx);
        });
        shots.take("question");
    }
}

/// The window for code, with a real page in the simulated deck.
#[test]
#[ignore = "needs a simulated deck, see above"]
fn code_shots() {
    let code = |cx: &mut HeadlessAppContext, window: WindowHandle<CodeWindow>, file: PathBuf| {
        for _ in 0..12 {
            cx.update_window(window.into(), |_, window, _| window.refresh())
                .unwrap();
            std::thread::sleep(Duration::from_millis(50));
            cx.run_until_parked();
            cx.advance_clock(Duration::from_millis(50));
        }
        let picture = cx.capture_screenshot(window.into()).unwrap();
        picture.save(file).unwrap();
    };
    for (theme, spot) in [
        ("dark", Spot::Key(6)),
        ("light", Spot::Key(6)),
        ("dark", Spot::Gap(0)),
    ] {
        let mut shots = Shots::new(theme, 1180., 820.);
        let is_key = spot == Spot::Key(6);
        shots.name += if is_key { "-code" } else { "-code-strip" };
        shots.act(|this, _, cx| {
            this.document.change_page(None, |page| {
                page.keys.remove(&6);
                if !is_key {
                    page.strip.clear();
                }
            });
            let action = this.info("web/custom").expect("it is there").clone();
            this.add(&action, Some(spot), cx);
            if !is_key {
                let id = this.only_item().unwrap().id.clone();
                this.document.change_page(None, |page| {
                    page.strip.iter_mut().for_each(|widget| {
                        if widget.item.id == id {
                            widget.width = 800;
                        }
                    });
                });
                this.changed(cx);
            }
        });
        shots.settle(80);
        shots.take("item");
        let id = shots.cx.update(|cx| {
            let editor = shots
                .window
                .read_with(cx, |this, _| this.only_item().unwrap().id.clone());
            editor.unwrap()
        });
        shots.act(|this, _, cx| this.open_code(&id, cx));
        let window = shots.cx.update(|cx| {
            let window = shots
                .window
                .read_with(cx, |this, _| this.own_code.windows[&id]);
            window.unwrap()
        });
        let file =
            |shots: &Shots, what: &str| shots.folder.join(format!("{}-{what}.png", shots.name));
        let to = file(&shots, "html");
        code(&mut shots.cx, window, to);
        let js = "// A comment\nconst time = document.querySelector(\"#time\");\nlet count = 0;\n\nfunction show(now) {\n  if (now > 1.5 && /[a-z]+/i.test(`${count} clicks`)) {\n    time.textContent = count.toString();\n  }\n}\n\nconsole.log(\"The page has started\");\nconsole.warn(\"This line is long enough to need a second row, because it does not fit beside the others in this window, and nothing may be cut off\");\nshow(performance.now());\nmissing.function();\n";
        shots.act(|this, _, cx| {
            this.set_code(&id, &[("js".into(), js.into())], cx);
        });
        shots.settle(120);
        for (ix, name) in [(1, "css"), (2, "js"), (3, "permissions")] {
            shots.cx.update(|cx| {
                window
                    .update(cx, |this, window, cx| this.shoot(ix, window, cx))
                    .unwrap();
            });
            let to = file(&shots, name);
            code(&mut shots.cx, window, to);
        }
    }
}

/// The page with shortcuts: usual, changed, broken entries, and a conflict while recording.
#[test]
#[ignore = "needs a simulated deck, see above"]
fn shortcut_shots() {
    for (theme, width) in [("dark", 1180.), ("light", 1180.), ("light", 760.)] {
        let mut shots = Shots::new(theme, width, 1000.);
        shots.name += "-shortcuts";
        shots.act(|this, _, cx| this.open_settings(Category::Shortcuts, cx));
        shots.take("usual");
        let page = shots
            .window
            .update(&mut shots.cx, |this, _, _| this.shortcuts.clone());
        let page = page.unwrap();
        shots.act(|_, window, cx| page.update(cx, |page, cx| page.shoot(window, cx)));
        shots.take("changed");
    }
}

/// Places with conditions: the branches, a group, a widget on the strip and the menu.
#[test]
#[ignore = "needs a simulated deck, see above"]
fn block_shots() {
    use serde_json::json;
    use usrdeck_core::block::{Block, Condition, ConditionInfo, Test};
    let test = |kind: &str, settings: serde_json::Value| {
        Condition::Test(Test {
            id: spot::new_id(),
            kind: kind.into(),
            settings,
        })
    };
    for (theme, width, height) in [
        ("dark", 1180., 1100.),
        ("light", 1180., 1100.),
        ("light", 760., 1000.),
    ] {
        let mut shots = Shots::new(theme, width, height);
        shots.name += "-if";
        shots.act(|this, window, cx| {
            // Those of the daemon, and one with a list of programs.
            let mut all = this.conditions.clone();
            if !all.iter().any(|info| info.id == "when/program") {
                all.push(ConditionInfo {
                    id: "when/program".into(),
                    name: "Program is open".into(),
                    category: "Computer".into(),
                    note: String::new(),
                    icon: "ph-bold:app-window".into(),
                    sentence: "{program} is open".into(),
                    fields: vec![usrdeck_core::action::Field {
                        key: "program".into(),
                        label: "Program".into(),
                        note: String::new(),
                        default: "".into(),
                        advanced: false,
                        help: None,
                        needs: None,
                        first: None,
                        kind: usrdeck_core::action::FieldKind::Program {
                            placeholder: "firefox".into(),
                            files: false,
                        },
                        ask: false,
                        only: None,
                    }],
                    help: None,
                });
                this.hear_conditions(all, cx);
            }
            this.select(vec![Spot::Key(0)], cx);
            this.item_menu(Spot::Key(0), point(px(200.), px(150.)), window, cx);
        });
        shots.take("menu");
        shots.act(|this, window, cx| {
            this.close_popups(window, cx);
            this.make_block("when/program", false, cx);
            let volume = this.actions.iter().find(|info| info.id == "builtin/open");
            let volume = Rc::new(volume.cloned().unwrap());
            this.add(&volume, Some(Spot::Key(0)), cx);
            let change = |block: &mut Block| {
                let mut second = block.branches[0].clone();
                second.id = spot::new_id();
                for item in second.items_mut() {
                    *item = spot::copy_of(item);
                }
                let program = |name: &str| test("when/program", json!({ "program": name }));
                block.branches[0].when = Some(program("firefox"));
                second.when = Some(Condition::Any {
                    any: vec![
                        program("obs"),
                        Condition::Not {
                            not: Box::new(test("when/page", json!({}))),
                        },
                    ],
                });
                block.branches.insert(1, second);
            };
            this.change_block(None, change, cx);
            this.save_now(cx);
        });
        shots.settle(60);
        shots.take("one");
        shots.act(|this, _, cx| {
            let id = this.chosen_block().unwrap().id.clone();
            this.go_to_branch(&id, Some(1), cx);
        });
        shots.settle(40);
        shots.take("group");
        shots.act(|this, _, cx| {
            let id = this.chosen_block().unwrap().id.clone();
            this.go_to_branch(&id, Some(2), cx);
            this.block_open = true;
        });
        shots.settle(40);
        shots.take("otherwise");
        shots.act(|this, _, cx| {
            this.block_open = false;
            let widget = first_widget(this);
            this.select(vec![widget], cx);
            this.make_block("when/page", false, cx);
        });
        shots.settle(40);
        shots.take("strip");
        shots.act(|this, window, cx| {
            for _ in 0..8 {
                this.undo(&Undo, window, cx);
            }
            this.save_now(cx);
        });
        shots.settle(20);
    }
}

/// The box of a setting that a plugin searches for. `USRDECK_SHOTS_PLACES` is a file that tells
/// a stand-in for the server what to do: `ok`, `slow` or `broken`.
#[test]
#[ignore = "needs a simulated deck and a server for places, see above"]
fn place_box_shots() {
    use serde_json::json;
    let file = std::env::var_os("USRDECK_SHOTS_PLACES").expect("a file is given");
    let server = |mode: &str| std::fs::write(&file, mode).unwrap();
    let key = |extra: Option<&str>| inspector::SettingKey {
        extra: extra.map(str::to_string),
        key: "place".into(),
    };
    for (theme, width, height, what) in [
        ("dark", 1180., 900., ""),
        ("light", 1180., 900., ""),
        ("dark", 760., 640., "-narrow"),
        ("light", 760., 640., "-narrow"),
    ] {
        server("ok");
        let mut shots = Shots::new(theme, width, height);
        shots.name += &format!("{what}-place");
        let mut old = None;
        let set = |shots: &mut Shots, settings: serde_json::Value| {
            shots.act(|this, window, cx| {
                this.close_popups(window, cx);
                let change = |page: &mut Page| {
                    let mut item = page.keys.remove(&0).unwrap_or_else(|| {
                        serde_json::from_value(json!({"id": "place", "action": ""})).unwrap()
                    });
                    item.action = "weather/weather".into();
                    item.settings = settings;
                    item.look = Look::default();
                    page.keys.insert(0, item);
                };
                this.document.change_page(None, change);
                this.select(vec![Spot::Key(0)], cx);
                this.changed(cx);
            });
            shots.settle(40);
        };
        shots.act(|this, _, _| {
            old = this.document.page().unwrap().keys.get(&0).cloned();
        });
        set(&mut shots, json!({}));
        shots.take("closed-empty");
        let open = |shots: &mut Shots, typed: &str| {
            let typed = (!typed.is_empty()).then(|| typed.to_string());
            shots.act(|this, window, cx| {
                this.close_popups(window, cx);
                this.open_finder(&key(None), typed, window, cx);
            });
            shots.settle(60);
        };
        open(&mut shots, "Ber");
        shots.take("results");
        open(&mut shots, "Llan");
        shots.take("long");
        open(&mut shots, "Xyz");
        shots.take("nothing");
        open(&mut shots, "52.52, 13.41");
        shots.take("coordinates");
        server("broken");
        open(&mut shots, "Berlin");
        shots.take("offline");
        server("slow");
        shots.act(|this, window, cx| {
            this.close_popups(window, cx);
            this.open_finder(&key(None), Some("Berlin".into()), window, cx);
        });
        shots.settle(20);
        shots.take("searching");
        server("ok");
        open(&mut shots, "Ber");
        server("slow");
        shots.act(|this, window, cx| {
            let finder = this.finder.clone().unwrap();
            finder.update(cx, |finder, cx| finder.type_text("Berl", window, cx));
        });
        shots.settle(20);
        shots.take("searching-again");
        server("ok");
        set(&mut shots, json!({"search": "Berlin"}));
        shots.take("closed-old-text");
        open(&mut shots, "");
        shots.take("old-text");
        set(
            &mut shots,
            json!({"place": "52.52 13.41 Berlin, Land Berlin, Germany"}),
        );
        shots.take("closed");
        open(&mut shots, "");
        shots.take("used");
        let plugin_place = |shots: &mut Shots, place: &str| {
            let values = json!({ "place": place }).as_object().unwrap().clone();
            let id = "weather".to_string();
            shots.act(|this, _, _| this.link.send(Call::SetPluginOptions { id, values }));
            shots.settle(20);
        };
        plugin_place(&mut shots, "59.91 10.75 Oslo, Norway");
        set(&mut shots, json!({}));
        shots.take("closed-as-plugin");
        plugin_place(&mut shots, "");
        shots.act(|this, window, cx| {
            this.close_popups(window, cx);
            this.open_settings(Category::Plugins, cx);
        });
        shots.settle(60);
        shots.act(|this, _, cx| {
            this.plugin_items
                .retain(|(item, _)| item.id == "plugin weather");
            this.plugins.retain(|plugin| plugin.id == "weather");
            cx.notify();
        });
        shots.act(|this, window, cx| {
            this.open_finder(&key(Some("plugin weather")), Some("Ber".into()), window, cx);
        });
        shots.settle(60);
        shots.take("plugin");
        shots.act(|this, window, cx| {
            this.close_popups(window, cx);
            this.settings_open = None;
            this.document.change_page(None, |page| {
                page.keys.remove(&0);
                page.keys.extend(old.map(|item| (0, item)));
            });
            this.save_now(cx);
        });
        shots.settle(20);
    }
}

/// The search for programs while names and icons are on their way.
#[test]
#[ignore = "needs a simulated deck, see above"]
fn programs() {
    use crate::programs::Program;
    for theme in ["dark", "light"] {
        let mut shots = Shots::new(theme, 1180., 820.);
        let (sender, senders) = std::sync::mpsc::channel();
        let sender = std::sync::Mutex::new(sender);
        shots.act(|this, _, _| {
            this.programs.source = Arc::new(move |list| {
                sender.lock().unwrap().send(list).unwrap();
            });
        });
        let open = |shots: &mut Shots, with_icon: bool| {
            shots.act(|this, window, cx| {
                this.pick_program(with_icon, |_, _, _| {}, window, cx);
            });
        };
        open(&mut shots, true);
        shots.settle(8);
        shots.take("programs-none");
        let list = senders.recv().unwrap();
        let logo = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/logo/png/usrdeck-icon-dark-64.png"
        );
        let names = ["Calculator", "Files", "Mail", "Music", "Photos", "Web"];
        let some = names.iter().enumerate().map(|(ix, name)| Program {
            name: (*name).into(),
            command: name.to_lowercase(),
            icon: (ix < 3).then(|| logo.into()),
        });
        list.try_send(some.collect()).unwrap();
        shots.settle(20);
        shots.take("programs-icons-follow");
        open(&mut shots, false);
        shots.settle(20);
        shots.take("programs-names");
        shots.act(|this, window, cx| {
            this.close_popups(window, cx);
        });
    }
}

/// A visualizer over the first row. Many pictures a second hold the shots up, so set
/// `pictures_per_second 10` before when something plays.
#[test]
#[ignore = "needs a simulated deck, see above"]
fn span_shots() {
    use usrdeck_core::span::{KeySize, WHOLE};
    let row = KeySize {
        columns: WHOLE,
        rows: 1,
    };
    for (theme, width) in [("dark", 1180.), ("light", 1180.), ("light", 760.)] {
        let mut shots = Shots::new(theme, width, 1000.);
        for (name, size, has_other) in [
            ("one", KeySize::default(), true),
            (
                "three",
                KeySize {
                    columns: 3,
                    rows: 2,
                },
                false,
            ),
            ("row", row, false),
        ] {
            shots.act(|this, _, cx| {
                let info = this.info("builtin/equalizer").unwrap().clone();
                let other = this.info("builtin/mute").or(this.info("builtin/open"));
                let other = other.unwrap().clone();
                this.document.change_raw_page(|page| {
                    page.keys.clear();
                    let mut item = new_item(&info);
                    item.size = size;
                    page.keys.insert(0, item);
                    if has_other {
                        page.keys.insert(4, new_item(&other));
                    }
                });
                this.changed(cx);
                this.select(vec![Spot::Key(0)], cx);
            });
            shots.settle(40);
            shots.take(&format!("span-{name}"));
        }
        shots.act(|this, _, cx| {
            this.hold_span(KeySize::default(), cx);
        });
        shots.take("span-held");
    }
}

/// The widget of a player with a visualizer behind it, and the visualizer on a key.
#[test]
#[ignore = "needs a simulated deck, see above"]
fn color_shots() {
    for (theme, width) in [("dark", 1180.), ("light", 760.)] {
        let mut shots = Shots::new(theme, width, 1300.);
        for (name, color) in [("cover", "cover"), ("own", "own")] {
            shots.act(|this, _, cx| {
                let info = this.info("spotify/now").unwrap().clone();
                let mut item = new_item(&info);
                item.settings["behind"] = "both".into();
                item.settings["eq_color"] = color.into();
                let spot = Spot::Widget(item.id.clone());
                this.document.change_raw_page(|page| {
                    page.strip = vec![usrdeck_core::model::Widget {
                        x: 0,
                        width: 400,
                        dials: Vec::new(),
                        item,
                    }];
                });
                this.changed(cx);
                this.select(vec![spot], cx);
            });
            shots.settle(20);
            shots.take(&format!("color-{name}"));
        }
        shots.act(|this, _, cx| {
            let info = this.info("builtin/equalizer").unwrap().clone();
            this.document.change_raw_page(|page| {
                page.keys.insert(0, new_item(&info));
            });
            this.changed(cx);
            this.select(vec![Spot::Key(0)], cx);
        });
        shots.settle(20);
        shots.take("color-key");
    }
}
