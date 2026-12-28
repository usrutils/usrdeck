// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What pages and other plugins can do with OpenXLR. The names in what they send are looked up
//! first, so nothing else of a page gets into a command.

use serde_json::{Map, json};

use super::*;
use crate::Apis;
use usrdeck_core::soundboard::{APIS as SOUNDBOARD, CHANGED, STATE};

pub const APIS: Apis = &[
    (
        "state",
        "Channels, mixes, outputs and clips, or null when OpenXLR is not running",
    ),
    ("levels", "How loud channels and mixes are at the moment"),
    (
        "set_channel",
        "Changes volume or muted of the channel id, in one mix or in all",
    ),
    ("set_mix", "Changes volume or muted of the mix id"),
    (
        "set_output",
        "Changes volume, muted or devices of what you hear",
    ),
    ("play_clip", "Plays the clip with this id"),
    (
        "release_clip",
        "Lets go of a clip that plays only while it is held",
    ),
    ("stop_clips", "Stops all clips"),
    ("change", "Event: something has changed. It has the state"),
    // The same clips for the actions of the soundboard, see `core::soundboard`.
    SOUNDBOARD[0],
    SOUNDBOARD[1],
    SOUNDBOARD[2],
    SOUNDBOARD[3],
    SOUNDBOARD[4],
    SOUNDBOARD[5],
];

/// OpenXLR sends the levels this long after a question, so the next answer comes at once.
const LISTENS: Duration = Duration::from_secs(2);
const AWAY: &str = "OpenXLR is not running";

/// What a command belongs to.
pub(super) enum For {
    Item(String),
    /// The number of the question.
    Page(u64),
}

/// A question that needs answers from OpenXLR.
struct Open {
    /// Commands without an answer.
    left: usize,
    error: Option<String>,
}

#[derive(Default)]
pub(super) struct Pages {
    /// Somebody wants to hear about changes.
    pub(super) listened: bool,
    /// Questions from before the first state.
    waiting: Vec<(u64, String, Value)>,
    /// Questions for the next levels.
    levels: Vec<u64>,
    pub(super) levels_until: Option<Instant>,
    open: HashMap<u64, Open>,
    /// OpenXLR was away. Until then no question starts the program again.
    pub(super) pause: Option<Instant>,
    told: Option<Value>,
    /// The clips that were told: id, name, whether it is ready, and whether it plays.
    clips: Option<Vec<(String, String, bool, bool)>>,
}

/// 0.7, not 0.699999988079071.
fn short(level: f32) -> f64 {
    (f64::from(level) * 1000.0).round() / 1000.0
}

fn describe(state: &State) -> Value {
    let channels = state.channels.iter().map(|channel| {
        let sends = channel.sends.iter();
        let sends: Map<_, _> = sends
            .map(|(mix, level)| (mix.clone(), short(*level).into()))
            .collect();
        json!({
            "id": channel.id,
            "name": channel.name,
            "volume": short(channel.volume),
            "mixes": sends,
            "muted_in": channel.muted_in,
        })
    });
    let mixes = state.mixes.iter().map(|mix| {
        json!({
            "id": mix.id,
            "name": mix.name,
            "volume": short(mix.volume),
            "muted": mix.muted,
            "is_heard": mix.id == state.own_mix,
        })
    });
    let outputs = state
        .outputs
        .iter()
        .map(|(id, name)| json!({"id": id, "name": name, "is_on": state.chosen.contains(id)}));
    let clips = state.clips.iter().map(|clip| {
        json!({
            "id": clip.id,
            "name": clip.name,
            "is_ready": clip.ready,
            "is_playing": clip.plays,
        })
    });
    json!({
        "channels": channels.collect::<Vec<_>>(),
        "mixes": mixes.collect::<Vec<_>>(),
        "output": {
            "volume": short(state.output_volume),
            "muted": state.output_muted,
            "devices": outputs.collect::<Vec<_>>(),
        },
        "clips": clips.collect::<Vec<_>>(),
    })
}

fn describe_sounds(state: &State) -> Value {
    let clips = state.clips.iter().map(|clip| {
        json!({
            "id": clip.id,
            "name": clip.name,
            "is_ready": clip.ready,
            "is_playing": clip.plays,
        })
    });
    clips.collect()
}

fn describe_levels(levels: &Levels) -> Value {
    let part = |start: &str| -> Map<String, Value> {
        let own = levels.iter().filter_map(|(key, (left, right))| {
            let id = key.strip_prefix(start)?;
            Some((id.into(), json!([short(*left), short(*right)])))
        });
        own.collect()
    };
    json!({"channels": part("ch:"), "mixes": part("mix:")})
}

fn volume(with: &Value) -> Result<Option<f64>, String> {
    match &with["volume"] {
        Value::Null => Ok(None),
        value => match value.as_f64().filter(|level| (0.0..=1.0).contains(level)) {
            Some(level) => Ok(Some(level)),
            None => Err("volume is a number from 0 to 1".into()),
        },
    }
}

fn muted(with: &Value) -> Result<Option<bool>, String> {
    match &with["muted"] {
        Value::Null => Ok(None),
        value => match value.as_bool() {
            Some(muted) => Ok(Some(muted)),
            None => Err("muted is true or false".into()),
        },
    }
}

fn channel_commands(state: &State, with: &Value) -> Result<Vec<Value>, String> {
    let id = with["id"].as_str().ok_or("Name the id of a channel")?;
    let channel = state.channel(id);
    let id = &channel.ok_or("There is no such channel")?.id;
    let mix = match &with["mix"] {
        Value::Null => None,
        mix => {
            let mix = state.mixes.iter().find(|one| *mix == one.id.as_str());
            Some(&mix.ok_or("There is no such mix")?.id)
        }
    };
    let mut commands = Vec::new();
    if let Some(level) = volume(with)? {
        commands.push(match mix {
            Some(mix) => json!({"cmd": "setLevel", "channel": id, "mix": mix, "value": level}),
            None => json!({"cmd": "setChannelVolume", "channel": id, "value": level}),
        });
    }
    if let Some(muted) = muted(with)? {
        // Without a mix it is the one that the user hears. All of them could put a microphone
        // into a stream.
        let mix = mix.unwrap_or(&state.own_mix);
        commands.push(json!({"cmd": "setChannelMuted", "channel": id, "mix": mix, "value": muted}));
    }
    Ok(commands)
}

fn mix_commands(state: &State, with: &Value) -> Result<Vec<Value>, String> {
    let id = with["id"].as_str().ok_or("Name the id of a mix")?;
    let mix = state.mixes.iter().find(|mix| mix.id == id);
    let id = &mix.ok_or("There is no such mix")?.id;
    let level =
        volume(with)?.map(|level| json!({"cmd": "setMixVolume", "mix": id, "value": level}));
    let muted = muted(with)?.map(|muted| json!({"cmd": "setMixMuted", "mix": id, "value": muted}));
    Ok(level.into_iter().chain(muted).collect())
}

fn output_commands(state: &State, with: &Value) -> Result<Vec<Value>, String> {
    let mut commands = Vec::new();
    match &with["devices"] {
        Value::Null => {}
        Value::Array(list) if !list.is_empty() => {
            let mut devices: Vec<&str> = Vec::new();
            for wanted in list {
                let device = state.outputs.iter().find(|(id, _)| *wanted == id.as_str());
                let (id, _) = device.ok_or("There is no such device")?;
                if !devices.contains(&id.as_str()) {
                    devices.push(id);
                }
            }
            commands.push(match devices[..] {
                [device] => json!({"cmd": "setMonitorOutput", "device": device}),
                _ => json!({"cmd": "setMonitorOutputs", "devices": devices}),
            });
        }
        _ => return Err("devices is a list of ids, with at least one".into()),
    }
    if let Some(level) = volume(with)? {
        commands.push(json!({"cmd": "setOutputVolume", "value": level}));
    }
    // OpenXLR can only switch it to the other.
    if muted(with)?.is_some_and(|muted| muted != state.output_muted) {
        commands.push(json!({"cmd": "toggleMonitorMuted"}));
    }
    Ok(commands)
}

fn commands(state: &State, name: &str, with: &Value) -> Result<Vec<Value>, String> {
    let changes = |commands: Vec<Value>, keys: &[&str]| {
        let is_empty = commands.is_empty() && keys.iter().all(|key| with[*key].is_null());
        match is_empty {
            true => Err(format!("Name what to change: {}", keys.join(", "))),
            false => Ok(commands),
        }
    };
    let clip = |command: &str| {
        let clip = with.as_str().and_then(|id| state.clip(id));
        let clip = clip.ok_or("There is no such clip")?;
        Ok(vec![json!({"cmd": command, "clip": clip.id})])
    };
    match name {
        "set_channel" => changes(channel_commands(state, with)?, &["volume", "muted"]),
        "set_mix" => changes(mix_commands(state, with)?, &["volume", "muted"]),
        "set_output" => changes(
            output_commands(state, with)?,
            &["volume", "muted", "devices"],
        ),
        "play_sound" | "release_sound" => {
            let clip = with["id"].as_str().and_then(|id| state.clip(id));
            let clip = clip.ok_or("There is no such clip")?;
            Ok(match name {
                "play_sound" => vec![json!({"cmd": "playClip", "clip": clip.id})],
                // For all others, it is only the end of a press.
                _ if clip.holds => vec![json!({"cmd": "releaseClip", "clip": clip.id})],
                _ => Vec::new(),
            })
        }
        "stop_sounds" => Ok(vec![json!({"cmd": "stopClips"})]),
        "stop_sound" => Err("OpenXLR can only stop all clips".into()),
        "sound_volume" => Err("OpenXLR has no volume for all clips together".into()),
        "play_clip" => clip("playClip"),
        "release_clip" => clip("releaseClip"),
        "stop_clips" => Ok(vec![json!({"cmd": "stopClips"})]),
        _ => Err(format!("OpenXLR does not offer {name}")),
    }
}

impl Engine {
    /// Something is shown, or somebody listens.
    pub(super) fn is_used(&self) -> bool {
        self.pages.listened || !self.items.is_empty()
    }

    pub(super) fn rest(&mut self, now: Instant) {
        if !self.is_used() {
            self.retry = None;
            self.linger = self.link.is_some().then(|| now + LINGER);
        }
    }

    pub(super) fn listened(&mut self, is_on: bool, now: Instant) {
        self.pages.listened = is_on;
        self.pages.told = None;
        self.pages.clips = None;
        if !is_on {
            self.rest(now);
            return;
        }
        self.linger = None;
        if self.link.is_none() && self.retry.is_none() {
            self.connect(now);
        }
        self.tell_pages();
    }

    pub(super) fn asked(&mut self, id: u64, name: String, with: Value, now: Instant) {
        let is_paused = self.pages.pause.is_some_and(|pause| now < pause);
        if self.link.is_none() && self.retry.is_none() && !is_paused {
            self.connect(now);
        }
        self.rest(now);
        if self.state.is_some() || self.link.is_none() {
            self.serve(id, &name, &with, now);
        } else {
            self.pages.waiting.push((id, name, with));
        }
    }

    pub(super) fn serve_waiting(&mut self, now: Instant) {
        for (id, name, with) in std::mem::take(&mut self.pages.waiting) {
            self.serve(id, &name, &with, now);
        }
    }

    fn serve(&mut self, id: u64, name: &str, with: &Value, now: Instant) {
        let (Some(state), Some(link)) = (&mut self.state, &mut self.link) else {
            let problem = self.problem.as_deref().unwrap_or(AWAY);
            self.out.answer(
                id,
                match name {
                    "state" => Ok(Value::Null),
                    _ => Err(problem.into()),
                },
            );
            return;
        };
        match name {
            "state" => {
                self.out.answer(id, Ok(describe(state)));
                return;
            }
            "sounds" => {
                self.out.answer(id, Ok(describe_sounds(state)));
                return;
            }
            "levels" => {
                self.pages.levels.push(id);
                self.pages.levels_until = Some(now + LISTENS);
                self.listen();
                return;
            }
            _ => {}
        }
        let commands = match commands(state, name, with) {
            Ok(commands) if commands.is_empty() => {
                self.out.answer(id, Ok(Value::Null));
                return;
            }
            Ok(commands) => commands,
            Err(problem) => {
                self.out.answer(id, Err(problem));
                return;
            }
        };
        let mut open = Open {
            left: 0,
            error: None,
        };
        for command in commands {
            // The next question may come before the next state, and must not switch it back.
            if command["cmd"] == "toggleMonitorMuted" {
                state.output_muted = !state.output_muted;
            }
            match link.send(command) {
                Ok(number) => {
                    self.asked.insert(number, For::Page(id));
                    open.left += 1;
                }
                Err(problem) => open.error = Some(problem),
            }
        }
        self.pages.open.insert(id, open);
        self.close(id);
    }

    /// Answers when nothing is missing any more.
    fn close(&mut self, id: u64) {
        if self.pages.open.get(&id).is_some_and(|open| open.left == 0)
            && let Some(open) = self.pages.open.remove(&id)
        {
            let result = open.error.map_or(Ok(Value::Null), Err);
            self.out.answer(id, result);
        }
    }

    pub(super) fn page_result(&mut self, id: u64, error: Option<String>) {
        if let Some(open) = self.pages.open.get_mut(&id) {
            open.left = open.left.saturating_sub(1);
            open.error = open.error.take().or(error);
        }
        self.close(id);
    }

    pub(super) fn send_levels(&mut self) {
        for id in std::mem::take(&mut self.pages.levels) {
            self.out.answer(id, Ok(describe_levels(&self.levels)));
        }
    }

    /// Nobody has asked for levels for a while, or none came.
    pub(super) fn end_levels(&mut self) {
        self.pages.levels_until = None;
        for id in std::mem::take(&mut self.pages.levels) {
            self.out.answer(id, Err("OpenXLR tells no levels".into()));
        }
        self.listen();
    }

    /// The connection has ended, so no answers come any more.
    pub(super) fn let_pages_go(&mut self, now: Instant) {
        self.pages.levels_until = None;
        let problem = self.problem.as_deref().unwrap_or(AWAY);
        let open = std::mem::take(&mut self.pages.open).into_keys();
        for id in open.chain(std::mem::take(&mut self.pages.levels)) {
            self.out.answer(id, Err(problem.into()));
        }
        self.serve_waiting(now);
        self.tell_pages();
    }

    fn tell_clips(&mut self) {
        let clips = self.state.as_ref().map(|state| {
            let clips = state.clips.iter();
            let clip =
                clips.map(|clip| (clip.id.clone(), clip.name.clone(), clip.ready, clip.plays));
            clip.collect::<Vec<_>>()
        });
        let old = std::mem::replace(&mut self.pages.clips, clips.clone());
        let (Some(old), Some(new)) = (&old, &clips) else {
            if old != clips {
                self.out.emit(CHANGED, Value::Null);
            }
            return;
        };
        let is_same = old.len() == new.len()
            && old
                .iter()
                .zip(new)
                .all(|(old, new)| (&old.0, &old.1, old.2) == (&new.0, &new.1, new.2));
        if !is_same {
            self.out.emit(CHANGED, Value::Null);
            return;
        }
        for (_, (id, _, _, plays)) in old.iter().zip(new).filter(|(old, new)| old.3 != new.3) {
            let state = json!({"id": id, "is_playing": plays});
            self.out.emit(STATE, state);
        }
    }

    pub(super) fn tell_pages(&mut self) {
        // Before the first state there is nothing to tell.
        if !self.pages.listened || self.state.is_none() && self.link.is_some() {
            return;
        }
        self.tell_clips();
        let state = self.state.as_ref().map_or(Value::Null, describe);
        if self.pages.told.as_ref() != Some(&state) {
            self.out.emit("change", state.clone());
            self.pages.told = Some(state);
        }
    }
}

#[cfg(test)]
#[path = "page_tests.rs"]
mod tests;
