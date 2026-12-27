// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Pages, profiles and the brightness of the deck. The daemon does the work.

use std::mem::MaybeUninit;

use rustix::fs::inotify;
use serde_json::Value;
use usrdeck_core::action::{ActionInfo, Place};
use usrdeck_core::model;
use usrdeck_core::paths;
use usrdeck_core::provider::Command;

use super::{Action, Context, Now};
use crate::fields;
use crate::pen::{Pen, TEXT, YELLOW};
use crate::worker::{number, spawn, text};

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
        .filter_map(|path| serde_json::from_slice(&std::fs::read(path).ok()?).ok())
        .collect();
    profiles.sort_by_key(|profile| profile.name.to_lowercase());
    profiles
}

/// Tells when a profile file changed. The daemon makes the folder before it starts the actions.
pub fn watch(changed: impl Fn() -> bool + Send + 'static) {
    let Ok(watch) = inotify::init(inotify::CreateFlags::CLOEXEC) else {
        return;
    };
    let events = inotify::WatchFlags::CLOSE_WRITE
        | inotify::WatchFlags::MOVED_TO
        | inotify::WatchFlags::DELETE;
    if inotify::add_watch(&watch, paths::config().join("profiles"), events).is_err() {
        return;
    }
    spawn("profiles", move || {
        let mut buffer = [MaybeUninit::uninit(); 4096];
        while rustix::io::read(&watch, &mut buffer).is_ok() {
            if !changed() {
                return;
            }
        }
    });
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
