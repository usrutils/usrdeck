// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The parts of OpenXLR's state that the actions need. Anything may be missing, because
//! versions and devices differ.

use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Channel {
    pub id: String,
    pub name: String,
    pub icon: &'static str,
    pub volume: f32,
    /// How much of it goes into each mix.
    pub sends: Vec<(String, f32)>,
    pub muted_in: Vec<String>,
    /// For microphones that belong to no interface of OpenXLR.
    pub gain: Option<Gain>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mix {
    pub id: String,
    pub name: String,
    pub icon: &'static str,
    pub volume: f32,
    pub muted: bool,
}

/// In dB.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Gain {
    pub now: f32,
    pub least: f32,
    pub most: f32,
    pub muted: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clip {
    pub id: String,
    pub name: String,
    pub ready: bool,
    pub plays: bool,
    /// Plays only as long as the key is down.
    pub holds: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub channels: Vec<Channel>,
    pub mixes: Vec<Mix>,
    /// The mix that one hears.
    pub own_mix: String,
    /// The inputs of the interface, one or two.
    pub inputs: Vec<Gain>,
    /// Names and labels of devices that can play the mix.
    pub outputs: Vec<(String, String)>,
    /// Those that play it now.
    pub chosen: Vec<String>,
    pub output_volume: f32,
    pub output_muted: bool,
    pub clips: Vec<Clip>,
}

fn words(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_string()
}

fn real(value: &Value, key: &str) -> Option<f32> {
    value[key].as_f64().map(|number| number as f32)
}

fn yes(value: &Value, key: &str) -> bool {
    value[key].as_bool().unwrap_or(false)
}

fn list<T>(value: &Value, read: impl Fn(&Value) -> T) -> Vec<T> {
    value.as_array().into_iter().flatten().map(read).collect()
}

fn names(value: &Value) -> Vec<String> {
    let names = list(value, |name| name.as_str().unwrap_or_default().to_string());
    names.into_iter().filter(|name| !name.is_empty()).collect()
}

fn icon(value: &Value, usual: &'static str) -> &'static str {
    let look = &value["appearance"];
    let chosen = look["icon"].as_str().filter(|icon| !icon.is_empty());
    match chosen.or(look["defaultIcon"].as_str()).unwrap_or_default() {
        "mic" | "microphone" => "microphone",
        "jack" => "plugs",
        "game" => "game-controller",
        "music" => "music-notes",
        "browser" => "globe",
        "cog" => "gear",
        "chat" => "chat-circle",
        "burst" => "lightning",
        "apps" => "squares-four",
        "headset" => "headset",
        "broadcast" => "broadcast",
        "people" => "users",
        "podcast" => "microphone-stage",
        _ => usual,
    }
}

impl State {
    pub fn read(message: &Value) -> Self {
        let mixer = &message["mixer"];
        let mixes = list(&mixer["mixes"], |mix| Mix {
            id: words(mix, "id"),
            name: words(mix, "name"),
            icon: icon(mix, "sliders"),
            volume: real(mix, "volume").unwrap_or(0.0),
            muted: yes(mix, "muted"),
        });
        let channels = list(&mixer["channels"], |channel| {
            let sends = channel["levels"].as_object().into_iter().flatten();
            let gain = &channel["captureGain"];
            Channel {
                id: words(channel, "id"),
                name: words(channel, "name"),
                icon: icon(channel, "speaker-high"),
                // Older versions have no volume for the whole channel.
                volume: real(channel, "volume").unwrap_or(1.0),
                sends: sends
                    .filter_map(|(mix, level)| Some((mix.clone(), level.as_f64()? as f32)))
                    .collect(),
                muted_in: names(&channel["mutedIn"]),
                gain: real(gain, "gainDb").map(|now| Gain {
                    now,
                    least: real(gain, "minDb").unwrap_or(-60.0),
                    most: real(gain, "maxDb").unwrap_or(10.0),
                    muted: yes(gain, "muted"),
                }),
            }
        });
        let (can, unit) = (&message["capabilities"], &message["state"]);
        let most = real(can, "gainMaxDb").unwrap_or(75.0);
        let input = |gain: &str, mute: &str| {
            let now = real(unit, gain)?;
            Some(Gain {
                now,
                least: 0.0,
                most,
                muted: yes(unit, mute),
            })
        };
        let mut inputs = Vec::new();
        if yes(message, "connected") && yes(can, "gain") {
            inputs.extend(input("gainDb", "mute"));
            if can["xlrInputs"].as_u64().unwrap_or(1) > 1 {
                inputs.extend(input("gain2Db", "mute2"));
            }
        }
        let mut chosen = names(&mixer["monitorOutputs"]);
        if chosen.is_empty() {
            chosen.extend(mixer["monitorOutput"].as_str().map(String::from));
        }
        let mut outputs: Vec<(String, String)> = Vec::new();
        for device in message["devices"].as_array().into_iter().flatten() {
            // Sinks that are real or that are in use already.
            let name = words(device, "name");
            let usable = !yes(device, "isOwn") && yes(device, "isPhysical");
            if device["kind"] == 0 && (usable || chosen.contains(&name)) {
                outputs.push((name, words(device, "description")));
            }
        }
        let clips = list(&mixer["soundboard"]["clips"], |clip| Clip {
            id: words(clip, "id"),
            name: words(clip, "name"),
            ready: clip["status"] == "ready",
            plays: yes(clip, "playing"),
            holds: clip["mode"] == "hold",
        });
        let first = mixes.first().map(|mix: &Mix| mix.id.clone());
        let own_mix = mixer["defaultMonitorMix"].as_str().map(String::from);
        Self {
            channels,
            own_mix: own_mix.or(first).unwrap_or_default(),
            mixes,
            inputs,
            outputs,
            chosen,
            output_volume: real(mixer, "outputVolume").unwrap_or(0.0),
            output_muted: yes(mixer, "monitorMuted"),
            clips,
        }
    }

    pub fn channel(&self, id: &str) -> Option<&Channel> {
        self.channels.iter().find(|channel| channel.id == id)
    }

    pub fn clip(&self, id: &str) -> Option<&Clip> {
        self.clips.iter().find(|clip| clip.id == id)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    /// Two channels, two mixes, an interface with one input, and one clip.
    pub fn example() -> Value {
        json!({
            "type": "state",
            "connected": true,
            "capabilities": {"gain": true, "gainMaxDb": 80, "xlrInputs": 1},
            "state": {"gainDb": 55, "mute": true, "gain2Db": 0, "mute2": false},
            "devices": [
                {"name": "sink.a", "description": "Interface", "kind": 0, "isPhysical": true},
                {"name": "sink.b", "description": "Headset", "kind": 0, "isPhysical": true},
                {"name": "own", "description": "Mix", "kind": 0, "isOwn": true},
                {"name": "mic", "description": "Mic", "kind": 1, "isPhysical": true},
            ],
            "mixer": {
                "defaultMonitorMix": "monitor",
                "monitorOutput": "sink.a",
                "monitorOutputs": ["sink.a"],
                "outputVolume": 0.8,
                "monitorMuted": false,
                "mixes": [
                    {"id": "monitor", "name": "Personal", "volume": 1.0, "muted": false},
                    {"id": "stream", "name": "Stream", "volume": 0.5, "muted": true,
                     "appearance": {"icon": "", "defaultIcon": "broadcast"}},
                ],
                "channels": [
                    {"id": "music", "name": "Music", "volume": 0.6,
                     "levels": {"monitor": 0.7, "stream": 1.0}, "mutedIn": ["stream"],
                     "appearance": {"icon": "headset", "defaultIcon": "music"}},
                    {"id": "cam", "name": "Camera", "levels": {}, "mutedIn": [],
                     "captureGain": {"gainDb": -6.5, "minDb": -60, "maxDb": 10, "muted": false}},
                ],
                "soundboard": {"clips": [
                    {"id": "horn", "name": "Horn", "status": "ready", "playing": false, "mode": "hold"},
                ]},
            },
        })
    }

    #[test]
    fn the_state_is_read() {
        let state = State::read(&example());
        let music = state.channel("music").unwrap();
        assert_eq!((music.volume, music.icon), (0.6, "headset"));
        assert_eq!(music.sends[0], ("monitor".into(), 0.7));
        assert_eq!(state.channel("cam").unwrap().gain.unwrap().now, -6.5);
        assert_eq!(state.mixes[1].icon, "broadcast");
        assert_eq!(state.inputs.len(), 1);
        assert_eq!((state.inputs[0].now, state.inputs[0].muted), (55.0, true));
        let labels: Vec<&str> = state.outputs.iter().map(|(_, label)| &**label).collect();
        assert_eq!(labels, ["Interface", "Headset"]);
        assert!(state.clip("horn").unwrap().holds);
    }

    #[test]
    fn an_empty_state_is_fine() {
        let empty = State::read(&json!({"type": "state", "mixer": null, "devices": null}));
        assert_eq!(empty, State::default());
    }

    #[test]
    fn icons_exist() {
        let icons = [
            "mic",
            "jack",
            "game",
            "music",
            "browser",
            "cog",
            "chat",
            "burst",
            "apps",
            "headset",
            "broadcast",
            "people",
            "podcast",
            "",
        ];
        for name in icons {
            let icon = icon(&json!({"appearance": {"icon": name}}), "sliders");
            let id = format!("ph-bold:{icon}");
            assert!(usrdeck_render::icon_svg(&id).is_some(), "{icon}");
        }
    }
}
