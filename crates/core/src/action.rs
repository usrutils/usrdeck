// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What an action is called, where it fits, and which settings it has.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Place {
    Key,
    Dial,
    Strip,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActionInfo {
    /// `provider/action`
    pub id: String,
    pub name: String,
    /// The heading in the action list.
    pub category: String,
    #[serde(default)]
    pub note: String,
    /// `pack:name` or a path.
    pub icon: String,
    pub places: Vec<Place>,
    /// Pixels on the strip when it is added.
    #[serde(default = "default_width")]
    pub width: u32,
    #[serde(default)]
    pub fields: Vec<Field>,
    /// An HTML settings page of an Elgato plugin. It opens in a window of its own.
    #[serde(default)]
    pub settings_page: Option<String>,
    /// The address of a page that explains the settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
}

fn default_width() -> u32 {
    200
}

/// One setting. The editor draws it, so all of them look the same.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Field {
    /// The key in `Item::settings`.
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub default: Value,
    #[serde(flatten)]
    pub kind: FieldKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum FieldKind {
    Text {
        #[serde(default)]
        placeholder: String,
    },
    Number {
        min: f64,
        max: f64,
        step: f64,
    },
    Switch,
    Choice {
        options: Vec<Choice>,
    },
    Color,
    File {
        #[serde(default)]
        extensions: Vec<String>,
    },
    Folder,
    /// A key combination, written like `ctrl+shift+m`.
    Shortcut,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub value: Value,
    pub label: String,
}
