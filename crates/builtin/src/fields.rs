// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Short ways to describe settings and actions.

use serde_json::{Value, json};
use usrdeck_core::action::{ActionInfo, Choice, Field, FieldKind, Only, Place, Search};

pub const ALL: &[Place] = &[Place::Key, Place::Dial, Place::Strip];
pub const PICTURES: &[Place] = &[Place::Key, Place::Strip];

pub fn action(
    id: &str,
    name: &str,
    category: &str,
    icon: &str,
    places: &[Place],
    note: &str,
    fields: Vec<Field>,
) -> ActionInfo {
    ActionInfo {
        id: id.into(),
        name: name.into(),
        category: category.into(),
        note: note.into(),
        icon: format!("ph-bold:{icon}"),
        places: places.into(),
        width: 200,
        fields,
        settings_page: None,
        help: None,
        menu: None,
        ignores_press: false,
        turns_pressed: false,
        presses_twice: None,
        spans_keys: false,
    }
}

fn field(key: &str, label: &str, default: Value, kind: FieldKind) -> Field {
    Field {
        key: key.into(),
        label: label.into(),
        note: String::new(),
        default,
        advanced: false,
        help: None,
        needs: None,
        ask: false,
        only: None,
        first: None,
        kind,
    }
}

pub fn text(key: &str, label: &str, placeholder: &str) -> Field {
    let placeholder = placeholder.into();
    field(key, label, json!(""), FieldKind::Text { placeholder })
}

/// With `files` it can also be a file, a folder or an address.
pub fn program(key: &str, label: &str, placeholder: &str, files: bool) -> Field {
    let placeholder = placeholder.into();
    let kind = FieldKind::Program { placeholder, files };
    field(key, label, json!(""), kind)
}

pub fn number(key: &str, label: &str, default: u32, (min, max, step): (u32, u32, u32)) -> Field {
    let kind = FieldKind::Number {
        min: min.into(),
        max: max.into(),
        step: step.into(),
    };
    field(key, label, json!(default), kind)
}

pub fn switch(key: &str, label: &str, default: bool) -> Field {
    field(key, label, json!(default), FieldKind::Switch)
}

pub fn color(key: &str, label: &str, default: &str) -> Field {
    field(key, label, json!(default), FieldKind::Color)
}

pub fn shortcut(key: &str, label: &str) -> Field {
    field(key, label, json!(""), FieldKind::Shortcut)
}

pub fn folder(key: &str, label: &str) -> Field {
    field(key, label, json!(""), FieldKind::Folder)
}

/// The first option is the default.
pub fn choice<V: AsRef<str>, L: AsRef<str>>(key: &str, label: &str, options: &[(V, L)]) -> Field {
    let options: Vec<Choice> = options
        .iter()
        .map(|(value, label)| Choice {
            value: json!(value.as_ref()),
            label: label.as_ref().into(),
            note: String::new(),
        })
        .collect();
    let default = options
        .first()
        .map_or(json!(""), |option| option.value.clone());
    field(
        key,
        label,
        default,
        FieldKind::Choice {
            options,
            search: None,
        },
    )
}

/// Its options come from `ToProvider::LookUp`. Those in `options` are only the usual ones.
pub fn search(key: &str, label: &str, options: Vec<Choice>, search: Search) -> Field {
    let search = Some(search);
    field(key, label, json!(""), FieldKind::Choice { options, search })
}

pub fn note(mut field: Field, note: &str) -> Field {
    field.note = note.into();
    field
}

/// `other` must have a value before this can be turned on.
pub fn needs(field: Field, other: &str) -> Field {
    Field {
        needs: Some(other.into()),
        ..field
    }
}

/// For settings that few people need.
pub fn advanced(field: Field) -> Field {
    Field {
        advanced: true,
        ..field
    }
}

/// Means something only while the setting `key` has this value.
pub fn only(field: Field, key: &str, value: &str) -> Field {
    let only = Some(Only {
        key: key.into(),
        values: vec![value.into()],
    });
    Field { only, ..field }
}

/// The same for several values.
pub fn only_any(field: Field, key: &str, values: &[&str]) -> Field {
    let only = Some(Only {
        key: key.into(),
        values: values.iter().map(|value| json!(value)).collect(),
    });
    Field { only, ..field }
}

/// New items begin with this. The default stays what it means when nothing was chosen, so items
/// from before the setting existed look as they always did.
pub fn first(field: Field, value: &str) -> Field {
    Field {
        first: Some(json!(value)),
        ..field
    }
}

/// `page` is an address below the guide, such as `clock/#formats`.
pub fn help(field: Field, page: &str) -> Field {
    Field {
        help: Some(format!("https://deck.usrutils.org/guide/{page}")),
        ..field
    }
}
