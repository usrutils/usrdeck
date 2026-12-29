// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What an action is called, where it fits, and which settings it has.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::DeckInfo;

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
    /// Its item on a key can cover several keys with one picture, see `Item::size`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub spans_keys: bool,
    /// A turn of its dial does something else while the dial is held down. Such turns go to it
    /// even if the item has other actions for turns, and its other actions for presses wait for
    /// the release: after a turn, it was no press.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub turns_pressed: bool,
    /// It does something else when somebody presses twice, and gets `ToProvider::PressedTwice`. A
    /// single press comes a little later then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presses_twice: Option<PressesTwice>,
}

/// When an action wants double presses. Where it does not, a single press comes at once.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PressesTwice {
    /// The key of a setting that turns this off with `false` or `"off"`. Without a value it is on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setting: Option<String>,
    /// Only on decks where a panel can open, see `provider::PanelChange`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub needs_panel: bool,
}

impl ActionInfo {
    /// Whether an item with these settings does something with a double press on this deck.
    pub fn takes_two(&self, settings: &Value, deck: &DeckInfo) -> bool {
        self.presses_twice.as_ref().is_some_and(|twice| {
            let value = twice.setting.as_ref().and_then(|key| settings.get(key));
            let is_off = value.is_some_and(|value| *value == false || *value == "off");
            !is_off && (!twice.needs_panel || deck.can_have_panel())
        })
    }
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
    /// Of a `Choice`: somebody who adds the action is asked which one, if there are several options
    /// without a `Choice::note`. With only one it is taken.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ask: bool,
    /// It means something only then. Editors hide it otherwise, and the value stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only: Option<Only>,
    /// The key of another field that must have a value before this one can be turned on. The
    /// editor leads to that one then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<String>,
    /// What a new item gets instead of the default. For a setting that came later: items from
    /// before have no value, and the default has to be what they always did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first: Option<Value>,
    #[serde(flatten)]
    pub kind: FieldKind,
}

/// While another setting, or its default, has one of these values.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Only {
    pub key: String,
    pub values: Vec<Value>,
}

impl Field {
    /// The value in a new item.
    pub fn in_new(&self) -> &Value {
        self.first.as_ref().unwrap_or(&self.default)
    }

    /// Whether it means something with these settings. `fields` are all of the action.
    pub fn counts(&self, settings: &Value, fields: &[Self]) -> bool {
        self.only.as_ref().is_none_or(|only| {
            let default = || fields.iter().find(|field| field.key == only.key);
            let value = settings.get(&only.key).filter(|value| !value.is_null());
            let value = value.or_else(|| default().map(|field| &field.default));
            only.values.contains(value.unwrap_or(&Value::Null))
        })
    }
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
        /// There are more options than these. The provider looks for them when somebody types, see
        /// `ToProvider::LookUp`. A program that does not know this shows the options alone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        search: Option<Search>,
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
    /// Tells it from others with the same label, such as the country of a town.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

impl Choice {
    /// On one line, for programs that do not show the note in another way.
    pub fn full_name(&self) -> String {
        if self.note.is_empty() {
            self.label.clone()
        } else {
            format!("{}, {}", self.label, self.note)
        }
    }
}

/// For a choice whose options somebody searches for by typing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Search {
    /// Stands there as long as nothing is chosen, such as "Search for a town…".
    pub placeholder: String,
    /// `pack:name`, in front of what is chosen.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub icon: String,
    /// The words for the link to `Field::help`, which stands below the options.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub help_label: String,
    /// Another setting, with a text that somebody typed before there was this field. It is the
    /// first text to search for as long as nothing is chosen, and goes away with a choice.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_text: Option<String>,
}

/// What a provider found for a `Search`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Found {
    /// The best one first.
    pub options: Vec<Choice>,
    /// For people, such as what to do when there are none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Why it could not look. It may work later.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// Most people mean the first one with this text, although there are others.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_clear: bool,
}

impl Found {
    /// The one that can be taken without a question.
    pub fn only(&self) -> Option<&Choice> {
        let is_one = self.is_clear || self.options.len() == 1;
        self.options.first().filter(|_| is_one)
    }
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

    #[test]
    fn a_field_can_depend_on_another() {
        let mut fields: Vec<Field> = ["a", "b"]
            .map(|key| Field {
                key: key.into(),
                label: String::new(),
                note: String::new(),
                default: "".into(),
                advanced: false,
                help: None,
                needs: None,
                first: None,
                ask: false,
                only: None,
                kind: FieldKind::Switch,
            })
            .into();
        fields[1].only = Some(Only {
            key: "a".into(),
            values: vec!["".into(), "x".into()],
        });
        let counts = |settings| fields[1].counts(&settings, &fields);
        assert!(counts(Value::Null) && counts(serde_json::json!({"a": "x"})));
        assert!(!counts(serde_json::json!({"a": "y"})));
        assert!(fields[0].counts(&Value::Null, &fields));
    }

    #[test]
    fn double_presses_can_be_off() {
        let text = r#"{"id":"a/b","name":"","category":"","icon":"","places":["key"],
            "presses_twice":{"setting":"large","needs_panel":true}}"#;
        let mut info: ActionInfo = serde_json::from_str(text).unwrap();
        let mut deck: DeckInfo = serde_json::from_value(serde_json::json!({
            "id": "", "name": "", "columns": 4, "rows": 2, "key_size": 120, "dials": 4,
            "strip": [800, 100], "simulated": true
        }))
        .unwrap();
        let settings = |large: Value| serde_json::json!({ "large": large });
        assert!(info.takes_two(&Value::Null, &deck));
        assert!(info.takes_two(&settings("time".into()), &deck));
        assert!(!info.takes_two(&settings("off".into()), &deck));
        assert!(!info.takes_two(&settings(false.into()), &deck));
        deck.strip = None;
        assert!(!info.takes_two(&Value::Null, &deck));
        info.presses_twice = Some(PressesTwice::default());
        assert!(info.takes_two(&settings("off".into()), &deck));
        info.presses_twice = None;
        assert!(!info.takes_two(&Value::Null, &deck));
    }

    #[test]
    fn a_choice_with_a_search_is_still_a_choice() {
        let text = r#"{"type":"choice","options":[{"value":"a","label":"A"}]}"#;
        let mut kind: FieldKind = serde_json::from_str(text).unwrap();
        assert_eq!(serde_json::to_string(&kind).unwrap(), text);
        let FieldKind::Choice { search, .. } = &mut kind else {
            panic!("it is a choice");
        };
        *search = Some(Search::default());
        let value = serde_json::to_value(&kind).unwrap();
        assert_eq!(value["type"], "choice");
        assert_eq!(value["options"][0]["label"], "A");
        assert_eq!(serde_json::from_value::<FieldKind>(value).unwrap(), kind);
    }

    #[test]
    fn one_or_a_clear_one_needs_no_question() {
        let choice = |label: &str| Choice {
            value: label.into(),
            label: label.into(),
            note: String::new(),
        };
        let mut found = Found::default();
        assert!(found.only().is_none());
        found.options.push(choice("a"));
        assert!(found.only().is_some());
        found.options.push(choice("b"));
        assert!(found.only().is_none());
        found.is_clear = true;
        assert_eq!(found.only().unwrap().label, "a");
    }
}
