// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What an item of the soundboard is set to.

use std::path::PathBuf;

use serde_json::Value;

use crate::worker::{number, switch, text};

/// What somebody chose for one sound of usrdeck itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Play {
    pub file: PathBuf,
    /// In seconds.
    pub start: f64,
    pub end: Option<f64>,
    pub fade_in: f64,
    pub fade_out: f64,
    pub loops: bool,
    /// Empty: the usual one.
    pub output: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// From the start.
    Again,
    Stop,
    /// Once more, over the one that plays.
    OnTop,
    /// Only while the key is held.
    Hold,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Silences {
    Nothing,
    Group(String),
    All,
}

/// Seconds, also written as `1:30`.
pub fn seconds(settings: &Value, key: &str) -> f64 {
    let typed = text(settings, key, "").trim();
    let seconds = match typed.rsplit_once(':') {
        Some((minutes, seconds)) => {
            let minutes: Option<f64> = minutes.trim().parse().ok();
            let seconds: Option<f64> = seconds.trim().parse().ok();
            minutes.zip(seconds).map(|(one, two)| one * 60.0 + two)
        }
        None => Some(number(settings, key, 0.0)),
    };
    let seconds = seconds.filter(|seconds| seconds.is_finite());
    seconds.unwrap_or(0.0).clamp(0.0, 1_000_000.0)
}

/// `~/Music` is in the home folder.
pub fn path(typed: &str) -> PathBuf {
    crate::builtin::run::home(typed)
}

impl Play {
    /// None: there is no file yet.
    pub fn read(settings: &Value) -> Option<Self> {
        let file = text(settings, "file", "").trim();
        if file.is_empty() {
            return None;
        }
        Some(Self {
            file: path(file),
            start: seconds(settings, "start"),
            end: Some(seconds(settings, "end")).filter(|end| *end > 0.0),
            fade_in: seconds(settings, "fade_in"),
            fade_out: seconds(settings, "fade_out"),
            loops: switch(settings, "loop", false),
            output: text(settings, "output", "").into(),
        })
    }
}

/// In percent.
pub fn volume(settings: &Value) -> f64 {
    number(settings, "volume", 100.0).clamp(0.0, 100.0)
}

/// Half of the way sounds like about half as loud. `boost` evens out files that are more or less
/// loud, in dB.
pub fn gain(settings: &Value, master: f64) -> f32 {
    let volume = volume(settings) / 100.0 * master.clamp(0.0, 1.0);
    let boost = number(settings, "boost", 0.0).clamp(-30.0, 30.0);
    (volume * volume * 10f64.powf(boost / 20.0)) as f32
}

pub fn press(settings: &Value) -> Press {
    match text(settings, "press", "again") {
        "stop" => Press::Stop,
        "on-top" => Press::OnTop,
        "hold" => Press::Hold,
        _ => Press::Again,
    }
}

pub fn group(settings: &Value) -> &str {
    text(settings, "group", "").trim()
}

pub fn silences(settings: &Value) -> Silences {
    match text(settings, "silences", "nothing") {
        "all" => Silences::All,
        "group" => Silences::Group(group(settings).into()),
        _ => Silences::Nothing,
    }
}

/// Which soundboard: empty is the one of usrdeck, otherwise the id of a plugin.
pub fn board(settings: &Value) -> &str {
    text(settings, "board", "")
}

/// The key of the setting with a sound of that soundboard.
pub fn sound_key(board: &str) -> String {
    format!("sound_{board}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn times_can_have_minutes() {
        let settings = json!({"a": "1:30", "b": 2.5, "c": "3.25", "d": "x:1", "e": -4});
        let read = |key| seconds(&settings, key);
        assert_eq!((read("a"), read("b"), read("c")), (90.0, 2.5, 3.25));
        assert_eq!((read("d"), read("e"), read("f")), (0.0, 0.0, 0.0));
    }

    #[test]
    fn volumes_multiply() {
        assert_eq!(gain(&json!({}), 1.0), 1.0);
        assert_eq!(gain(&json!({"volume": 50}), 1.0), 0.25);
        assert_eq!(gain(&json!({"volume": 50}), 0.5), 0.0625);
        let boosted = gain(&json!({"boost": 6.0206}), 1.0);
        assert!((boosted - 2.0).abs() < 0.001);
    }
}
