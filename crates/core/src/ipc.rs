// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The socket of the daemon: JSON, one message per line. The editor and `usrdeckctl` use it.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::action::ActionInfo;
use crate::model::{DeckInfo, Profile};
use crate::provider::Command;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    /// Comes back in the reply.
    pub id: u64,
    #[serde(flatten)]
    pub call: Call,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "call", content = "with", rename_all = "kebab-case")]
pub enum Call {
    Status,
    Profiles,
    Actions,
    Plugins,
    /// Saves it, and draws again if it is open.
    SaveProfile(Profile),
    DeleteProfile {
        id: String,
    },
    Command(Command),
    /// Acts like a press on the deck. `usrdeckctl` and the simulated deck use it.
    Input(Input),
    /// Sends events on this connection from now on, first one `Picture` for each part.
    Subscribe,
    /// Opens the HTML settings page of an item.
    OpenSettingsPage {
        item: String,
    },
    ReloadPlugins,
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "input", rename_all = "kebab-case")]
pub enum Input {
    KeyDown { key: u8 },
    KeyUp { key: u8 },
    DialTurn { dial: u8, steps: i32 },
    DialDown { dial: u8 },
    DialUp { dial: u8 },
    Tap { x: u32, y: u32, long: bool },
    Swipe { from: (u32, u32), to: (u32, u32) },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Message {
    Reply { id: u64, result: Outcome },
    Event(Event),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    /// `Status`, `Vec<Profile>`, `Vec<ActionInfo>`, `Vec<PluginInfo>` or null.
    Ok(Value),
    Error(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub version: String,
    /// None when no deck is connected.
    pub deck: Option<DeckInfo>,
    /// Why a connected deck cannot be used, such as another program that has it.
    pub problem: Option<String>,
    pub profile: String,
    pub page: String,
    pub brightness: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub kind: PluginKind,
    pub running: bool,
    pub problem: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PluginKind {
    Native,
    Elgato,
    /// HTML, CSS and JavaScript.
    Web,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Part {
    Key(u8),
    Strip,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", content = "with", rename_all = "kebab-case")]
pub enum Event {
    Status(Status),
    /// A profile was saved, also by an action or another program.
    Profile(Profile),
    ProfileDeleted {
        id: String,
    },
    Actions(Vec<ActionInfo>),
    /// What the deck shows, as PNG in Base64.
    Picture {
        part: Part,
        png: String,
    },
    Input(Input),
    Failed {
        item: String,
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_easy_to_write_by_hand() {
        let text = r#"{"id":1,"call":"command","with":{"name":"next-page"}}"#;
        let request: Request = serde_json::from_str(text).unwrap();
        assert_eq!(request.call, Call::Command(Command::NextPage));
        let text = r#"{"id":2,"call":"status"}"#;
        let request: Request = serde_json::from_str(text).unwrap();
        assert_eq!(request.call, Call::Status);
    }

    #[test]
    fn profiles_with_keys_get_through() {
        let text = r#"{"format":1,"id":"a","name":"A","pages":[{"id":"p","name":"P",
            "keys":{"7":{"id":"k","action":"builtin/clock"}},
            "dials":{"2":{"id":"d","action":"builtin/clock"}}}]}"#;
        let profile: Profile = serde_json::from_str(text).unwrap();
        assert!(profile.pages[0].keys.contains_key(&7));
        let request = Request {
            id: 1,
            call: Call::SaveProfile(profile.clone()),
        };
        let text = serde_json::to_string(&request).unwrap();
        assert_eq!(serde_json::from_str::<Request>(&text).unwrap(), request);
        let message = Message::Event(Event::Profile(profile));
        let text = serde_json::to_string(&message).unwrap();
        assert_eq!(serde_json::from_str::<Message>(&text).unwrap(), message);
    }

    #[test]
    fn replies_and_events_are_told_apart() {
        let messages = [
            Message::Reply {
                id: 3,
                result: Outcome::Ok(Value::Null),
            },
            Message::Reply {
                id: 4,
                result: Outcome::Error("no such page".into()),
            },
            Message::Event(Event::Picture {
                part: Part::Key(2),
                png: "AA==".into(),
            }),
            Message::Event(Event::Input(Input::DialTurn { dial: 1, steps: -2 })),
        ];
        for message in messages {
            let text = serde_json::to_string(&message).unwrap();
            assert_eq!(
                serde_json::from_str::<Message>(&text).unwrap(),
                message,
                "{text}"
            );
        }
    }
}
