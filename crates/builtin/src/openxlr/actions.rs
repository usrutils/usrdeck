// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What each action shows, and the commands that it sends.

use std::collections::HashMap;

use serde_json::{Value, json};
use usrdeck_core::action::{ActionInfo, Field, Place};

use super::Lists;
use super::link::Levels;
use super::state::{Gain, State};
use crate::builtin::volume::{PRESSES, level_fields, stepped};
use crate::dress::{self, Level};
use crate::fields;
use crate::known::Known;
use crate::pen::{ACCENT, FAINT, MUTED, Pen, TEXT, area, measure, size};
use crate::worker::{number, switch, text};

/// The most that OpenXLR allows for its outputs.
const LOUDEST: f32 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    Down,
    Up,
    Turn(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Channel,
    Mix,
    Gain,
    Output,
    OutputVolume,
    Clip,
}

/// What to send, and the value that is shown until OpenXLR confirms it.
#[derive(Default)]
pub struct Todo {
    pub commands: Vec<Value>,
    pub value: Option<f32>,
}

fn send(command: Value) -> Result<Todo, String> {
    Ok(Todo {
        commands: vec![command],
        value: None,
    })
}

/// Numbers of f32 look like 0.6000000238 in JSON.
fn neat(value: f32) -> f64 {
    (f64::from(value) * 1000.0).round() / 1000.0
}

pub fn infos(lists: &Lists) -> Vec<ActionInfo> {
    const CATEGORY: &str = "OpenXLR";
    let action = |id: &str, name, icon, places: &[Place], note, settings| {
        fields::action(
            &format!("openxlr/{id}"),
            name,
            CATEGORY,
            icon,
            places,
            note,
            settings,
        )
    };
    let choose = |key, label, known: &Known, first: &[(&str, &str)]| -> Field {
        fields::choice(key, label, &known.options(first))
    };
    // OpenXLR has volumes above 100 %.
    let level = || {
        let mut fields = level_fields(&PRESSES);
        fields.push(dress::warn_field());
        fields
    };
    let meter = || fields::switch("meter", "Show how loud it is", true);

    let mut channel = vec![
        choose("channel", "Channel", &lists.channels, &[]),
        choose(
            "mix",
            "Volume in",
            &lists.mixes,
            &[("", "All mixes together")],
        ),
        fields::note(
            choose(
                "mute",
                "Mute in",
                &lists.mixes,
                &[("", "The mix that you hear"), ("all", "All mixes")],
            ),
            "All mixes: the second press brings back those that were not muted before",
        ),
    ];
    channel.extend(level());
    channel.push(meter());
    let mut mix = vec![choose("mix", "Mix", &lists.mixes, &[])];
    mix.extend(level());
    mix.push(meter());
    let mut gain = vec![choose("input", "Input", &lists.inputs, &[])];
    gain.extend(level_fields(&PRESSES));
    gain.retain(|field| field.key != "step");
    let step = fields::number("step", "Step in dB", 1, (1, 10, 1));
    gain.push(fields::advanced(step));
    vec![
        action(
            "channel",
            "Channel",
            "sliders",
            fields::ALL,
            "Volume and mute of a channel",
            channel,
        ),
        action(
            "mix",
            "Mix",
            "sliders-horizontal",
            fields::ALL,
            "Volume and mute of a mix",
            mix,
        ),
        action(
            "gain",
            "Microphone gain",
            "microphone",
            fields::ALL,
            "Turn for the gain, press to mute the microphone",
            gain,
        ),
        action(
            "output",
            "Output",
            "headphones",
            fields::ALL,
            "Chooses the device that plays your mix. A dial goes through all of them.",
            vec![
                choose("device", "Device", &lists.outputs, &[("", "The next one")]),
                fields::note(
                    fields::switch("also", "Keep the others", false),
                    "Adds or removes this device and leaves the others on",
                ),
                dress::long_field(),
            ],
        ),
        action(
            "output-volume",
            "Output volume",
            "speaker-high",
            fields::ALL,
            "Volume and pause of the devices that play your mix",
            level(),
        ),
        action(
            "clip",
            "Soundboard",
            "speaker-high",
            fields::ALL,
            "Plays a clip, the way it is set in OpenXLR",
            vec![
                choose("clip", "Clip", &lists.clips, &[("", "Stop all clips")]),
                dress::long_field(),
            ],
        ),
    ]
}

/// The chosen one, or the first while nothing is chosen.
fn chosen<'a, T>(list: &'a [T], id: &str, of: impl Fn(&T) -> &str) -> Option<&'a T> {
    if id.is_empty() {
        list.first()
    } else {
        list.iter().find(|one| of(one) == id)
    }
}

/// An input of the interface with the names of its controls, or a source with its channel.
enum Input<'a> {
    Unit(Gain, &'static str, &'static str),
    Source(Gain, &'a str),
}

impl Input<'_> {
    fn gain(&self) -> Gain {
        match self {
            Self::Unit(gain, ..) | Self::Source(gain, _) => *gain,
        }
    }
}

fn input<'a>(state: &'a State, id: &str) -> Option<Input<'a>> {
    let unit = |place: usize, gain, mute| {
        let input = state.inputs.get(place)?;
        Some(Input::Unit(*input, gain, mute))
    };
    match id {
        "" | "1" => unit(0, "gain", "mute"),
        "2" => unit(1, "gain2", "mute2"),
        id => {
            let channel = state.channel(id)?;
            Some(Input::Source(channel.gain?, &channel.id))
        }
    }
}

impl Kind {
    pub fn from_id(action: &str) -> Option<Self> {
        Some(match action.strip_prefix("openxlr/")? {
            "channel" => Self::Channel,
            "mix" => Self::Mix,
            "gain" => Self::Gain,
            "output" => Self::Output,
            "output-volume" => Self::OutputVolume,
            "clip" => Self::Clip,
            _ => return None,
        })
    }

    pub fn has_meter(self, settings: &Value) -> bool {
        matches!(self, Self::Channel | Self::Mix) && switch(settings, "meter", true)
    }

    /// `wanted` is the last value that OpenXLR has not confirmed yet.
    pub fn act(
        self,
        settings: &Value,
        press: Press,
        state: &State,
        wanted: Option<f32>,
        silenced: &mut HashMap<String, Vec<String>>,
    ) -> Result<Todo, String> {
        let get = |key: &str| text(settings, key, "");
        // How many steps up or down, or None for the main thing that a press does.
        let steps = match (press, get("press")) {
            (Press::Up, _) if self != Self::Clip => return Ok(Todo::default()),
            (Press::Turn(steps), _) => Some(steps),
            (_, "up") => Some(1),
            (_, "down") => Some(-1),
            _ => None,
        };
        let step = number(settings, "step", 5.0).clamp(1.0, 25.0) as f32 / 100.0;
        let to = |real: f32, steps, most| stepped(wanted.unwrap_or(real), steps, step, most);
        let change = |mut command: Value, value: f32| {
            command["value"] = json!(neat(value));
            Ok(Todo {
                commands: vec![command],
                value: Some(value),
            })
        };
        match self {
            Self::Channel => {
                let channel = chosen(&state.channels, get("channel"), |one| &one.id);
                let channel = channel.ok_or("This channel does not exist any more")?;
                let Some(steps) = steps else {
                    return mute_channel(channel, get("mute"), state, silenced);
                };
                match get("mix") {
                    "" => {
                        let value = to(channel.volume, steps, 1.0);
                        change(
                            json!({"cmd": "setChannelVolume", "channel": channel.id}),
                            value,
                        )
                    }
                    mix => {
                        let send = channel.sends.iter().find(|(id, _)| id == mix);
                        let (_, real) = send.ok_or("This mix does not exist any more")?;
                        let command = json!({"cmd": "setLevel", "channel": channel.id, "mix": mix});
                        change(command, to(*real, steps, 1.0))
                    }
                }
            }
            Self::Mix => {
                let mix = chosen(&state.mixes, get("mix"), |one| &one.id);
                let mix = mix.ok_or("This mix does not exist any more")?;
                match steps {
                    Some(steps) => {
                        let value = to(mix.volume, steps, 1.0);
                        change(json!({"cmd": "setMixVolume", "mix": mix.id}), value)
                    }
                    None => send(json!({"cmd": "setMixMuted", "mix": mix.id, "value": !mix.muted})),
                }
            }
            Self::Gain => {
                let input = input(state, get("input")).ok_or("This microphone is not connected")?;
                let gain = input.gain();
                let Some(steps) = steps else {
                    return send(match input {
                        Input::Unit(_, _, mute) => {
                            json!({"cmd": "set", "control": mute, "value": !gain.muted})
                        }
                        Input::Source(_, channel) => {
                            json!({"cmd": "toggleCaptureMuted", "channel": channel})
                        }
                    });
                };
                let step = number(settings, "step", 1.0).clamp(1.0, 10.0) as f32;
                let value = wanted.unwrap_or(gain.now) + steps as f32 * step;
                let value = value.clamp(gain.least, gain.most);
                match input {
                    // The interface takes whole numbers.
                    Input::Unit(_, control, _) => Ok(Todo {
                        commands: vec![
                            json!({"cmd": "set", "control": control, "value": value.round() as i64}),
                        ],
                        value: Some(value.round()),
                    }),
                    Input::Source(_, channel) => {
                        change(json!({"cmd": "setCaptureGain", "channel": channel}), value)
                    }
                }
            }
            Self::Output => {
                let steps = match press {
                    Press::Turn(steps) => steps.signum(),
                    _ => 1,
                };
                let device = match get("device") {
                    id if !id.is_empty() && !matches!(press, Press::Turn(_)) => id,
                    _ => next_output(state, steps).ok_or("There is no other device")?,
                };
                if get("device").is_empty()
                    || matches!(press, Press::Turn(_))
                    || !switch(settings, "also", false)
                {
                    return send(json!({"cmd": "setMonitorOutput", "device": device}));
                }
                // Devices that are away stay in the list, as OpenXLR asks for.
                let mut devices = state.chosen.clone();
                if devices.iter().any(|one| one == device) {
                    devices.retain(|one| one != device);
                } else {
                    devices.push(device.into());
                }
                send(json!({"cmd": "setMonitorOutputs", "devices": devices}))
            }
            Self::OutputVolume => match steps {
                Some(steps) => {
                    let value = to(state.output_volume, steps, 1.0);
                    change(json!({"cmd": "setOutputVolume"}), value)
                }
                None => send(json!({"cmd": "toggleMonitorMuted"})),
            },
            Self::Clip => {
                let id = get("clip");
                if id.is_empty() {
                    return match press {
                        Press::Down => send(json!({"cmd": "stopClips"})),
                        _ => Ok(Todo::default()),
                    };
                }
                let clip = state.clip(id).ok_or("This clip does not exist any more")?;
                match press {
                    Press::Down => send(json!({"cmd": "playClip", "clip": clip.id})),
                    Press::Up if clip.holds => send(json!({"cmd": "releaseClip", "clip": clip.id})),
                    _ => Ok(Todo::default()),
                }
            }
        }
    }

    pub fn draw(
        self,
        pen: &mut Pen,
        settings: &Value,
        state: Option<&State>,
        wanted: Option<f32>,
        levels: &Levels,
        lists: &Lists,
    ) {
        let get = |key: &str| text(settings, key, "");
        // The name is known from before when OpenXLR is away.
        let known = |known: &Known, id: &str| {
            let list = chosen(&known.list, id, |(id, _)| id);
            list.map_or(id.to_string(), |(_, name)| name.clone())
        };
        let percent = |part: f32| format!("{:.0}%", part * 100.0);
        let meter = |key: String| {
            let level = levels.get(&key).copied().unwrap_or_default();
            self.has_meter(settings).then_some(level)
        };
        let missing = |pen: &mut Pen, icon, name: String| {
            pen.level(&Level {
                icon,
                name: &name,
                value: "-",
                off: true,
                ..Level::default()
            });
        };
        match self {
            Self::Channel => {
                let id = get("channel");
                let channel = state.and_then(|state| {
                    let channel = chosen(&state.channels, id, |one| &one.id)?;
                    Some((state, channel))
                });
                let Some((state, channel)) = channel else {
                    missing(pen, "sliders", known(&lists.channels, id));
                    return;
                };
                let send = channel.sends.iter().find(|(mix, _)| mix == get("mix"));
                let volume = send.map_or(channel.volume, |(_, volume)| *volume);
                let volume = wanted.unwrap_or(volume);
                let off = match get("mute") {
                    "all" => heard_in(channel, state).next().is_none(),
                    "" => channel.muted_in.contains(&state.own_mix),
                    mix => channel.muted_in.iter().any(|one| one == mix),
                };
                pen.level(&Level {
                    icon: channel.icon,
                    name: &channel.name,
                    value: &percent(volume),
                    part: volume,
                    off,
                    meter: meter(format!("ch:{}", channel.id)),
                    volume: Some((volume, LOUDEST)),
                    ..Level::default()
                });
            }
            Self::Mix => {
                let id = get("mix");
                let mix = state.and_then(|state| chosen(&state.mixes, id, |one| &one.id));
                let Some(mix) = mix else {
                    missing(pen, "sliders-horizontal", known(&lists.mixes, id));
                    return;
                };
                let volume = wanted.unwrap_or(mix.volume);
                pen.level(&Level {
                    icon: mix.icon,
                    name: &mix.name,
                    value: &percent(volume),
                    part: volume,
                    off: mix.muted,
                    meter: meter(format!("mix:{}", mix.id)),
                    volume: Some((volume, LOUDEST)),
                    ..Level::default()
                });
            }
            Self::Gain => {
                let id = get("input");
                let name = known(&lists.inputs, id);
                let input = state.and_then(|state| input(state, id));
                let Some(gain) = input.map(|input| input.gain()) else {
                    missing(pen, "microphone-slash", name);
                    return;
                };
                let now = wanted.unwrap_or(gain.now);
                // The interface is the usual one, so its long name says nothing new.
                let name = if matches!(id, "" | "1" | "2") {
                    "Mic"
                } else {
                    &name
                };
                pen.level(&Level {
                    icon: if gain.muted {
                        "microphone-slash"
                    } else {
                        "microphone"
                    },
                    name,
                    value: &format!("{now:.0}"),
                    unit: "dB",
                    part: (now - gain.least) / (gain.most - gain.least).max(1.0),
                    off: gain.muted,
                    ..Level::default()
                });
            }
            Self::OutputVolume => {
                let Some(state) = state else {
                    missing(pen, "headphones", "Output".into());
                    return;
                };
                let volume = wanted.unwrap_or(state.output_volume);
                pen.level(&Level {
                    icon: "headphones",
                    name: "Output",
                    value: &percent(volume),
                    part: volume,
                    off: state.output_muted,
                    volume: Some((volume, LOUDEST)),
                    ..Level::default()
                });
            }
            Self::Output => {
                let current = state.and_then(|state| state.chosen.first());
                let id = match get("device") {
                    "" => current.map_or("", String::as_str),
                    id => id,
                };
                let on = state.is_some_and(|state| state.chosen.iter().any(|one| one == id));
                let name = if id.is_empty() {
                    "No output".into()
                } else {
                    known(&lists.outputs, id)
                };
                wide_button(
                    pen,
                    "headphones",
                    if on { ACCENT } else { FAINT },
                    &name,
                    on,
                );
            }
            Self::Clip => {
                let id = get("clip");
                if id.is_empty() {
                    let color = if state.is_some() { TEXT } else { FAINT };
                    wide_button(pen, "stop", color, "Stop", false);
                    return;
                }
                let clip = state.and_then(|state| state.clip(id));
                let plays = clip.is_some_and(|clip| clip.plays);
                let color = match clip {
                    Some(clip) if clip.plays => ACCENT,
                    Some(clip) if clip.ready => TEXT,
                    _ => FAINT,
                };
                let name = known(&lists.clips, id);
                wide_button(pen, "speaker-high", color, &name, plays);
            }
        }
    }
}

/// The mixes where a channel is not muted.
fn heard_in<'a>(
    channel: &'a super::state::Channel,
    state: &'a State,
) -> impl Iterator<Item = &'a str> {
    let mixes = state.mixes.iter().map(|mix| mix.id.as_str());
    mixes.filter(|mix| !channel.muted_in.iter().any(|muted| muted == mix))
}

fn mute_channel(
    channel: &super::state::Channel,
    wanted: &str,
    state: &State,
    silenced: &mut HashMap<String, Vec<String>>,
) -> Result<Todo, String> {
    let set = |mix: &str, value: bool| json!({"cmd": "setChannelMuted", "channel": channel.id, "mix": mix, "value": value});
    let mix = match wanted {
        "" => state.own_mix.as_str(),
        "all" => {
            let heard: Vec<String> = heard_in(channel, state).map(Into::into).collect();
            if !heard.is_empty() {
                let commands = heard.iter().map(|mix| set(mix, true)).collect();
                silenced.insert(channel.id.clone(), heard);
                return Ok(Todo {
                    commands,
                    value: None,
                });
            }
            // Opening every mix could send a microphone to a stream, so only those from before.
            let before = silenced.remove(&channel.id).ok_or(
                "It was muted by something else. Unmute it in OpenXLR, in the mixes that you want.",
            )?;
            let commands = before.iter().map(|mix| set(mix, false)).collect();
            return Ok(Todo {
                commands,
                value: None,
            });
        }
        mix => mix,
    };
    let muted = channel.muted_in.iter().any(|one| one == mix);
    send(set(mix, !muted))
}

/// The device after the first one that plays now.
fn next_output(state: &State, step: i32) -> Option<&str> {
    let count = state.outputs.len();
    let now = state.chosen.first();
    let place = state.outputs.iter().position(|(id, _)| Some(id) == now);
    let next = match place {
        Some(place) => (place as i32 + step).rem_euclid(count as i32) as usize,
        None => 0,
    };
    let (id, _) = state.outputs.get(next)?;
    (Some(id) != now).then_some(id)
}

/// Like a key, but with the name next to the icon where there is room for it.
fn wide_button(pen: &mut Pen, icon: &str, color: &str, name: &str, on: bool) {
    if pen.height >= 110.0 || pen.width < 150.0 {
        pen.button(icon, color, name);
        return;
    }
    let side = if pen.width < 300.0 { 32.0 } else { 44.0 };
    let gap = if pen.width < 300.0 { 10.0 } else { 16.0 };
    let largest = if pen.width < 300.0 { 17.0 } else { 24.0 };
    let room = pen.width - 28.0 - side - gap;
    let own = pen.dress.title.clone();
    let name = own.as_deref().unwrap_or(name);
    let letters = (room / measure(name, 1.0, true).max(0.1)).clamp(13.0, largest);
    let words = measure(name, letters, true).min(room);
    let left = (pen.width - side - gap - words) / 2.0;
    pen.symbol(area(left, (100.0 - side) / 2.0, side, side), icon, color);
    let line = area(
        left + side + gap,
        32.0,
        room.min(pen.width - left - side - gap),
        36.0,
    );
    let style = size(letters).bold().color(if on { TEXT } else { MUTED });
    pen.name(line, name, style);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::openxlr::state::tests::example;
    use crate::pen::tests::{check, save};

    #[test]
    fn every_action_fits_everywhere() {
        let state = State::read(&example());
        let mut lists = Lists::empty();
        lists.update(&state);
        for info in infos(&lists) {
            assert!(
                usrdeck_render::icon_svg(&info.icon).is_some(),
                "{}",
                info.icon
            );
            let kind = Kind::from_id(&info.id).unwrap();
            for (width, height) in [(120, 120), (100, 100), (200, 100), (400, 100), (800, 100)] {
                for state in [None, Some(&state)] {
                    let mut pen = Pen::new(width, height);
                    let settings = json!({"clip": "horn"});
                    kind.draw(&mut pen, &settings, state, None, &Levels::new(), &lists);
                    let drawing = pen.finish();
                    check(&drawing, width, height);
                    if state.is_some() {
                        let name = info.id.replace('/', "-");
                        save(&drawing, &name, width, height);
                    }
                }
            }
        }
    }
}
