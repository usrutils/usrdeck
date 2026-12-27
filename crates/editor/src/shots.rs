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
            crate::keys::bind(cx);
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
        shots.act(|this, _, cx| this.select(vec![Spot::Widget("w1".into())], cx));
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
        shots.act(|this, _, cx| this.select(vec![Spot::Widget("w1".into())], cx));
        shots.take("gestures-none");
        shots.act(|this, _, cx| {
            let find = |id: &str| this.actions.iter().find(|info| info.id == id).cloned();
            let (volume, brightness) = (find("builtin/volume"), find("builtin/brightness"));
            this.add_extra(Gesture::Turn, &brightness.unwrap(), cx);
            this.add_extra(Gesture::Turn, &volume.unwrap(), cx);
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
