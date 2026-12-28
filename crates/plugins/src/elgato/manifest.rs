// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Reads `manifest.json` and finds out how to start the plugin.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use usrdeck_core::action::{ActionInfo, Place};

use super::pictures;
use crate::manifest::read_file;
use crate::plugin::{inside, installed, is_program, web_helper};

const WIDTH: u32 = 200;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Manifest {
    pub name: String,
    pub version: String,
    pub author: String,
    category: String,
    icon: String,
    code_path: String,
    code_path_win: Option<String>,
    /// This and `code_paths` are not in the documentation of Elgato, but plugins for Linux have one
    /// of the two.
    code_path_lin: Option<String>,
    code_paths: BTreeMap<String, String>,
    property_inspector_path: Option<String>,
    default_window_size: Option<(i32, i32)>,
    pub actions: Vec<Action>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Action {
    #[serde(rename = "UUID")]
    pub uuid: String,
    pub name: String,
    icon: String,
    tooltip: String,
    property_inspector_path: Option<String>,
    controllers: Option<Vec<String>>,
    visible_in_actions_list: Option<bool>,
    pub disable_automatic_states: bool,
    pub states: Vec<State>,
    pub encoder: Option<Encoder>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct State {
    pub image: String,
    pub title: String,
    pub show_title: Option<bool>,
    pub title_alignment: String,
    pub title_color: String,
    pub font_size: FontSize,
    pub font_style: String,
}

/// Old plugins write the number as text.
#[derive(Debug, Default, Deserialize)]
#[serde(untagged)]
pub enum FontSize {
    Number(f32),
    Text(String),
    #[default]
    None,
}

impl FontSize {
    pub fn get(&self) -> Option<f32> {
        let size = match self {
            Self::Number(size) => *size,
            Self::Text(size) => size.parse().ok()?,
            Self::None => return None,
        };
        (1.0..=100.0).contains(&size).then_some(size)
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Encoder {
    #[serde(rename = "Icon")]
    pub icon: String,
    pub background: String,
    pub layout: String,
}

impl Action {
    pub fn is_for(&self, place: Place) -> bool {
        let name = match place {
            Place::Key => "Keypad",
            Place::Dial | Place::Strip => "Encoder",
        };
        match &self.controllers {
            Some(controllers) => controllers.iter().any(|controller| controller == name),
            None => place == Place::Key,
        }
    }

    pub fn icon<'a>(&'a self, plugin: &'a Manifest) -> &'a str {
        if self.icon.is_empty() {
            &plugin.icon
        } else {
            &self.icon
        }
    }

    /// The HTML file with the settings.
    pub fn page(&self, plugin: &Manifest, folder: &Path) -> Option<PathBuf> {
        let path = match &self.property_inspector_path {
            Some(path) => path,
            None => plugin.property_inspector_path.as_ref()?,
        };
        if path.is_empty() {
            return None;
        }
        inside(folder, path).filter(|path| path.is_file())
    }
}

impl Manifest {
    pub fn window_size(&self) -> (i32, i32) {
        let (width, height) = self.default_window_size.unwrap_or((500, 650));
        (width.clamp(200, 2000), height.clamp(200, 2000))
    }
}

/// What runs the plugin. The arguments of the protocol come after these.
#[derive(Clone, Debug, PartialEq)]
pub enum Runner {
    Program(PathBuf, Vec<PathBuf>),
    Wine(PathBuf, PathBuf),
    Page(PathBuf, PathBuf),
}

pub fn read(folder: &Path) -> Result<Manifest, String> {
    let text = read_file(&folder.join("manifest.json"))?;
    let mut manifest: Manifest = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|error| format!("manifest.json: {error}"))?;
    manifest.actions.retain(|action| !action.uuid.is_empty());
    if manifest.actions.is_empty() {
        return Err("manifest.json has no actions".into());
    }
    Ok(manifest)
}

pub fn runner(manifest: &Manifest, folder: &Path) -> Result<Runner, String> {
    let (system, code_path) = if cfg!(windows) {
        ("pc-windows-msvc", &manifest.code_path_win)
    } else {
        ("unknown-linux-gnu", &manifest.code_path_lin)
    };
    let target = format!("{}-{system}", std::env::consts::ARCH);
    let name = manifest
        .code_paths
        .get(&target)
        .or(code_path.as_ref())
        .unwrap_or(&manifest.code_path);
    if name.is_empty() {
        return Err(format!(
            "The plugin has no program for {}",
            if cfg!(windows) { "Windows" } else { "Linux" }
        ));
    }
    let path = inside(folder, name).filter(|path| path.is_file());
    let path = path.ok_or_else(|| format!("{name} is missing in the plugin"))?;
    let ending = path.extension().unwrap_or_default().to_ascii_lowercase();
    match ending.to_str().unwrap_or_default() {
        "js" | "mjs" | "cjs" => {
            let node = installed("node").ok_or("The plugin needs Node.js, which is missing")?;
            Ok(Runner::Program(node, vec![path]))
        }
        "htm" | "html" => Ok(Runner::Page(web_helper()?, path)),
        "exe" if !cfg!(windows) => {
            let wine = installed("wine");
            let wine =
                wine.ok_or("This is a plugin for Windows. It needs Wine, which is missing")?;
            Ok(Runner::Wine(wine, path))
        }
        _ if is_program(&path) => Ok(Runner::Program(path, Vec::new())),
        _ if cfg!(windows) => Err(format!("{name} is not a program for Windows")),
        _ => Err(format!("{name} is not executable")),
    }
}

/// On Windows nobody should add an action whose settings are out of reach without knowing it.
fn note(action: &Action, manifest: &Manifest, folder: &Path) -> String {
    let tooltip = action.tooltip.trim();
    if !cfg!(windows) || action.page(manifest, folder).is_none() {
        return tooltip.into();
    }
    let hint = "Its settings open in a window of its own, which does not work on Windows yet.";
    match tooltip.chars().last() {
        None => hint.into(),
        Some('.' | '!' | '?') => format!("{tooltip} {hint}"),
        Some(_) => format!("{tooltip}. {hint}"),
    }
}

pub fn actions(manifest: &Manifest, folder: &Path, id: &str) -> Vec<ActionInfo> {
    let category = Some(&manifest.category)
        .filter(|category| !category.is_empty())
        .unwrap_or(&manifest.name);
    let shown = manifest
        .actions
        .iter()
        .filter(|action| action.visible_in_actions_list != Some(false));
    shown
        .map(|action| ActionInfo {
            id: format!("{id}/{}", action.uuid),
            name: action.name.clone(),
            category: category.clone(),
            note: note(action, manifest, folder),
            icon: pictures::file(folder, action.icon(manifest)).unwrap_or_default(),
            places: [Place::Key, Place::Dial, Place::Strip]
                .into_iter()
                .filter(|place| action.is_for(*place))
                .collect(),
            width: WIDTH,
            fields: Vec::new(),
            help: None,
            menu: None,
            ignores_press: false,
            turns_pressed: false,
            // Without the helper there is no window for it.
            settings_page: action
                .page(manifest, folder)
                .filter(|_| !cfg!(windows))
                .map(|path| path.to_string_lossy().into_owned()),
        })
        .filter(|action| !action.places.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_know_where_they_fit() {
        let text = r#"{"Name": "A", "Actions": [
            {"UUID": "a.key", "Name": "Key", "States": [{"FontSize": "9"}]},
            {"UUID": "a.dial", "Name": "Dial", "Controllers": ["Encoder"]},
            {"UUID": "a.other", "Name": "Other", "Controllers": ["Neo"]},
            {"UUID": "a.hidden", "Name": "Hidden", "VisibleInActionsList": false}]}"#;
        let manifest: Manifest = serde_json::from_str(text).unwrap();
        assert_eq!(manifest.actions[0].states[0].font_size.get(), Some(9.0));
        let list = actions(&manifest, Path::new("/nowhere"), "a");
        let places: Vec<_> = list
            .iter()
            .map(|a| (a.id.as_str(), &a.places[..]))
            .collect();
        assert_eq!(
            places,
            [
                ("a/a.key", &[Place::Key][..]),
                ("a/a.dial", &[Place::Dial, Place::Strip][..]),
            ]
        );
    }
}
