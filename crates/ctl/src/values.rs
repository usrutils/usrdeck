// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Reads values that somebody typed, for the settings and looks of items.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};
use usrdeck_core::action::{ActionInfo, Field, FieldKind, MenuHint, Suggestion};
use usrdeck_core::model::{Item, Look, Menu};
use usrdeck_pictures::Store;

use crate::cli::{New, Pair};
use crate::spot::new_id;

/// The names for `item look`.
pub const LOOKS: [&str; 9] = [
    "title",
    "icon",
    "color",
    "icon-color",
    "background",
    "accent",
    "font",
    "effect",
    "hide-title",
];

pub fn switch(text: &str) -> Option<bool> {
    match text.to_lowercase().as_str() {
        "on" | "true" | "yes" | "1" => Some(true),
        "off" | "false" | "no" | "0" => Some(false),
        _ => None,
    }
}

/// Also takes the short form, `#rgb`.
pub fn color(text: &str) -> Option<String> {
    let digits = text.strip_prefix('#').unwrap_or(text);
    if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let digits = digits.to_lowercase();
    match digits.len() {
        3 => Some(
            digits
                .chars()
                .fold("#".into(), |all, digit| format!("{all}{digit}{digit}")),
        ),
        6 => Some(format!("#{digits}")),
        _ => None,
    }
}

/// The daemon runs in another folder, so it needs the full path.
pub fn path(text: &str) -> Result<PathBuf, String> {
    let path = match text.strip_prefix("~/") {
        Some(rest) => std::env::home_dir().unwrap_or_default().join(rest),
        None => text.into(),
    };
    let path = std::path::absolute(&path).unwrap_or(path);
    if path.exists() {
        Ok(path)
    } else {
        Err(format!("there is no {}", path.display()))
    }
}

fn has_ending<S: AsRef<str>>(path: &Path, endings: &[S]) -> bool {
    let ending = path.extension().unwrap_or_default().to_string_lossy();
    endings
        .iter()
        .any(|allowed| allowed.as_ref().eq_ignore_ascii_case(&ending))
}

/// Files are copied, so that they are still there when the user moves them.
pub fn picture(text: &str) -> Result<String, String> {
    match text.starts_with("image:") && usrdeck_core::paths::picture(text).is_some() {
        true => Ok(text.into()),
        false => Store::default().add_file(&path(text)?),
    }
}

/// Numbers without a fraction are written like that too.
fn number(value: f64) -> Value {
    if value.fract() == 0. && value.abs() < 1e15 {
        json!(value as i64)
    } else {
        json!(value)
    }
}

pub fn plain(value: &Value) -> String {
    match value {
        Value::Null => "none".into(),
        Value::Bool(true) => "on".into(),
        Value::Bool(false) => "off".into(),
        Value::String(text) => text.clone(),
        value => value.to_string(),
    }
}

/// More are too much for one line, as with time zones.
const MOST_OPTIONS: usize = 20;

/// What a field takes, in words.
pub fn allowed(field: &Field) -> String {
    match &field.kind {
        FieldKind::Text { .. } => "text".into(),
        FieldKind::Number { min, max, .. } => {
            format!("{} to {}", number(*min), number(*max))
        }
        FieldKind::Switch => "on or off".into(),
        FieldKind::Choice {
            options,
            search: Some(_),
        } => {
            let mut used = options.iter().map(|option| plain(&option.value));
            match used.find(|value| !value.is_empty()) {
                Some(value) => format!("what to search for, or a known value such as {value}"),
                None => "what to search for".into(),
            }
        }
        FieldKind::Choice { options, .. } => {
            let shown = options.iter().take(MOST_OPTIONS).map(|option| {
                let value = plain(&option.value);
                if value.is_empty() {
                    r#""""#.into()
                } else {
                    value
                }
            });
            let mut text = shown.collect::<Vec<_>>().join(", ");
            if options.len() > MOST_OPTIONS {
                let more = options.len() - MOST_OPTIONS;
                text += &format!(" and {more} more, see action show --json");
            }
            text
        }
        FieldKind::Color => "a color such as #3fd15f".into(),
        FieldKind::File { extensions } if extensions.is_empty() => "a file".into(),
        FieldKind::File { extensions } => format!("a file: {}", extensions.join(", ")),
        FieldKind::Code { .. } => "code".into(),
        FieldKind::Folder => "a folder".into(),
        FieldKind::Program { files: true, .. } => "a program, file, folder or address".into(),
        FieldKind::Program { .. } => "a command".into(),
        FieldKind::Shortcut => "keys such as ctrl+shift+m".into(),
    }
}

pub fn value(field: &Field, text: &str) -> Result<Value, String> {
    let wrong = || format!("{} takes {}, not {text}", field.key, allowed(field));
    match &field.kind {
        FieldKind::Text { .. } | FieldKind::Code { .. } | FieldKind::Program { .. } => {
            Ok(text.into())
        }
        FieldKind::Number { min, max, .. } => {
            let value: f64 = text.parse().map_err(|_| wrong())?;
            let is_inside = (*min..=*max).contains(&value);
            is_inside.then(|| number(value)).ok_or_else(wrong)
        }
        FieldKind::Switch => switch(text).map(Value::Bool).ok_or_else(wrong),
        // It is like one that nobody has chosen.
        FieldKind::Choice {
            search: Some(_), ..
        } if text.trim().is_empty() => Ok("".into()),
        FieldKind::Choice { options, .. } => {
            let by_value = options.iter().find(|option| plain(&option.value) == text);
            let by_label = || {
                let is_it = |label: &str| label.to_lowercase() == text.to_lowercase();
                options.iter().find(|option| is_it(&option.label))
            };
            let option = by_value.or_else(by_label).ok_or_else(wrong)?;
            Ok(option.value.clone())
        }
        FieldKind::Color => color(text).map(Value::String).ok_or_else(wrong),
        FieldKind::File { extensions } => {
            let path = path(text)?;
            if path.is_dir() || !extensions.is_empty() && !has_ending(&path, extensions) {
                return Err(wrong());
            }
            Ok(path.to_string_lossy().into())
        }
        FieldKind::Folder => {
            let path = path(text)?;
            path.is_dir()
                .then(|| path.to_string_lossy().into())
                .ok_or_else(wrong)
        }
        FieldKind::Shortcut => {
            let keys = text.to_lowercase().replace(' ', "");
            let is_whole = !keys.split('+').any(str::is_empty);
            is_whole.then(|| keys.into()).ok_or_else(wrong)
        }
    }
}

fn field<'a>(info: &'a ActionInfo, name: &str) -> Result<&'a Field, String> {
    let found = info.fields.iter().find(|field| field.key == name);
    found.ok_or_else(|| {
        let names: Vec<_> = info.fields.iter().map(|field| field.key.as_str()).collect();
        if names.is_empty() {
            format!("{} has no settings", info.name)
        } else {
            format!(
                "{} has no setting {name}. It has {}",
                info.name,
                names.join(", ")
            )
        }
    })
}

/// Changes settings by name. `info` is None for an action that no running plugin has.
pub fn change_settings(
    item: &mut Item,
    info: Option<&ActionInfo>,
    pairs: &[Pair],
    reset: &[String],
    unchecked: bool,
) -> Result<(), String> {
    let mut settings = match &item.settings {
        Value::Object(settings) => settings.clone(),
        _ => Map::new(),
    };
    let known = |name: &str| match info {
        _ if unchecked => Ok(info.and_then(|info| field(info, name).ok())),
        Some(info) => field(info, name).map(Some),
        None => Err(format!(
            "no running plugin has {}, so its settings cannot be checked. \
             --unchecked takes them anyway",
            item.action
        )),
    };
    for name in reset {
        match known(name)? {
            Some(field) if !field.default.is_null() => {
                settings.insert(name.clone(), field.default.clone());
            }
            _ => {
                settings.remove(name);
            }
        }
    }
    for (name, text) in pairs {
        let value = match known(name)? {
            Some(field) if !unchecked => value(field, text)?,
            _ => serde_json::from_str(text).unwrap_or_else(|_| text.as_str().into()),
        };
        settings.insert(name.clone(), value);
        // What was typed before there was a search is over now.
        let field = info.and_then(|info| field(info, name).ok());
        if let Some(FieldKind::Choice {
            search: Some(search),
            ..
        }) = field.map(|field| &field.kind)
            && let Some(old) = &search.old_text
        {
            settings.remove(old);
        }
    }
    if !pairs.is_empty() || !reset.is_empty() {
        item.settings = Value::Object(settings);
    }
    Ok(())
}

fn no_look(name: &str) -> String {
    format!("a look has no {name}. It has {}", LOOKS.join(", "))
}

pub fn change_look(look: &mut Look, pairs: &[Pair], reset: &[String]) -> Result<(), String> {
    for name in reset {
        match name.as_str() {
            "title" => look.title = None,
            "icon" => look.icon = None,
            "color" => look.color = None,
            "icon-color" => look.icon_color = None,
            "background" => look.background = None,
            "accent" => look.accent = None,
            "font" => look.font = None,
            "effect" => look.effect = None,
            "hide-title" => look.hide_title = false,
            _ => return Err(no_look(name)),
        }
    }
    for (name, text) in pairs {
        let color = || {
            let color = color(text).map(Some);
            color.ok_or_else(|| format!("{name} takes a color such as #3fd15f, not {text}"))
        };
        match name.as_str() {
            "title" => look.title = Some(text.replace("\\n", "\n")),
            "icon" => look.icon = Some(icon(text)?),
            "color" => look.color = color()?,
            "icon-color" => look.icon_color = color()?,
            "background" => look.background = color()?,
            "accent" => look.accent = color()?,
            "font" => look.font = Some(text.clone()),
            "effect" => {
                let effect = serde_json::from_value(text.as_str().into());
                // serde lists the effects.
                look.effect = Some(effect.map_err(|error| format!("{name}: {error}"))?);
            }
            "hide-title" => {
                let value = switch(text);
                look.hide_title =
                    value.ok_or_else(|| format!("{name} takes on or off, not {text}"))?;
            }
            _ => return Err(no_look(name)),
        }
    }
    Ok(())
}

fn icon(text: &str) -> Result<String, String> {
    if text.contains(':') && usrdeck_render::icon_svg(text).is_some() {
        return Ok(text.into());
    }
    picture(text).map_err(|error| {
        format!("an icon is pack:name such as ph-bold:play, or a picture file: {error}")
    })
}

/// With the defaults of all settings, as the window does it.
fn fresh(info: &ActionInfo) -> Item {
    // Code in the settings needs permission. The example of a new widget is not in there, so it
    // runs at once.
    let with_default = info.fields.iter().filter(|field| {
        let is_code = matches!(field.kind, FieldKind::Code { .. });
        !is_code && !field.in_new().is_null()
    });
    let settings = with_default.map(|field| (field.key.clone(), field.in_new().clone()));
    Item {
        id: new_id(),
        action: info.id.clone(),
        settings: Value::Object(settings.collect()),
        look: Look::default(),
        extras: Vec::new(),
        menu: None,
        links: Vec::new(),
        size: usrdeck_core::span::KeySize::default(),
    }
}

/// `action` is only used when nothing is known about it.
pub fn new_item(info: Option<&ActionInfo>, action: &str, new: &New) -> Result<Item, String> {
    let mut item = match info {
        Some(info) => fresh(info),
        None => Item {
            id: new_id(),
            action: action.into(),
            settings: Value::Null,
            look: Look::default(),
            extras: Vec::new(),
            menu: None,
            links: Vec::new(),
            size: usrdeck_core::span::KeySize::default(),
        },
    };
    change_settings(&mut item, info, &new.settings, &[], new.unchecked)?;
    change_look(&mut item.look, &new.look, &[])?;
    Ok(item)
}

pub fn suggested(hint: &MenuHint, actions: &[ActionInfo]) -> Menu {
    let button = |suggestion: &Suggestion| {
        let info = actions.iter().find(|info| info.id == suggestion.action);
        let mut item = info.map_or_else(
            || Item {
                id: new_id(),
                action: suggestion.action.clone(),
                settings: Value::Null,
                look: Look::default(),
                extras: Vec::new(),
                menu: None,
                links: Vec::new(),
                size: usrdeck_core::span::KeySize::default(),
            },
            fresh,
        );
        if !suggestion.settings.is_null() {
            item.settings = suggestion.settings.clone();
        }
        item.look.title = Some(suggestion.title.clone());
        item.look.icon = Some(suggestion.icon.clone());
        Some(Box::new(item))
    };
    Menu {
        left: button(&hint.left),
        right: button(&hint.right),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info() -> ActionInfo {
        let field = |key: &str, default: Value, kind: Value| {
            let mut field = kind;
            field["key"] = key.into();
            field["label"] = key.into();
            field["default"] = default;
            field
        };
        serde_json::from_value(json!({
            "id": "test/one", "name": "One", "category": "Test", "icon": "", "places": ["key"],
            "fields": [
                field("step", json!(1), json!({"type": "number", "min": 1, "max": 9, "step": 1})),
                field("on", json!(false), json!({"type": "switch"})),
                field("kind", Value::Null, json!({"type": "choice", "options": [
                    {"value": "a", "label": "First"}, {"value": 2, "label": "Second"}
                ]})),
                field("keys", Value::Null, json!({"type": "shortcut"})),
            ]
        }))
        .unwrap()
    }

    fn pairs(all: &[(&str, &str)]) -> Vec<Pair> {
        let owned = |(name, value): &(&str, &str)| ((*name).into(), (*value).into());
        all.iter().map(owned).collect()
    }

    #[test]
    fn settings_are_checked() {
        let info = info();
        let mut item = fresh(&info);
        assert_eq!(item.settings, json!({"step": 1, "on": false}));
        let mut set = |all: &[(&str, &str)], reset: &[String]| {
            change_settings(&mut item, Some(&info), &pairs(all), reset, false)
                .map(|()| item.settings.clone())
        };
        let all = [
            ("step", "5"),
            ("on", "yes"),
            ("kind", "second"),
            ("keys", "Ctrl + M"),
        ];
        let expected = json!({"step": 5, "on": true, "kind": 2, "keys": "ctrl+m"});
        assert_eq!(set(&all, &[]).unwrap(), expected);
        assert_eq!(
            set(&[("step", "10")], &[]).unwrap_err(),
            "step takes 1 to 9, not 10"
        );
        assert_eq!(
            set(&[("kind", "c")], &[]).unwrap_err(),
            "kind takes a, 2, not c"
        );
        let error = set(&[("steps", "1")], &[]).unwrap_err();
        assert_eq!(
            error,
            "One has no setting steps. It has step, on, kind, keys"
        );
        let after = set(&[], &["step".into(), "kind".into()]).unwrap();
        assert_eq!(after, json!({"step": 1, "on": true, "keys": "ctrl+m"}));
    }

    #[test]
    fn unknown_actions_need_a_word_more() {
        let mut item = fresh(&info());
        let step = pairs(&[("a", "[1]"), ("b", "text")]);
        assert!(change_settings(&mut item, None, &step, &[], false).is_err());
        change_settings(&mut item, None, &step, &[], true).unwrap();
        assert_eq!(item.settings["a"], json!([1]));
        assert_eq!(item.settings["b"], "text");
    }

    #[test]
    fn looks_are_checked() {
        let mut look = Look::default();
        let good = [
            ("title", "Two\\nlines"),
            ("icon", "ph-bold:play"),
            ("color", "#F0a"),
            ("icon-color", "#112233"),
            ("hide-title", "on"),
        ];
        change_look(&mut look, &pairs(&good), &[]).unwrap();
        assert_eq!(look.title.as_deref(), Some("Two\nlines"));
        assert_eq!(look.color.as_deref(), Some("#ff00aa"));
        assert_eq!(look.icon_color.as_deref(), Some("#112233"));
        for wrong in [
            ("color", "red"),
            ("icon", "play"),
            ("hide-title", "x"),
            ("size", "1"),
        ] {
            assert!(change_look(&mut look, &pairs(&[wrong]), &[]).is_err());
        }
        let all = LOOKS.map(String::from);
        change_look(&mut look, &[], &all).unwrap();
        assert!(look.is_empty());
    }
}
