// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Reads `plugin.toml` and `widget.toml`. Nothing here starts a program.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use usrdeck_core::action::{ActionInfo, Field, Place};

use crate::folder::check_id;
use crate::plugin::{inside, installed, is_program, web_helper};
use crate::program::Launch;

const MAX_FILE: u64 = 256 * 1024;
pub const MAX_ACTIONS: usize = 200;
const PLAIN_ICON: &str = "ph-bold:puzzle-piece";

/// A native plugin or an HTML widget, ready to run.
#[derive(Debug)]
pub struct Plugin {
    pub name: String,
    pub version: String,
    pub author: String,
    pub actions: Vec<ActionInfo>,
    pub launch: Launch,
    /// Runs also while nothing of it is on the deck.
    pub is_always_on: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PluginFile {
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    author: String,
    #[serde(default, rename = "description")]
    _description: String,
    #[serde(default, rename = "homepage")]
    _homepage: String,
    command: Vec<String>,
    #[serde(default)]
    start: Start,
    #[serde(default)]
    actions: Vec<ActionFile>,
}

#[derive(Default, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Start {
    #[default]
    WhenShown,
    Always,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ActionFile {
    id: String,
    name: String,
    #[serde(default)]
    note: String,
    icon: Option<String>,
    places: Vec<Place>,
    #[serde(default = "usual_width")]
    width: u32,
    #[serde(default)]
    fields: Vec<Field>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WidgetFile {
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    description: String,
    #[serde(default, rename = "homepage")]
    _homepage: String,
    icon: Option<String>,
    #[serde(default = "on_the_strip")]
    places: Vec<Place>,
    #[serde(default = "usual_width")]
    width: u32,
    #[serde(default = "usual_rate")]
    frames_per_second: u32,
    /// Servers that the page may talk to.
    #[serde(default)]
    network: Vec<String>,
    #[serde(default)]
    fields: Vec<Field>,
}

fn usual_width() -> u32 {
    200
}

fn usual_rate() -> u32 {
    30
}

fn on_the_strip() -> Vec<Place> {
    vec![Place::Strip]
}

pub fn read_file(path: &Path) -> Result<String, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let info = fs::metadata(path).map_err(|_| format!("There is no {name}"))?;
    if !info.is_file() || info.len() > MAX_FILE {
        return Err(format!("{name} is too big"));
    }
    fs::read_to_string(path).map_err(|error| format!("{name}: {error}"))
}

fn read_toml<T: DeserializeOwned>(folder: &Path, name: &str) -> Result<T, String> {
    let text = read_file(&folder.join(name))?;
    toml::from_str(&text).map_err(|error| format!("{name}: {}", error.to_string().trim_end()))
}

/// `pack:name` stays, a file of the plugin gets its whole path.
pub fn icon(folder: &Path, icon: &str) -> Option<String> {
    if icon.contains(':') {
        return Some(icon.into());
    }
    inside(folder, icon).map(|path| path.to_string_lossy().into_owned())
}

pub fn plugin(folder: &Path, id: &str) -> Result<Plugin, String> {
    let file: PluginFile = read_toml(folder, "plugin.toml")?;
    let mut actions = Vec::new();
    for action in file.actions {
        let icon_name = action.icon.as_deref().unwrap_or(PLAIN_ICON);
        actions.push(ActionInfo {
            id: action.id,
            name: action.name,
            category: file.name.clone(),
            note: action.note,
            icon: icon(folder, icon_name).ok_or_else(|| format!("There is no {icon_name}"))?,
            places: action.places,
            width: action.width,
            fields: action.fields,
            settings_page: None,
            help: None,
            menu: None,
        });
    }
    let (program, arguments) = file.command.split_first().ok_or("The command is empty")?;
    let program = if program.contains('/') {
        inside(folder, program)
            .filter(|path| is_program(path))
            .ok_or_else(|| format!("{program} is missing or not executable"))?
    } else {
        installed(program).ok_or_else(|| format!("{program} is not installed"))?
    };
    Ok(Plugin {
        name: file.name,
        version: file.version,
        author: file.author,
        actions: check_actions(id, actions)?,
        launch: Launch {
            program,
            arguments: arguments.iter().map(Into::into).collect(),
            folder: folder.into(),
            is_talking: true,
            ..Launch::default()
        },
        is_always_on: file.start == Start::Always,
    })
}

/// Adds the name of the plugin to ids without one. Actions of others are refused.
pub fn check_actions(id: &str, mut actions: Vec<ActionInfo>) -> Result<Vec<ActionInfo>, String> {
    if actions.len() > MAX_ACTIONS {
        return Err(format!("More than {MAX_ACTIONS} actions"));
    }
    let mut seen = HashSet::new();
    for action in &mut actions {
        let own = match action.id.split_once('/') {
            Some((plugin, _)) if plugin != id => {
                return Err(format!(
                    "The action {} belongs to another plugin",
                    action.id
                ));
            }
            Some((_, own)) => own.to_owned(),
            None => action.id.clone(),
        };
        check_id(&own)?;
        if !seen.insert(own.clone()) {
            return Err(format!("There are two actions called {own}"));
        }
        action.id = format!("{id}/{own}");
        action.width = action.width.clamp(20, 4000);
        action.settings_page = None;
    }
    Ok(actions)
}

pub fn widget(folder: &Path, id: &str) -> Result<Plugin, String> {
    let file: WidgetFile = read_toml(folder, "widget.toml")?;
    inside(folder, "index.html").ok_or("There is no index.html")?;
    if !(1..=60).contains(&file.frames_per_second) {
        return Err("widget.toml: frames_per_second goes from 1 to 60".into());
    }
    for server in &file.network {
        check_server(server)?;
    }
    let defaults: Map<String, Value> = file
        .fields
        .iter()
        .filter(|field| !field.default.is_null())
        .map(|field| (field.key.clone(), field.default.clone()))
        .collect();
    let icon_name = file.icon.as_deref().unwrap_or(PLAIN_ICON);
    let action = ActionInfo {
        id: "widget".into(),
        name: file.name.clone(),
        category: "HTML widgets".into(),
        note: file.description,
        icon: icon(folder, icon_name).ok_or_else(|| format!("There is no {icon_name}"))?,
        places: file.places,
        width: file.width,
        fields: file.fields,
        settings_page: None,
        help: None,
        menu: None,
    };
    let start = json!({
        "mode": "widget",
        "id": id,
        "folder": folder,
        "frames_per_second": file.frames_per_second,
        "network": file.network,
        "defaults": defaults,
    });
    Ok(Plugin {
        name: file.name,
        version: file.version,
        author: file.author,
        actions: check_actions(id, vec![action])?,
        launch: Launch {
            program: web_helper()?,
            folder: folder.into(),
            environment: offscreen(),
            is_talking: true,
            first_line: Some(start.to_string()),
            ..Launch::default()
        },
        is_always_on: false,
    })
}

/// Pages without a window are drawn by the processor. Without the drivers of the graphics card
/// they start faster and take 100 MB less.
pub fn offscreen() -> Vec<(&'static str, String)> {
    vec![
        ("GSK_RENDERER", "cairo".into()),
        ("GDK_DISABLE", "gl,egl,glx,vulkan,dmabuf".into()),
        ("__EGL_VENDOR_LIBRARY_FILENAMES", "/dev/null".into()),
    ]
}

/// It goes into a rule for the browser engine, so it can only be a name.
fn check_server(server: &str) -> Result<(), String> {
    let name = server.strip_prefix("*.").unwrap_or(server);
    let (name, port) = name.split_once(':').unwrap_or((name, "443"));
    let is_name = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
    if server == "*" || (is_name && port.parse::<u16>().is_ok()) {
        Ok(())
    } else {
        Err(format!(
            "widget.toml: {server:?} is not the name of a server"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(id: &str) -> ActionInfo {
        let action = json!({"id": id, "name": "A", "category": "", "icon": "", "places": ["key"]});
        serde_json::from_value(action).unwrap()
    }

    #[test]
    fn actions_stay_with_their_plugin() {
        let ids = |list: Vec<ActionInfo>| list.into_iter().map(|a| a.id).collect::<Vec<_>>();
        let good = check_actions("mine", vec![action("a"), action("mine/b")]).unwrap();
        assert_eq!(ids(good), ["mine/a", "mine/b"]);
        assert!(check_actions("mine", vec![action("builtin/clock")]).is_err());
        assert!(check_actions("mine", vec![action("mine/b/c")]).is_err());
        assert!(check_actions("mine", vec![action("a"), action("mine/a")]).is_err());
        assert!(check_actions("mine", vec![action("")]).is_err());
    }

    #[test]
    fn servers_are_names() {
        for good in ["*", "example.org", "*.example.org", "localhost:8080"] {
            assert!(check_server(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "a b",
            "a; script-src *",
            "https://a.org",
            "a:b",
            "'self'",
        ] {
            assert!(check_server(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_typing_error_is_shown() {
        let error = toml::from_str::<PluginFile>("name = 'A'\ncommand = ['a']\nautor = 'B'")
            .err()
            .unwrap();
        assert!(error.to_string().contains("autor"));
    }
}
