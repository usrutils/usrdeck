// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Reads `plugin.toml` and `widget.toml`. Nothing here starts a program.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use usrdeck_core::action::{ActionInfo, Field, Place, PressesTwice};
use usrdeck_core::api::Api;
use usrdeck_core::block::ConditionInfo;
use usrdeck_core::grant::Permission;
use usrdeck_core::ipc::PluginKind;
use usrdeck_core::soundboard;

use crate::elgato;
use crate::folder::check_id;
use crate::plugin::{inside, installed, own_program, web_helper};
use crate::program::Launch;
use crate::system;

const MAX_FILE: u64 = 256 * 1024;
pub const MAX_ACTIONS: usize = 200;
/// The provider of the widget "Custom".
pub const CUSTOM: &str = "web";
const PLAIN_ICON: &str = "ph-bold:puzzle-piece";

/// A native plugin or an HTML widget, ready to run.
#[derive(Debug)]
pub struct Plugin {
    pub name: String,
    pub version: String,
    pub author: String,
    pub actions: Vec<ActionInfo>,
    pub conditions: Vec<ConditionInfo>,
    pub launch: Launch,
    /// Runs also while nothing of it is on the deck.
    pub is_always_on: bool,
    /// The program is `usrdeck-web`, which says truthfully which page asks for something.
    pub is_web: bool,
    pub wants: Vec<Permission>,
    pub apis: Vec<Api>,
}

/// What the files of a plugin say about it. Nothing here starts a program.
#[derive(Debug, Default)]
pub struct About {
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub wants: Vec<Permission>,
    pub apis: Vec<Api>,
    /// Why it would not run on this computer as it is.
    pub problem: Option<String>,
}

/// Fails when the files are wrong, whatever is on this computer.
pub fn about(kind: PluginKind, folder: &Path, id: &str) -> Result<About, String> {
    let mut about = match kind {
        PluginKind::Web => {
            let file: WidgetFile = read_toml(folder, "widget.toml")?;
            About {
                description: file.description,
                problem: widget(folder, id).err(),
                name: file.name,
                version: file.version,
                author: file.author,
                wants: in_order(file.wants),
                apis: Vec::new(),
            }
        }
        PluginKind::Native => {
            let file: PluginFile = read_toml(folder, "plugin.toml")?;
            About {
                problem: plugin(folder, id).err(),
                name: file.name,
                version: file.version,
                author: file.author,
                description: file.description,
                wants: in_order(file.wants),
                apis: with_soundboard(file.apis, file.soundboard),
            }
        }
        PluginKind::Elgato => {
            let file = elgato::manifest::read(folder)?;
            let problem = elgato::manifest::runner(&file, folder).err();
            if problem.as_deref() == Some(elgato::manifest::PROTECTED) {
                return Err(elgato::manifest::PROTECTED.into());
            }
            About {
                name: file.name,
                version: file.version,
                author: file.author,
                problem,
                ..About::default()
            }
        }
        PluginKind::BuiltIn => return Err("It comes with usrdeck".into()),
    };
    if about.name.trim().is_empty() {
        about.name = id.into();
    }
    Ok(about)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PluginFile {
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    description: String,
    #[serde(default, rename = "homepage")]
    _homepage: String,
    command: Vec<String>,
    #[serde(default)]
    start: Start,
    #[serde(default)]
    actions: Vec<ActionFile>,
    /// For if blocks.
    #[serde(default)]
    conditions: Vec<ConditionFile>,
    #[serde(default)]
    wants: Vec<Permission>,
    /// What it offers to pages and other plugins.
    #[serde(default, rename = "api")]
    apis: Vec<Api>,
    /// It offers the functions in `core::soundboard`.
    #[serde(default)]
    soundboard: bool,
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
    ignores_press: bool,
    #[serde(default)]
    turns_pressed: bool,
    #[serde(default)]
    presses_twice: Option<PressesTwice>,
    #[serde(default)]
    fields: Vec<Field>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConditionFile {
    id: String,
    name: String,
    #[serde(default)]
    note: String,
    icon: Option<String>,
    #[serde(default)]
    sentence: String,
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
    #[serde(default)]
    ignores_press: bool,
    #[serde(default = "usual_rate")]
    frames_per_second: u32,
    #[serde(default)]
    wants: Vec<Permission>,
    /// From before there was `wants`.
    network: Option<Vec<String>>,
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
            ignores_press: action.ignores_press,
            turns_pressed: action.turns_pressed,
            presses_twice: action.presses_twice,
            spans_keys: false,
        });
    }
    let mut conditions = Vec::new();
    for condition in file.conditions {
        let icon_name = condition.icon.as_deref().unwrap_or(PLAIN_ICON);
        conditions.push(ConditionInfo {
            id: condition.id,
            name: condition.name,
            category: file.name.clone(),
            note: condition.note,
            icon: icon(folder, icon_name).ok_or_else(|| format!("There is no {icon_name}"))?,
            sentence: condition.sentence,
            fields: condition.fields,
            help: None,
        });
    }
    let (program, arguments) = file.command.split_first().ok_or("The command is empty")?;
    let program = if program.contains(std::path::is_separator) {
        own_program(folder, program).ok_or_else(|| format!("{program} {}", system::NO_PROGRAM))?
    } else {
        installed(program).ok_or_else(|| format!("{program} is not installed"))?
    };
    Ok(Plugin {
        name: file.name,
        version: file.version,
        author: file.author,
        actions: check_actions(id, actions)?,
        conditions: check_conditions(id, conditions)?,
        launch: Launch {
            program,
            arguments: arguments.iter().map(Into::into).collect(),
            folder: folder.into(),
            is_talking: true,
            ..Launch::default()
        },
        is_always_on: file.start == Start::Always,
        is_web: false,
        wants: in_order(file.wants),
        apis: with_soundboard(check_apis(file.apis)?, file.soundboard),
    })
}

fn in_order(mut wants: Vec<Permission>) -> Vec<Permission> {
    wants.sort();
    wants.dedup();
    wants
}

/// A plugin may list some of the functions itself, for a better note.
fn with_soundboard(mut apis: Vec<Api>, is_one: bool) -> Vec<Api> {
    for (name, note) in soundboard::APIS.iter().filter(|_| is_one) {
        if !apis.iter().any(|api| api.name == *name) {
            apis.push(Api {
                name: (*name).into(),
                note: (*note).into(),
            });
        }
    }
    apis
}

fn check_apis(apis: Vec<Api>) -> Result<Vec<Api>, String> {
    let mut seen = HashSet::new();
    for api in &apis {
        check_id(&api.name)?;
        // Pages have `usrdeck.plugins.<id>.on` for events.
        if api.name == "on" || api.name == "off" || !seen.insert(&api.name) {
            return Err(format!(
                "plugin.toml: the API cannot be called {:?}",
                api.name
            ));
        }
        if api.note.is_empty() {
            return Err(format!("plugin.toml: the API {} needs a note", api.name));
        }
    }
    Ok(apis)
}

/// The part of an id behind the name of the plugin, which can be left out.
fn own_name(id: &str, name: &str, what: &str) -> Result<String, String> {
    let own = match name.split_once('/') {
        Some((plugin, _)) if plugin != id => {
            return Err(format!("The {what} {name} belongs to another plugin"));
        }
        Some((_, own)) => own,
        None => name,
    };
    check_id(own)?;
    Ok(own.to_owned())
}

/// The same as `check_actions`.
pub fn check_conditions(
    id: &str,
    mut conditions: Vec<ConditionInfo>,
) -> Result<Vec<ConditionInfo>, String> {
    if conditions.len() > MAX_ACTIONS {
        return Err(format!("More than {MAX_ACTIONS} conditions"));
    }
    let mut seen = HashSet::new();
    for condition in &mut conditions {
        let own = own_name(id, &condition.id, "condition")?;
        if !seen.insert(own.clone()) {
            return Err(format!("There are two conditions called {own}"));
        }
        condition.id = format!("{id}/{own}");
    }
    Ok(conditions)
}

/// Adds the name of the plugin to ids without one. Actions of others are refused.
pub fn check_actions(id: &str, mut actions: Vec<ActionInfo>) -> Result<Vec<ActionInfo>, String> {
    if actions.len() > MAX_ACTIONS {
        return Err(format!("More than {MAX_ACTIONS} actions"));
    }
    let mut seen = HashSet::new();
    for action in &mut actions {
        let own = own_name(id, &action.id, "action")?;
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
    if file.network.is_some() {
        return Err("widget.toml: write servers into wants, as in \"network:example.org\"".into());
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
        ignores_press: file.ignores_press,
        turns_pressed: false,
        presses_twice: None,
        spans_keys: false,
    };
    let start = json!({
        "mode": "widget",
        "id": id,
        "folder": folder,
        "frames_per_second": file.frames_per_second,
        "defaults": defaults,
    });
    Ok(Plugin {
        name: file.name,
        version: file.version,
        author: file.author,
        actions: check_actions(id, vec![action])?,
        conditions: Vec::new(),
        launch: Launch {
            program: web_helper()?,
            folder: folder.into(),
            environment: offscreen(),
            is_talking: true,
            first_line: Some(start.to_string()),
            ..Launch::default()
        },
        is_always_on: false,
        is_web: true,
        wants: in_order(file.wants),
        apis: Vec::new(),
    })
}

/// What a new one starts with.
const HTML: &str = include_str!("custom/start.html");
const CSS: &str = include_str!("custom/start.css");
const JS: &str = include_str!("custom/start.js");
const CONDITION: &str = include_str!("custom/condition.js");

/// The widget with code in its settings. It is always there and needs no folder.
pub fn custom(folder: &Path) -> Result<Plugin, String> {
    let code = |key: &str, label: &str, language: &str, default: &str| {
        json!({
            "key": key, "label": label, "default": default,
            "type": "code", "language": language,
        })
    };
    let action = json!({
        "id": "custom",
        "name": "Custom",
        "category": "HTML widgets",
        "note": "Your own HTML, CSS and JavaScript",
        "icon": "ph-bold:code",
        "places": ["key", "strip", "dial"],
        "width": 200,
        "fields": [
            code("html", "HTML", "html", HTML),
            code("css", "CSS", "css", CSS),
            code("js", "JavaScript", "js", JS),
        ],
    });
    let action = serde_json::from_value(action).map_err(|error| error.to_string())?;
    // It runs in there, although it reads nothing from it.
    fs::create_dir_all(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let start = json!({
        "mode": "custom", "html": HTML, "css": CSS, "js": JS, "condition": CONDITION,
    });
    let condition = json!({
        "id": "code",
        "name": "JavaScript",
        "category": "Your own",
        "note": "Code that says whether it is true",
        "icon": "ph-bold:code",
        "sentence": "The code says yes",
        "fields": [code("js", "JavaScript", "js", CONDITION)],
        "help": "https://deck.usrutils.org/customize/html-widgets/#conditions",
    });
    let condition = serde_json::from_value(condition).map_err(|error| error.to_string())?;
    Ok(Plugin {
        name: "Custom".into(),
        version: String::new(),
        author: String::new(),
        actions: check_actions(CUSTOM, vec![action])?,
        conditions: check_conditions(CUSTOM, vec![condition])?,
        launch: Launch {
            program: web_helper()?,
            folder: folder.into(),
            environment: offscreen(),
            is_talking: true,
            first_line: Some(start.to_string()),
            ..Launch::default()
        },
        is_always_on: false,
        is_web: true,
        wants: Vec::new(),
        apis: Vec::new(),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn action(id: &str) -> ActionInfo {
        let action = json!({"id": id, "name": "A", "category": "", "icon": "", "places": ["key"]});
        serde_json::from_value(action).unwrap()
    }

    #[test]
    fn a_soundboard_offers_all_functions_once() {
        let own = Api {
            name: "sounds".into(),
            note: "My horns".into(),
        };
        let all = with_soundboard(vec![own.clone()], true);
        assert_eq!((all.len(), &all[0]), (soundboard::APIS.len(), &own));
        assert!(soundboard::is_offered(&all));
        assert_eq!(with_soundboard(vec![own.clone()], false), [own]);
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
    fn an_api_says_what_it_does() {
        let api = |name: &str, note: &str| Api {
            name: name.into(),
            note: note.into(),
        };
        assert!(check_apis(vec![api("set", "Sets"), api("get", "Gets")]).is_ok());
        assert!(check_apis(vec![api("set", "")]).is_err());
        assert!(check_apis(vec![api("on", "Turns it on")]).is_err());
        assert!(check_apis(vec![api("set", "Sets"), api("set", "Sets")]).is_err());
    }

    #[test]
    fn unknown_wishes_are_a_typing_error() {
        let error = toml::from_str::<PluginFile>("name = 'A'\ncommand = ['a']\nwants = ['sytem']");
        assert!(error.err().unwrap().to_string().contains("sytem"));
    }

    #[test]
    fn an_action_can_leave_its_key_free() {
        let text = "id = 'a'\nname = 'A'\nplaces = ['key']";
        let action = |text: &str| toml::from_str::<ActionFile>(text).ok().unwrap();
        assert!(!action(text).ignores_press);
        assert!(action(&format!("{text}\nignores_press = true")).ignores_press);
        let widget: WidgetFile = toml::from_str("name = 'A'\nignores_press = true").unwrap();
        assert!(widget.ignores_press);
    }

    #[test]
    fn a_typing_error_is_shown() {
        let error = toml::from_str::<PluginFile>("name = 'A'\ncommand = ['a']\nautor = 'B'")
            .err()
            .unwrap();
        assert!(error.to_string().contains("autor"));
    }
}
