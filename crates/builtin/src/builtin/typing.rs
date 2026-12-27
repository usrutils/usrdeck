// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Actions that press keys.

use serde_json::Value;
use usrdeck_core::action::ActionInfo;

use super::{Action, Context, Now};
use crate::fields;
use crate::pen::{MUTED, Pen, TEXT, area, measure, size};
use crate::worker::{switch, text};

const CATEGORY: &str = "Keyboard";

pub fn hotkey_info() -> ActionInfo {
    fields::action(
        "builtin/hotkey",
        "Shortcut",
        CATEGORY,
        "keyboard",
        fields::ALL,
        "Presses keys, and holds them as long as the key of the deck is down",
        vec![
            fields::shortcut("keys", "Keys"),
            fields::note(fields::shortcut("right", "Turn right"), "Only on a dial"),
            fields::note(fields::shortcut("left", "Turn left"), "Only on a dial"),
            fields::text("name", "Name", ""),
        ],
    )
}

pub fn text_info() -> ActionInfo {
    fields::action(
        "builtin/text",
        "Text",
        CATEGORY,
        "textbox",
        fields::ALL,
        "Types a text into the window in front",
        vec![
            fields::note(
                fields::text("text", "Text", "Hello"),
                "It is saved as plain text, so do not use it for passwords",
            ),
            fields::switch("enter", "Enter at the end", false),
            fields::text("name", "Name", ""),
        ],
    )
}

const MEDIA: [(&str, &str, &str); 8] = [
    ("play-pause", "Play or pause", "play-pause"),
    ("next", "Next", "skip-forward"),
    ("previous", "Previous", "skip-back"),
    ("stop", "Stop", "stop"),
    ("volume-up", "Louder", "speaker-high"),
    ("volume-down", "Quieter", "speaker-low"),
    ("mute", "Mute", "speaker-slash"),
    ("mute-microphone", "Mute the microphone", "microphone-slash"),
];

pub fn media_info() -> ActionInfo {
    let options = MEDIA.map(|(value, label, _)| (value, label));
    fields::action(
        "builtin/media",
        "Media key",
        CATEGORY,
        "play-pause",
        fields::ALL,
        "The media keys of a keyboard. The desktop decides which player gets them.",
        vec![fields::choice("key", "Key", &options)],
    )
}

#[derive(Default)]
pub struct Hotkey {
    keys: String,
    right: String,
    left: String,
    name: String,
}

impl Action for Hotkey {
    fn settings(&mut self, settings: &Value) {
        self.keys = text(settings, "keys", "").into();
        self.right = text(settings, "right", "").into();
        self.left = text(settings, "left", "").into();
        self.name = text(settings, "name", "").into();
    }

    fn press(&mut self, cx: &Context) {
        cx.keyboard.hold(cx.item, &self.keys);
    }

    fn release(&mut self, cx: &Context) {
        cx.keyboard.release(cx.item);
    }

    fn tap(&mut self, _long: bool, cx: &Context) {
        cx.keyboard.press(cx.item, &self.keys);
    }

    fn turn(&mut self, steps: i32, _pressed: bool, cx: &Context) {
        let keys = if steps > 0 { &self.right } else { &self.left };
        if keys.is_empty() {
            return;
        }
        // A fast turn must not press the keys for seconds after it.
        for _ in 0..steps.unsigned_abs().min(10) {
            cx.keyboard.press(cx.item, keys);
        }
    }

    fn draw(&mut self, pen: &mut Pen, _now: Now) {
        if !self.name.is_empty() || self.keys.is_empty() {
            pen.button("keyboard", TEXT, &self.name);
            return;
        }
        // Without a name the keys are the name, small enough to see all of them.
        let room = pen.width - 8.0;
        let letters = f32::min(15.0, room / measure(&self.keys, 1.0, false));
        let top = (pen.height - 72.0) / 2.0;
        let icon = area((pen.width - 48.0) / 2.0, top, 48.0, 48.0);
        pen.icon(icon, "keyboard", TEXT);
        let line = area(4.0, top + 52.0, room, 20.0);
        pen.text(line, &*self.keys, size(letters).center().color(MUTED));
    }

    fn needs_keyboard(&self) -> bool {
        true
    }
}

#[derive(Default)]
pub struct Text {
    text: String,
    name: String,
}

impl Action for Text {
    fn settings(&mut self, settings: &Value) {
        self.text = text(settings, "text", "").into();
        if switch(settings, "enter", false) {
            self.text.push('\n');
        }
        self.name = text(settings, "name", "").into();
    }

    fn press(&mut self, cx: &Context) {
        if self.text.is_empty() {
            cx.out.failed(cx.item, "No text is set");
        } else {
            cx.keyboard.text(cx.item, &self.text);
        }
    }

    fn draw(&mut self, pen: &mut Pen, _now: Now) {
        pen.button("textbox", TEXT, &self.name);
    }

    fn needs_keyboard(&self) -> bool {
        true
    }
}

#[derive(Default)]
pub struct Media {
    key: String,
}

impl Action for Media {
    fn settings(&mut self, settings: &Value) {
        self.key = text(settings, "key", "play-pause").into();
    }

    fn press(&mut self, cx: &Context) {
        cx.keyboard.media(cx.item, &self.key);
    }

    /// On a dial, volume keys change the volume and the others change the track.
    fn turn(&mut self, steps: i32, _pressed: bool, cx: &Context) {
        let (key, times) = match (self.key.as_str(), steps > 0) {
            ("volume-up" | "volume-down" | "mute", true) => ("volume-up", steps),
            ("volume-up" | "volume-down" | "mute", false) => ("volume-down", steps),
            (_, true) => ("next", 1),
            (_, false) => ("previous", 1),
        };
        for _ in 0..times.unsigned_abs().min(10) {
            cx.keyboard.media(cx.item, key);
        }
    }

    fn draw(&mut self, pen: &mut Pen, _now: Now) {
        let icon = MEDIA.iter().find(|(key, ..)| *key == self.key);
        pen.button(icon.map_or("play-pause", |(_, _, icon)| icon), TEXT, "");
    }

    fn needs_keyboard(&self) -> bool {
        true
    }
}
