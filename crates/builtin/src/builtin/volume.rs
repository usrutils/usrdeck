// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The volume of the speakers, the microphone or one app.

use std::time::{Duration, SystemTime};

use serde_json::Value;
use usrdeck_core::action::{ActionInfo, Field};

use super::{Action, Context, Now};
use crate::audio::{MOST, Volumed};
use crate::dress::{self, Level};
use crate::fields;
use crate::known::Known;
use crate::pen::Pen;
use crate::worker::{number, text};

const CATEGORY: &str = "Sound";
/// The server may still tell the volume from before the last step for this long.
const SETTLE: Duration = Duration::from_millis(600);

pub const PRESSES: [(&str, &str); 3] = [("mute", "Mute"), ("up", "Louder"), ("down", "Quieter")];

/// The settings that all volumes have.
pub fn level_fields(presses: &[(&str, &str)]) -> Vec<Field> {
    let mut all = vec![
        fields::choice("press", "A press", presses),
        dress::label_field(),
        dress::long_field(),
    ];
    all.extend(dress::progress_fields());
    all.push(fields::advanced(fields::note(
        fields::number("step", "Step", 5, (1, 25, 1)),
        "In percent, for each press or step of the dial",
    )));
    all
}

fn most_field() -> Field {
    fields::advanced(fields::number("most", "Loudest", 100, (50, MOST, 5)))
}

pub fn device_info() -> ActionInfo {
    let devices = [("output", "Speakers"), ("input", "Microphone")];
    let mut settings = vec![fields::choice("device", "Volume of", &devices)];
    settings.extend(level_fields(&PRESSES));
    settings.push(most_field());
    settings.push(dress::warn_field());
    fields::action(
        "builtin/volume",
        "Volume",
        CATEGORY,
        "speaker-high",
        fields::ALL,
        "The device that the system uses now",
        settings,
    )
}

pub fn app_info(apps: &Known) -> ActionInfo {
    let options = apps.options(&[("", "The app that plays")]);
    let mut settings = vec![fields::choice("app", "App", &options)];
    settings.extend(level_fields(&PRESSES));
    settings.push(most_field());
    settings.push(dress::warn_field());
    fields::action(
        "builtin/app-volume",
        "Volume of an app",
        CATEGORY,
        "sliders-horizontal",
        fields::ALL,
        "Apps are in the list once they have played something",
        settings,
    )
}

enum What {
    Output,
    Input,
    App(String),
}

pub struct Volume {
    what: What,
    /// How people call the app of the settings.
    app: String,
    press: String,
    step: f32,
    most: f32,
    connected: bool,
    now: Option<Volumed>,
    /// Set by us and not confirmed yet, with the time when the server is believed again.
    wanted: Option<(f32, Duration)>,
}

impl Volume {
    fn new(what: What) -> Self {
        Self {
            what,
            app: String::new(),
            press: "mute".into(),
            step: 0.05,
            most: 1.0,
            connected: false,
            now: None,
            wanted: None,
        }
    }

    pub fn device() -> Self {
        Self::new(What::Output)
    }

    pub fn app() -> Self {
        Self::new(What::App(String::new()))
    }

    fn volume(&self) -> f32 {
        let real = self.now.as_ref().map_or(0.0, Volumed::volume);
        self.wanted.map_or(real, |(volume, _)| volume)
    }

    fn change(&mut self, steps: i32, cx: &Context) {
        let Some((target, link)) = self.now.as_ref().zip(cx.link) else {
            cx.out.failed(cx.item, self.missing());
            return;
        };
        let to = stepped(self.volume(), steps, self.step, self.most);
        cx.out.result(cx.item, link.set_volume(target, to));
        self.wanted = Some((to, cx.now.boot + SETTLE));
    }

    fn missing(&self) -> String {
        match &self.what {
            _ if !self.connected => "The sound server is not running".into(),
            What::App(name) if name.is_empty() => "No app plays anything".into(),
            What::App(_) => format!("{} plays nothing", self.app),
            _ => "There is no such device".into(),
        }
    }
}

/// To the next multiple of the step, so 43 % and two steps of 5 become 50 %.
pub fn stepped(from: f32, steps: i32, step: f32, most: f32) -> f32 {
    let place = from / step;
    let near = (place - place.round()).abs() < 0.02;
    let start = match steps {
        _ if near => place.round(),
        1.. => place.floor(),
        _ => place.ceil(),
    };
    let to = (start + steps as f32) * step;
    // Something louder than the limit does not jump down when it is turned up.
    to.clamp(0.0, if steps > 0 { most.max(from) } else { f32::MAX })
}

impl Action for Volume {
    fn settings(&mut self, settings: &Value) {
        self.what = match &self.what {
            What::App(_) => What::App(text(settings, "app", "").into()),
            _ if text(settings, "device", "output") == "input" => What::Input,
            _ => What::Output,
        };
        self.press = text(settings, "press", "mute").into();
        self.step = (number(settings, "step", 5.0) / 100.0).clamp(0.01, 0.25) as f32;
        self.most =
            (number(settings, "most", 100.0) / 100.0).clamp(0.5, f64::from(MOST) / 100.0) as f32;
    }

    fn press(&mut self, cx: &Context) {
        match self.press.as_str() {
            "up" => self.change(1, cx),
            "down" => self.change(-1, cx),
            _ => {
                let Some((target, link)) = self.now.as_ref().zip(cx.link) else {
                    cx.out.failed(cx.item, self.missing());
                    return;
                };
                cx.out.result(cx.item, link.set_mute(target, !target.muted));
            }
        }
    }

    fn turn(&mut self, steps: i32, _pressed: bool, cx: &Context) {
        self.change(steps, cx);
    }

    fn tick(&mut self, cx: &Context) {
        if self.wanted.is_some_and(|(_, until)| cx.now.boot >= until) {
            self.wanted = None;
        }
    }

    fn sound(&mut self, cx: &Context) {
        self.connected = cx.sound.is_some();
        self.app = match &self.what {
            What::App(name) => cx.apps.label(name).unwrap_or(name).into(),
            _ => String::new(),
        };
        self.now = cx.sound.and_then(|sound| match &self.what {
            What::Output => sound.output.clone(),
            What::Input => sound.input.clone(),
            What::App(name) if name.is_empty() => sound.apps.first().cloned(),
            What::App(name) => sound.apps.iter().find(|app| app.name == *name).cloned(),
        });
        if self.now.is_none() {
            self.wanted = None;
        }
    }

    fn draw(&mut self, pen: &mut Pen, _now: Now) {
        let volume = self.volume();
        let muted = self.now.as_ref().is_none_or(|now| now.muted);
        let icon = match (&self.what, muted) {
            (What::Input, true) => "microphone-slash",
            (What::Input, false) => "microphone",
            (_, true) => "speaker-slash",
            _ if volume <= 0.0 => "speaker-none",
            _ if volume < 0.5 => "speaker-low",
            _ => "speaker-high",
        };
        let name = self.now.as_ref().map_or(&*self.app, Volumed::shown_name);
        let value = match self.now {
            Some(_) => format!("{:.0}%", volume * 100.0),
            None => "-".into(),
        };
        pen.level(&Level {
            icon,
            name,
            value: &value,
            part: volume / self.most,
            off: muted,
            // Without a higher limit something else made it louder, up to what is usual.
            volume: Some((volume, if self.most > 1.0 { self.most } else { 1.5 })),
            ..Level::default()
        });
    }

    fn next(&self, now: Now, _shown: bool) -> Option<SystemTime> {
        let (_, until) = self.wanted?;
        Some(now.wall + until.saturating_sub(now.boot))
    }

    fn needs_sound(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{Kind, Sound};

    #[test]
    fn steps_land_on_round_numbers() {
        let percent = |from: f32, steps| (stepped(from, steps, 0.05, 1.0) * 100.0).round();
        assert_eq!(percent(0.43, 1), 45.0);
        assert_eq!(percent(0.43, 2), 50.0);
        assert_eq!(percent(0.43, -1), 40.0);
        assert_eq!(percent(0.45, -1), 40.0);
        assert_eq!(percent(0.98, 3), 100.0);
        assert_eq!(percent(0.02, -4), 0.0);
        assert_eq!(percent(1.2, 1), 120.0);
        assert_eq!(percent(1.2, -1), 115.0);
    }

    #[test]
    fn an_app_keeps_its_name_in_the_settings_and_shows_a_better_one() {
        let (outbox, _inbox) = std::sync::mpsc::channel();
        let out = crate::worker::Out::new("test", outbox);
        let keyboard = super::super::Keyboard::start(out.clone());
        let sound = Sound {
            apps: vec![Volumed {
                kind: Kind::App,
                name: "Maker.Player".into(),
                title: Some("Music player".into()),
                parts: vec![crate::audio::full(1)],
                muted: false,
            }],
            ..Sound::default()
        };
        let mut apps = Known::default();
        apps.add("Maker.Player", "Music player");
        let cx = |sound| Context {
            item: "a",
            now: Now::get(),
            out: &out,
            keyboard: &keyboard,
            link: None,
            sound,
            apps: &apps,
        };
        let drawing = |volume: &mut Volume| {
            let mut pen = Pen::new(200, 100);
            volume.draw(&mut pen, Now::get());
            format!("{:?}", pen.finish())
        };
        let mut volume = Volume::app();
        volume.settings(&serde_json::json!({ "app": "Maker.Player" }));
        volume.sound(&cx(Some(&sound)));
        let drawn = drawing(&mut volume);
        assert!(drawn.contains("Music player") && drawn.contains("100%"));
        // Not only while it plays.
        volume.sound(&cx(Some(&Sound::default())));
        let drawn = drawing(&mut volume);
        assert!(drawn.contains("Music player") && !drawn.contains("100%"));
        assert_eq!(volume.missing(), "Music player plays nothing");
    }
}
