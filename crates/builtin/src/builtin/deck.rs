// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Pages, profiles and the brightness of the deck. The daemon does the work.

use serde_json::Value;
use usrdeck_core::action::{ActionInfo, Place};
use usrdeck_core::file::kinds::{PROFILE, ROUTINES};
use usrdeck_core::model;
use usrdeck_core::paths;
use usrdeck_core::provider::Command;
use usrdeck_core::routine::{self, ACTION};

use super::{Action, Context, Now};
use crate::fields;
use crate::pen::{Pen, TEXT, YELLOW};
use crate::system;
use crate::worker::{number, text};

const CATEGORY: &str = "Deck";

pub fn page_info(profiles: &[model::Profile]) -> ActionInfo {
    let mut options = vec![
        ("next".to_string(), "Next page".to_string()),
        ("previous".into(), "Previous page".into()),
    ];
    for profile in profiles {
        for (number, page) in profile.pages.iter().enumerate() {
            let name = page_name(page, number);
            let label = if profiles.len() > 1 {
                format!("{name} ({})", profile.name)
            } else {
                name
            };
            options.push((page.id.clone(), label));
        }
    }
    fields::action(
        "builtin/page",
        "Page",
        CATEGORY,
        "files",
        fields::ALL,
        "Opens a page. A dial turns through all of them.",
        vec![fields::choice("to", "Open", &options)],
    )
}

pub fn profile_info(profiles: &[model::Profile]) -> ActionInfo {
    let mut options = vec![(String::new(), "None".to_string())];
    options.extend(
        profiles
            .iter()
            .map(|one| (one.id.clone(), one.name.clone())),
    );
    fields::action(
        "builtin/profile",
        "Profile",
        CATEGORY,
        "stack",
        fields::ALL,
        "Opens another profile",
        vec![fields::choice("profile", "Profile", &options)],
    )
}

pub fn brightness_info() -> ActionInfo {
    let options = [("set", "Set it"), ("up", "Brighter"), ("down", "Darker")];
    fields::action(
        "builtin/brightness",
        "Brightness",
        CATEGORY,
        "sun",
        &[Place::Key, Place::Dial],
        "Brightness of the deck. On a dial, turn to change it and press to set it.",
        vec![
            fields::choice("do", "A key press", &options),
            fields::number("value", "Brightness to set", 80, (0, 100, 5)),
            fields::number("step", "Step", 10, (1, 50, 1)),
        ],
    )
}

pub fn slideshow_info(profiles: &[model::Profile]) -> ActionInfo {
    let mut shows = vec![(String::new(), "All on the page".to_string())];
    for profile in profiles {
        let pages = profile.pages.iter().enumerate();
        let pages = pages.map(|(number, page)| (page_name(page, number), page));
        let pinned = std::iter::once(("all pages".to_string(), &profile.pinned));
        for (name, page) in pages.chain(pinned) {
            for (number, show) in page.shows.iter().enumerate() {
                let own = match show.name.trim() {
                    "" => format!("Slideshow {}", number + 1),
                    own => own.into(),
                };
                let label = match profiles.len() {
                    1 => format!("{own} ({name})"),
                    _ => format!("{own} ({name}, {})", profile.name),
                };
                shows.push((show.id.clone(), label));
            }
        }
    }
    let options = [
        ("next", "Next slide"),
        ("previous", "Previous slide"),
        ("slide", "A certain slide"),
    ];
    fields::action(
        "builtin/slideshow",
        "Change widget or slide",
        CATEGORY,
        "slideshow",
        &[Place::Key, Place::Dial],
        "Shows the next widget or slide of a slideshow on this page. A dial goes forward and back.",
        vec![
            fields::choice("do", "Show", &options),
            fields::note(
                fields::number("slide", "Slide", 1, (1, 100, 1)),
                "Only for a certain slide",
            ),
            fields::note(
                fields::choice("show", "Slideshow", &shows),
                "It has to be on the open page",
            ),
        ],
    )
}

pub fn folder_info(profiles: &[model::Profile]) -> ActionInfo {
    let mut options = vec![(String::new(), "None".to_string())];
    for profile in profiles {
        for (number, page) in profile.pages.iter().enumerate() {
            if page.parent.is_some() {
                options.push((page.id.clone(), page_name(page, number)));
            }
        }
    }
    fields::action(
        "builtin/folder",
        "Folder",
        CATEGORY,
        "folder",
        fields::ALL,
        "Opens a page inside of this one",
        vec![fields::choice("page", "Folder", &options)],
    )
}

pub fn back_info() -> ActionInfo {
    fields::action(
        "builtin/folder-back",
        "Back",
        CATEGORY,
        "arrow-bend-up-left",
        fields::ALL,
        "Leaves the folder",
        vec![],
    )
}

pub fn standby_info() -> ActionInfo {
    fields::action(
        "builtin/standby",
        "Standby",
        CATEGORY,
        "moon",
        fields::ALL,
        "Darkens the deck until somebody touches it. The settings of usrdeck say what it shows.",
        vec![],
    )
}

pub fn routine_info(routines: &[routine::Routine]) -> ActionInfo {
    let mut options = vec![(String::new(), "None".to_string())];
    let names = routines.iter();
    options.extend(names.map(|one| (one.id.clone(), one.name.clone())));
    fields::action(
        ACTION,
        "Run a routine",
        CATEGORY,
        "repeat",
        fields::ALL,
        "Runs a routine once, also when it is off",
        vec![fields::choice("routine", "Routine", &options)],
    )
}

pub fn nothing_info() -> ActionInfo {
    ActionInfo {
        // So a dial or a key next to it can be linked with it, as with a clock.
        ignores_press: true,
        ..fields::action(
            "builtin/nothing",
            "Nothing",
            CATEGORY,
            "prohibit",
            &[Place::Dial],
            "Turns off a press, a turn or a tap. A key or widget that only shows something is Picture or text.",
            vec![],
        )
    }
}

fn page_name(page: &model::Page, number: usize) -> String {
    if page.name.is_empty() {
        format!("Page {}", number + 1)
    } else {
        page.name.clone()
    }
}

/// The saved profiles by name. Broken files are left out, the daemon reports them.
pub fn read_profiles() -> Vec<model::Profile> {
    let files = std::fs::read_dir(paths::config().join("profiles"));
    let mut profiles: Vec<model::Profile> = files
        .into_iter()
        .flatten()
        .flatten()
        .map(|file| file.path())
        .filter(|path| path.extension().is_some_and(|end| end == "json"))
        .filter_map(|path| PROFILE.load(&path).ok())
        .collect();
    profiles.sort_by_key(|profile| profile.name.to_lowercase());
    profiles
}

pub fn read_routines() -> Vec<routine::Routine> {
    let path = paths::config().join("routines.json");
    let all = ROUTINES.load::<routine::Routines>(&path);
    all.map(|all| all.routines).unwrap_or_default()
}

/// Tells when a file of a profile or the routines changed. The daemon makes both folders before
/// it starts the actions. `changed` makes what is called for one of them.
pub fn watch<T: Fn() -> bool + Send + 'static>(changed: impl Fn() -> T) {
    system::watch(&paths::config().join("profiles"), changed());
    system::watch(&paths::config(), changed());
}

#[derive(Default)]
pub struct Page {
    to: String,
    name: String,
    /// The profile with the page.
    profile: Option<String>,
}

impl Action for Page {
    fn settings(&mut self, settings: &Value) {
        self.to = text(settings, "to", "next").into();
        (self.name, self.profile) = (String::new(), None);
        if matches!(self.to.as_str(), "next" | "previous") {
            return;
        }
        for profile in read_profiles() {
            let mut pages = profile.pages.iter().enumerate();
            if let Some((number, page)) = pages.find(|(_, page)| page.id == self.to) {
                self.name = page_name(page, number);
                self.profile = Some(profile.id.clone());
            }
        }
    }

    fn press(&mut self, cx: &Context) {
        match self.to.as_str() {
            "next" => cx.out.command(Command::NextPage),
            "previous" => cx.out.command(Command::PreviousPage),
            id => {
                let Some(profile) = &self.profile else {
                    cx.out.failed(cx.item, "This page does not exist any more");
                    return;
                };
                let (profile, id) = (profile.clone(), id.to_string());
                cx.out.command(Command::Profile { id: profile });
                cx.out.command(Command::Page { id });
            }
        }
    }

    fn turn(&mut self, steps: i32, _pressed: bool, cx: &Context) {
        cx.out.command(if steps > 0 {
            Command::NextPage
        } else {
            Command::PreviousPage
        });
    }

    fn draw(&mut self, pen: &mut Pen, _now: Now) {
        let icon = match self.to.as_str() {
            "next" => "caret-right",
            "previous" => "caret-left",
            _ => "file",
        };
        pen.button(icon, TEXT, &self.name);
    }
}

#[derive(Default)]
pub struct Profile {
    id: String,
    name: String,
}

impl Action for Profile {
    fn settings(&mut self, settings: &Value) {
        self.id = text(settings, "profile", "").into();
        let mut profiles = read_profiles().into_iter();
        let found = profiles.find(|profile| profile.id == self.id);
        self.name = found.map(|profile| profile.name).unwrap_or_default();
    }

    fn press(&mut self, cx: &Context) {
        if self.name.is_empty() {
            cx.out
                .failed(cx.item, "No profile is chosen, or it is gone");
        } else {
            let id = self.id.clone();
            cx.out.command(Command::Profile { id });
        }
    }

    fn draw(&mut self, pen: &mut Pen, _now: Now) {
        pen.button("stack", TEXT, &self.name);
    }
}

#[derive(Default)]
pub struct Brightness {
    what: String,
    value: u8,
    step: i8,
}

impl Action for Brightness {
    fn settings(&mut self, settings: &Value) {
        self.what = text(settings, "do", "set").into();
        self.value = number(settings, "value", 80.0).clamp(0.0, 100.0) as u8;
        self.step = number(settings, "step", 10.0).clamp(1.0, 50.0) as i8;
    }

    fn press(&mut self, cx: &Context) {
        cx.out.command(match self.what.as_str() {
            "up" => Command::ChangeBrightness { by: self.step },
            "down" => Command::ChangeBrightness { by: -self.step },
            _ => Command::Brightness { value: self.value },
        });
    }

    fn turn(&mut self, steps: i32, _pressed: bool, cx: &Context) {
        let by = steps.saturating_mul(self.step.into()).clamp(-100, 100) as i8;
        cx.out.command(Command::ChangeBrightness { by });
    }

    fn draw(&mut self, pen: &mut Pen, _now: Now) {
        match self.what.as_str() {
            "up" => pen.button("sun", YELLOW, "Brighter"),
            "down" => pen.button("sun-dim", YELLOW, "Darker"),
            _ => pen.button("sun", YELLOW, &format!("{}%", self.value)),
        }
    }
}

#[derive(Default)]
pub struct Slideshow {
    what: String,
    slide: u32,
    show: Option<String>,
}

impl Slideshow {
    fn step(&self, forward: bool) -> Command {
        let show = self.show.clone();
        if forward {
            Command::NextSlide { show }
        } else {
            Command::PreviousSlide { show }
        }
    }
}

impl Action for Slideshow {
    fn settings(&mut self, settings: &Value) {
        self.what = text(settings, "do", "next").into();
        self.slide = number(settings, "slide", 1.0).clamp(1.0, 1000.0) as u32;
        let show = text(settings, "show", "").trim();
        self.show = (!show.is_empty()).then(|| show.into());
    }

    fn press(&mut self, cx: &Context) {
        cx.out.command(match self.what.as_str() {
            "previous" => self.step(false),
            "slide" => Command::Slide {
                show: self.show.clone(),
                index: self.slide - 1,
            },
            _ => self.step(true),
        });
    }

    fn turn(&mut self, steps: i32, _pressed: bool, cx: &Context) {
        for _ in 0..steps.unsigned_abs().min(20) {
            cx.out.command(self.step(steps > 0));
        }
    }

    fn draw(&mut self, pen: &mut Pen, _now: Now) {
        match self.what.as_str() {
            "previous" => pen.button("caret-circle-left", TEXT, ""),
            "slide" => pen.button("slideshow", TEXT, &format!("Slide {}", self.slide)),
            _ => pen.button("caret-circle-right", TEXT, ""),
        }
    }
}

#[derive(Default)]
pub struct Folder {
    page: String,
    name: String,
}

impl Action for Folder {
    fn settings(&mut self, settings: &Value) {
        self.page = text(settings, "page", "").into();
        self.name.clear();
        if self.page.is_empty() {
            return;
        }
        for profile in read_profiles() {
            let mut pages = profile.pages.iter().enumerate();
            if let Some((number, page)) = pages.find(|(_, page)| page.id == self.page) {
                self.name = page_name(page, number);
            }
        }
    }

    fn press(&mut self, cx: &Context) {
        if self.page.is_empty() {
            cx.out.failed(cx.item, "No folder is set");
        } else {
            let id = self.page.clone();
            cx.out.command(Command::Page { id });
        }
    }

    fn draw(&mut self, pen: &mut Pen, _now: Now) {
        pen.button("folder", TEXT, &self.name);
    }
}

#[derive(Default)]
pub struct Back;

impl Action for Back {
    fn settings(&mut self, _settings: &Value) {}

    fn press(&mut self, cx: &Context) {
        cx.out.command(Command::ParentPage);
    }

    fn draw(&mut self, pen: &mut Pen, _now: Now) {
        pen.button("arrow-bend-up-left", TEXT, "");
    }
}

#[derive(Default)]
pub struct Standby;

impl Action for Standby {
    fn settings(&mut self, _settings: &Value) {}

    fn press(&mut self, cx: &Context) {
        cx.out.command(Command::Standby { is_on: true });
    }

    fn draw(&mut self, pen: &mut Pen, _now: Now) {
        pen.button("moon", TEXT, "");
    }
}

#[derive(Default)]
pub struct Routine {
    id: String,
    name: String,
}

impl Action for Routine {
    fn settings(&mut self, settings: &Value) {
        self.id = text(settings, "routine", "").into();
        let mut routines = read_routines().into_iter();
        let found = routines.find(|routine| routine.id == self.id);
        self.name = found.map(|routine| routine.name).unwrap_or_default();
    }

    fn press(&mut self, cx: &Context) {
        if self.id.is_empty() {
            cx.out.failed(cx.item, "No routine is chosen");
        } else {
            let id = self.id.clone();
            cx.out.command(Command::Routine { id });
        }
    }

    fn draw(&mut self, pen: &mut Pen, _now: Now) {
        pen.button("repeat", TEXT, &self.name);
    }
}

/// Only what the user gives it: an icon, a title and a background.
pub struct Nothing;

impl Action for Nothing {
    fn settings(&mut self, _settings: &Value) {}

    fn draw(&mut self, _pen: &mut Pen, _now: Now) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin::keyboard::Keyboard;
    use crate::worker::Out;
    use serde_json::json;
    use std::sync::mpsc::channel;
    use usrdeck_core::provider::FromProvider;

    #[test]
    fn nothing_does_nothing() {
        assert!(sent(&mut Nothing, json!({})).is_empty());
        assert!(nothing_info().ignores_press);
    }

    /// What a press sends, and then two steps back of a dial.
    fn sent(action: &mut dyn Action, settings: Value) -> Vec<FromProvider> {
        let (outbox, inbox) = channel();
        let out = Out::new("test", outbox);
        let keyboard = Keyboard::start(out.clone());
        let cx = Context {
            item: "a",
            now: Now::get(),
            out: &out,
            keyboard: &keyboard,
            link: None,
            sound: None,
            apps: &Default::default(),
        };
        action.settings(&settings);
        action.press(&cx);
        action.turn(-2, false, &cx);
        inbox.try_iter().map(|(_, message)| message).collect()
    }

    #[test]
    fn slides() {
        let command = |command| FromProvider::Command { command };
        let show = || Some("s".to_string());
        let mut action = Slideshow::default();
        let all = sent(&mut action, json!({}));
        let back = Command::PreviousSlide { show: None };
        let expected = [Command::NextSlide { show: None }, back.clone(), back];
        assert_eq!(all, expected.map(command));
        let first = |action: &mut Slideshow, settings| sent(action, settings).remove(0);
        assert_eq!(
            first(&mut action, json!({"do": "slide", "slide": 3, "show": "s"})),
            command(Command::Slide {
                show: show(),
                index: 2
            })
        );
        assert_eq!(
            first(&mut action, json!({"do": "previous", "show": " s "})),
            command(Command::PreviousSlide { show: show() })
        );
    }

    #[test]
    fn folders() {
        let page = |id: &str| FromProvider::Command {
            command: Command::Page { id: id.into() },
        };
        let mut folder = Folder::default();
        assert_eq!(sent(&mut folder, json!({"page": "p"})), [page("p")]);
        let failed = sent(&mut folder, json!({}));
        assert!(matches!(&failed[..], [FromProvider::Failed { .. }]));
        let back = FromProvider::Command {
            command: Command::ParentPage,
        };
        assert_eq!(sent(&mut Back, json!({})), [back]);
    }
}
