// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Sounds for something that is over, such as a timer. They are made by `tools/make-alarms.py` and
//! are part of the program, and a file of the user can take their place.
//!
//! They go to the sound server over a connection of their own. No program is started, and the
//! server stops the sound when the connection ends, so nothing plays on after a crash.

mod decode;
pub(crate) mod play;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;
use usrdeck_core::action::{Field, FieldKind};

use crate::fields;
use crate::worker::{number, spawn, text};
use decode::Samples;

/// Nobody is there to stop it.
const LONGEST: Duration = Duration::from_secs(10 * 60);
/// No sound of usrdeck that plays once is longer.
const ONCE: Duration = Duration::from_secs(10);
/// Enough to hear what a sound is like.
const TRIAL: Duration = Duration::from_secs(5);
const VOLUME: u32 = 80;
/// Of the files that the user can choose.
const ENDINGS: [&str; 5] = ["ogg", "oga", "mp3", "flac", "wav"];

struct Sound {
    name: &'static str,
    label: &'static str,
    /// Until somebody stops it.
    loops: bool,
    file: &'static [u8],
}

macro_rules! sounds {
    ($($name:literal $label:literal $loops:literal),+ $(,)?) => {
        &[$(Sound {
            name: $name,
            label: $label,
            loops: $loops,
            file: include_bytes!(concat!("../../../assets/alarms/", $name, ".ogg")),
        }),+]
    };
}

/// From calm to urgent.
const SOUNDS: &[Sound] = sounds![
    "glow" "Glow" true,
    "waves" "Waves" true,
    "bowl" "Singing bowl" false,
    "chimes" "Wind chimes" false,
    "harp" "Harp" false,
    "kalimba" "Kalimba" false,
    "music-box" "Music box" false,
    "marimba" "Marimba" true,
    "droplets" "Droplets" true,
    "birds" "Birds" true,
    "glass" "Glass" false,
    "bell" "Bell" false,
    "gong" "Gong" false,
    "wood" "Wood blocks" true,
    "arcade" "Arcade" false,
    "beeps" "Beeps" true,
    "pulse" "Pulse" true,
    "clock" "Alarm clock" true,
    "buzzer" "Buzzer" false,
    "siren" "Siren" true,
];

/// The settings that `start` reads.
pub fn fields() -> Vec<Field> {
    let label = |sound: &Sound| match sound.loops {
        true => format!("{} (repeats)", sound.label),
        false => sound.label.into(),
    };
    let mut options = vec![(String::new(), "None".to_owned())];
    options.extend(
        SOUNDS
            .iter()
            .map(|sound| (sound.name.to_owned(), label(sound))),
    );
    let sound = fields::choice("sound", "Sound at the end", &options);
    let mut file = fields::text("sound_file", "Own sound", "");
    file.kind = FieldKind::File {
        extensions: ENDINGS.map(String::from).into(),
    };
    vec![
        fields::note(
            sound,
            "Those that repeat go on until you press, for up to 10 minutes",
        ),
        fields::advanced(fields::number(
            "sound_volume",
            "Volume of the sound",
            VOLUME,
            (1, 100, 1),
        )),
        fields::advanced(fields::note(
            file,
            "OGG, MP3, FLAC or WAV, played once in place of the sound above",
        )),
    ]
}

enum Source {
    Own(PathBuf),
    Known(&'static Sound),
}

impl Source {
    /// Ok(None): the user wants no sound.
    fn read(settings: &Value) -> Result<Option<Self>, String> {
        let file = text(settings, "sound_file", "").trim();
        if !file.is_empty() {
            return Ok(Some(Self::Own(home(file))));
        }
        let name = text(settings, "sound", "");
        if name.is_empty() {
            return Ok(None);
        }
        let sound = SOUNDS.iter().find(|sound| sound.name == name);
        let sound = sound.ok_or_else(|| format!("There is no sound {name}"))?;
        Ok(Some(Self::Known(sound)))
    }

    fn load(&self) -> Result<Samples, String> {
        match self {
            Self::Own(path) => decode::file(path),
            Self::Known(sound) => decode::bytes(sound.file),
        }
    }
}

fn home(path: &str) -> PathBuf {
    match (path.strip_prefix("~/"), std::env::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => Path::new(path).into(),
    }
}

/// Of one sound, between the one who holds it and the thread that plays it.
#[derive(Default)]
struct Flags {
    stopped: AtomicBool,
    over: AtomicBool,
}

/// A sound that plays until this is dropped. Both take no time, the rest happens on a thread.
pub struct Alarm(Arc<Flags>);

impl Alarm {
    pub fn stop(&self) {
        self.0.stopped.store(true, Ordering::Relaxed);
    }

    pub fn is_over(&self) -> bool {
        self.0.over.load(Ordering::Relaxed)
    }
}

impl Drop for Alarm {
    fn drop(&mut self) {
        self.stop();
    }
}

/// How something plays.
struct Plan {
    /// From 0 to 1.
    gain: f32,
    loops: bool,
    longest: Duration,
}

/// Plays what the settings name. None: the user wants no sound. `problem` gets a text for people
/// when there is nothing to hear.
pub fn start(settings: &Value, problem: impl Fn(String) + Send + 'static) -> Option<Alarm> {
    let end = End::new(move |result| {
        if let Err(message) = result {
            problem(message);
        }
    });
    start_for(settings, LONGEST, end)
}

/// How long it may be heard.
pub fn length(settings: &Value) -> Duration {
    match Source::read(settings) {
        Ok(Some(Source::Known(sound))) if sound.loops => LONGEST,
        Ok(Some(Source::Own(_))) => LONGEST,
        Ok(Some(Source::Known(_))) => ONCE,
        Ok(None) | Err(_) => Duration::ZERO,
    }
}

/// The same for a few seconds, for somebody who chooses a sound. `done` is called once, when the
/// sound is over or cannot be played.
pub fn try_out(
    settings: &Value,
    done: impl FnOnce(Result<(), String>) + Send + 'static,
) -> Option<Alarm> {
    start_for(settings, TRIAL, End::new(done))
}

fn start_for(settings: &Value, longest: Duration, end: End) -> Option<Alarm> {
    let source = match Source::read(settings) {
        Ok(Some(source)) => source,
        Ok(None) => {
            end.tell(Ok(()));
            return None;
        }
        Err(message) => {
            end.tell(Err(message));
            return None;
        }
    };
    let volume = number(settings, "sound_volume", VOLUME.into()).clamp(1.0, 100.0) as f32 / 100.0;
    let plan = Plan {
        // Half of the way sounds like about half as loud.
        gain: volume * volume,
        loops: matches!(&source, Source::Known(sound) if sound.loops),
        longest,
    };
    let flags = end.flags.clone();
    spawn("alarm", move || {
        let samples = source.load();
        let played = samples.and_then(|samples| play::play_alarm(&samples, &plan, &end.flags));
        end.tell(played);
    });
    Some(Alarm(flags))
}

type Done = Box<dyn FnOnce(Result<(), String>) + Send>;

/// Tells how it went when it is dropped. That also happens when a broken file makes the decoder
/// fail in a way that nobody expected, and when there is no thread.
struct End {
    flags: Arc<Flags>,
    result: Result<(), String>,
    done: Option<Done>,
}

impl End {
    fn new(done: impl FnOnce(Result<(), String>) + Send + 'static) -> Self {
        Self {
            flags: Arc::default(),
            result: Err("This sound cannot be played".into()),
            done: Some(Box::new(done)),
        }
    }

    fn tell(mut self, result: Result<(), String>) {
        self.result = result;
    }
}

impl Drop for End {
    fn drop(&mut self) {
        self.flags.over.store(true, Ordering::Relaxed);
        if let Some(done) = self.done.take() {
            done(std::mem::replace(&mut self.result, Ok(())));
        }
    }
}

#[cfg(test)]
#[path = "alarms/tests.rs"]
mod tests;
