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
    /// Buttons that fit this action when somebody turns on `Item::menu`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub menu: Option<MenuHint>,
    /// It only shows something, and a press of its key does nothing. So the key is free for
    /// `Item::links`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ignores_press: bool,
    /// A turn of its dial does something else while the dial is held down. Such turns go to it
    /// even if the item has other actions for turns, and its other actions for presses wait for
    /// the release: after a turn, it was no press.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub turns_pressed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MenuHint {
    pub left: Suggestion,
    pub right: Suggestion,
    /// New widgets start with this menu.
    #[serde(default)]
    pub is_on: bool,
}

/// What a new button starts, and how it looks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Suggestion {
    /// `provider/action`
    pub action: String,
    #[serde(default)]
    pub settings: Value,
    pub title: String,
    /// `pack:name`
    pub icon: String,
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
    /// Rarely needed. The editor shows it in the section "Advanced", which is closed at first.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub advanced: bool,
    /// The address of a page that explains more than the note can. The editor links to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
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
    /// A line for the shell, with a list of the installed programs.
    Program {
        #[serde(default)]
        placeholder: String,
        /// It can also be a file, a folder or an address.
        #[serde(default)]
        files: bool,
    },
    /// A key combination, written like `ctrl+shift+m`.
    Shortcut,
    /// Many lines of code, a string. An action with such a field is run only after the user
    /// allowed what is in it, see `grant`.
    Code {
        /// `html`, `css` or `js`
        language: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub value: Value,
    pub label: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_mention_only_what_they_use() {
        let plain = r#"{"key":"a","label":"A","note":"","default":null,"type":"switch"}"#;
        let mut field: Field = serde_json::from_str(plain).unwrap();
        assert!(!field.advanced && field.help.is_none());
        assert_eq!(serde_json::to_string(&field).unwrap(), plain);
        field.advanced = true;
        field.help = Some("https://example.org".into());
        let text = serde_json::to_string(&field).unwrap();
        assert_eq!(serde_json::from_str::<Field>(&text).unwrap(), field);
    }
}
