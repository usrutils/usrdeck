// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What Discord last said about the voice settings and the call. Nothing in here is a guess.

use serde_json::{Value, json};

#[derive(Clone, PartialEq)]
pub struct Voice {
    pub mute: bool,
    pub deaf: bool,
    pub push_to_talk: bool,
    /// From 0 to 1.
    pub input: f32,
    /// From 0 to 2.
    pub output: f32,
}

/// Discord counts in percent.
fn part(value: &Value) -> Option<f32> {
    Some(value.as_f64()? as f32 / 100.0)
}

impl Voice {
    /// None when something is missing, so nobody sees a state that is not true.
    pub fn read(data: &Value) -> Option<Self> {
        Some(Self {
            mute: data["mute"].as_bool()?,
            deaf: data["deaf"].as_bool()?,
            push_to_talk: data["mode"]["type"].as_str()? == "PUSH_TO_TALK",
            input: part(&data["input"]["volume"])?,
            output: part(&data["output"]["volume"])?,
        })
    }

    /// Whether nobody hears the user. Somebody who is deafened is not heard either.
    pub fn is_silent(&self) -> bool {
        self.mute || self.deaf
    }

    /// The settings that turn the microphone on or off. On also ends deafening, as in Discord.
    pub fn microphone(&self, on: bool) -> Value {
        if on && self.deaf {
            json!({"mute": false, "deaf": false})
        } else {
            json!({"mute": !on})
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Person {
    pub id: String,
    pub name: String,
    /// For this user only, from 0 to 2.
    pub volume: f32,
    /// By this user, for this user only.
    pub silenced: bool,
    pub muted: bool,
    pub deaf: bool,
    pub speaks: bool,
}

impl Person {
    fn read(data: &Value) -> Option<Self> {
        let user = &data["user"];
        let names = [&data["nick"], &user["global_name"], &user["username"]];
        let mut names = names.into_iter().filter_map(Value::as_str);
        let is = |key: &str| data["voice_state"][key].as_bool() == Some(true);
        Some(Self {
            id: user["id"].as_str()?.into(),
            name: line(names.find(|name| !name.trim().is_empty())?),
            volume: part(&data["volume"]).unwrap_or(1.0),
            silenced: data["mute"].as_bool() == Some(true),
            muted: is("mute") || is("self_mute") || is("suppress"),
            deaf: is("deaf") || is("self_deaf"),
            speaks: false,
        })
    }
}

/// On one line and not endless.
pub fn line(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ").chars().take(100).collect()
}

#[derive(Clone, PartialEq)]
pub struct Channel {
    pub id: String,
    pub name: String,
    pub people: Vec<Person>,
}

impl Channel {
    /// None when the user is in no channel.
    pub fn read(data: &Value) -> Option<Self> {
        let people = data["voice_states"].as_array();
        let people: Vec<_> = people
            .into_iter()
            .flatten()
            .filter_map(Person::read)
            .collect();
        let name = line(data["name"].as_str().unwrap_or_default());
        Some(Self {
            id: data["id"].as_str()?.into(),
            // Calls between friends have none.
            name: if name.is_empty() { "Call".into() } else { name },
            people,
        })
    }

    pub fn person(&self, id: &str) -> Option<&Person> {
        self.people.iter().find(|person| person.id == id)
    }

    /// `VOICE_STATE_CREATE`, `VOICE_STATE_UPDATE`, `VOICE_STATE_DELETE`, `SPEAKING_START` or
    /// `SPEAKING_STOP`.
    pub fn hear(&mut self, event: &str, data: &Value) {
        let known = |id: &str| self.people.iter().position(|person| person.id == id);
        match event {
            "VOICE_STATE_CREATE" | "VOICE_STATE_UPDATE" => {
                let Some(mut person) = Person::read(data) else {
                    return;
                };
                match known(&person.id) {
                    Some(place) => {
                        person.speaks = self.people[place].speaks;
                        self.people[place] = person;
                    }
                    None => self.people.push(person),
                }
            }
            "VOICE_STATE_DELETE" => {
                let id = data["user"]["id"].as_str().unwrap_or_default();
                self.people.retain(|person| person.id != id);
            }
            "SPEAKING_START" | "SPEAKING_STOP" => {
                if let Some(place) = data["user_id"].as_str().and_then(known) {
                    self.people[place].speaks = event == "SPEAKING_START";
                }
            }
            _ => {}
        }
    }
}

/// The screen share or the camera of the user.
#[derive(Clone, Default, PartialEq)]
pub struct Shared {
    /// The user has turned it on, and Discord has granted it.
    pub is_allowed: bool,
    /// None until Discord has said it in an event. There is no way to ask.
    pub active: Option<bool>,
}

#[derive(Default)]
pub struct State {
    pub voice: Option<Voice>,
    pub channel: Option<Channel>,
    /// The id of this user.
    pub own: String,
    /// In the order of `SHARED`.
    pub shared: [Shared; 2],
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    pub fn voice(mute: bool, deaf: bool) -> Value {
        json!({
            "input": {"device_id": "default", "volume": 50.0},
            "output": {"device_id": "default", "volume": 93.0},
            "mode": {"type": "VOICE_ACTIVITY", "threshold": -40.0},
            "mute": mute,
            "deaf": deaf,
        })
    }

    pub fn person(id: &str, name: &str, muted: bool) -> Value {
        json!({
            "voice_state": {"self_mute": muted, "self_deaf": false},
            "user": {"id": id, "username": "somebody"},
            "nick": name,
            "volume": 110,
            "mute": false,
        })
    }

    pub fn channel() -> Value {
        json!({
            "id": "70",
            "name": "Kitchen",
            "type": 2,
            "voice_states": [person("1", "Me", false), person("2", "Mia", true)],
        })
    }

    #[test]
    fn half_an_answer_is_no_state() {
        let mut data = voice(true, false);
        assert!(Voice::read(&data).unwrap().mute);
        data.as_object_mut().unwrap().remove("mute");
        assert!(Voice::read(&data).is_none());
        assert!(Voice::read(&Value::Null).is_none());
        assert!(Channel::read(&Value::Null).is_none());
    }

    #[test]
    fn people_come_and_go() {
        let mut channel = Channel::read(&channel()).unwrap();
        assert_eq!(channel.person("2").unwrap().volume, 1.1);
        channel.hear("SPEAKING_START", &json!({"user_id": "2"}));
        channel.hear("VOICE_STATE_UPDATE", &person("2", "Mia\n B", false));
        let mia = channel.person("2").unwrap();
        assert!(mia.speaks && !mia.muted && mia.name == "Mia B");
        channel.hear("VOICE_STATE_CREATE", &person("3", "", false));
        assert_eq!(channel.person("3").unwrap().name, "somebody");
        channel.hear("SPEAKING_STOP", &json!({"user_id": "2"}));
        assert!(!channel.person("2").unwrap().speaks);
        channel.hear("VOICE_STATE_DELETE", &json!({"user": {"id": "2"}}));
        channel.hear("SPEAKING_START", &json!({"user_id": "9"}));
        assert_eq!(channel.people.len(), 2);
    }
}
