// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What a page or a plugin can ask the daemon for.
//!
//! This is not `ipc::Call` on purpose: a grant cannot even be written down here.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::grant::Permission;
use crate::ipc::{Input, Settings};
use crate::model::Profile;
use crate::provider::Command;
use crate::routine::{NewItem, Spot};
use crate::units::Units;

/// Bytes of a call as JSON.
pub const MOST_CALL: usize = 64 * 1024;
/// Bytes of `Call::SaveProfile` as JSON.
pub const MOST_PROFILE: usize = 1024 * 1024;
/// Bytes of a reply or an event as JSON.
pub const MOST_REPLY: usize = 1024 * 1024;
/// Calls of one sender that wait for a reply.
pub const MOST_OPEN: usize = 64;
/// Calls of one sender in a second.
pub const MOST_PER_SECOND: u32 = 50;
/// Seconds until a call without a reply fails.
pub const PATIENCE: u64 = 10;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)] // Only a few exist at a time.
#[serde(tag = "call", content = "with", rename_all = "kebab-case")]
pub enum Call {
    /// The values of the system monitor.
    System,
    Player,
    PlayerDo(PlayerDo),
    Sound,
    SetSound {
        /// None: the usual output.
        #[serde(default)]
        id: Option<String>,
        /// From 0 to 1.
        #[serde(default)]
        level: Option<f64>,
        #[serde(default)]
        muted: Option<bool>,
    },
    Notify {
        title: String,
        #[serde(default)]
        text: String,
    },
    /// Starts a program without a shell and does not wait for it.
    Run {
        program: String,
        #[serde(default)]
        arguments: Vec<String>,
    },
    /// Presses an action once, like a key would. Actions can run programs, so this needs the same
    /// permission.
    RunAction {
        /// `provider/action`
        action: String,
        #[serde(default)]
        settings: Value,
    },
    /// Only http and https.
    Open {
        address: String,
    },
    /// Colors, font, units and language, see `LookInfo`.
    Look,
    /// The SVG text of an icon of the packs, `pack:name`.
    Icon {
        name: String,
    },
    Status,
    Decks,
    /// The names of all profiles and pages, a list of `ProfileName`.
    Pages,
    Command(Command),
    Input(Input),
    Profiles,
    SaveProfile(Profile),
    DeleteProfile {
        id: String,
    },
    Settings,
    SaveSettings(Settings),
    /// What is on the deck now, `Vec<ShownItem>`. This and the next ones are only for routines.
    /// Their changes lie over the open page until another one opens.
    Items,
    ChangeLook {
        spot: Spot,
        /// The fields of `Look` to change. Null takes one away.
        look: Map<String, Value>,
    },
    ClearSpot {
        spot: Spot,
    },
    /// The new item can run programs, so this needs the same permission.
    PutItem {
        spot: Spot,
        item: NewItem,
    },
    /// Takes all changes back that routines made to the open page.
    Restore,
    /// Saves these changes in the profile.
    Keep,
    /// Something that another plugin offers.
    Ask {
        plugin: String,
        name: String,
        #[serde(default)]
        with: Value,
    },
    Subscribe {
        topics: Vec<Topic>,
    },
    Unsubscribe {
        topics: Vec<Topic>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case")]
pub enum PlayerDo {
    Toggle,
    Next,
    Previous,
    /// In seconds from the start.
    Seek {
        to: f64,
    },
}

/// What a page can be told about. Written as its name, or `plugin:<id>`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Topic {
    System,
    Player,
    Sound,
    /// The open page, the brightness and slides.
    Deck,
    /// What the user presses and turns.
    Input,
    Look,
    /// Profiles and settings, when they change.
    Profiles,
    Plugin(String),
}

impl Topic {
    pub fn needs(&self) -> Option<Permission> {
        Some(match self {
            Self::System => Permission::System,
            Self::Player => Permission::Player,
            Self::Sound => Permission::Sound,
            Self::Deck => Permission::Deck,
            Self::Input => Permission::Actions,
            Self::Look => return None,
            Self::Profiles => Permission::Profiles,
            Self::Plugin(id) => Permission::Plugin(id.clone()),
        })
    }
}

impl std::fmt::Display for Topic {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(match self {
            Self::System => "system",
            Self::Player => "player",
            Self::Sound => "sound",
            Self::Deck => "deck",
            Self::Input => "input",
            Self::Look => "look",
            Self::Profiles => "profiles",
            Self::Plugin(id) => return write!(out, "plugin:{id}"),
        })
    }
}

impl TryFrom<String> for Topic {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        Ok(match text.as_str() {
            "system" => Self::System,
            "player" => Self::Player,
            "sound" => Self::Sound,
            "deck" => Self::Deck,
            "input" => Self::Input,
            "look" => Self::Look,
            "profiles" => Self::Profiles,
            other => match other.parse() {
                Ok(Permission::Plugin(id)) => Self::Plugin(id),
                _ => return Err(format!("There is no topic {other:?}")),
            },
        })
    }
}

impl From<Topic> for String {
    fn from(topic: Topic) -> Self {
        topic.to_string()
    }
}

impl Call {
    /// All of these must be granted. There is no arm for everything else, so a new call cannot be
    /// forgotten here.
    pub fn needs(&self) -> Vec<Permission> {
        vec![match self {
            Self::System => Permission::System,
            Self::Player | Self::PlayerDo(_) => Permission::Player,
            Self::Sound | Self::SetSound { .. } => Permission::Sound,
            Self::Notify { .. } => Permission::Notify,
            Self::Run { .. } | Self::RunAction { .. } => Permission::Commands,
            Self::Open { .. } => Permission::Open,
            // It starts something that the user made, like a press on a key.
            Self::Command(Command::Routine { .. }) => Permission::Actions,
            Self::Status | Self::Decks | Self::Pages | Self::Command(_) => Permission::Deck,
            Self::Items | Self::ChangeLook { .. } | Self::ClearSpot { .. } | Self::Restore => {
                Permission::Deck
            }
            Self::PutItem { .. } => Permission::Commands,
            Self::Keep => Permission::Profiles,
            Self::Input(_) => Permission::Actions,
            Self::Profiles
            | Self::SaveProfile(_)
            | Self::DeleteProfile { .. }
            | Self::Settings
            | Self::SaveSettings(_) => Permission::Profiles,
            Self::Ask { plugin, .. } => Permission::Plugin(plugin.clone()),
            Self::Subscribe { topics } => return topics.iter().filter_map(Topic::needs).collect(),
            Self::Look | Self::Icon { .. } | Self::Unsubscribe { .. } => return Vec::new(),
        }]
    }
}

/// The answer to `Call::Look`, so that a page can look like the rest of the deck.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LookInfo {
    /// `#rrggbb`, of the item if it has one of its own.
    pub accent: String,
    /// None: the one that comes with usrdeck.
    pub font: Option<String>,
    /// Never `system`.
    pub units: Units,
    /// Such as `de-DE`.
    pub locale: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileName {
    pub id: String,
    pub name: String,
    pub pages: Vec<PageName>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageName {
    pub id: String,
    pub name: String,
    /// The page that this folder is on.
    pub parent: Option<String>,
}

/// Something that a plugin offers to others. Declared in its manifest.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Api {
    pub name: String,
    /// What it does, for the question to the user and for people who write pages.
    #[serde(default)]
    pub note: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_cannot_write_down_a_grant() {
        let calls = "grant revoke code save-code quit reload-plugins remove-plugin add-plugin \
            install-plugin browser set-browser set-plugin-source plugin-catalog plugin-preview \
            plugin-updates prepare-install confirm-install cancel-install";
        for call in calls.split_whitespace() {
            let with = r#"{"subject":"i","id":"i","hash":"","permissions":[],"enabled":true,
                "ticket":"","from":{"catalog":"a"},"draft":""}"#;
            let text = format!(r#"{{"call":"{call}","with":{with}}}"#);
            assert!(serde_json::from_str::<Call>(&text).is_err(), "{call}");
        }
    }

    #[test]
    fn saving_a_profile_needs_more_than_deck() {
        let call: Call = serde_json::from_str(r#"{"call":"profiles"}"#).unwrap();
        assert_eq!(call.needs(), [Permission::Profiles]);
        assert!(call.needs()[0].is_dangerous());
        let text = r#"{"call":"subscribe","with":{"topics":["deck","plugin:lights"]}}"#;
        let call: Call = serde_json::from_str(text).unwrap();
        let expected = [Permission::Deck, Permission::Plugin("lights".into())];
        assert_eq!(call.needs(), expected);
    }
}
