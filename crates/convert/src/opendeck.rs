// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Profiles of OpenDeck and mandoDeck, which use the same files. One file is one page.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use usrdeck_core::model::{FORMAT, Item, Look, Page, Profile};
use usrdeck_pictures::Store;

use crate::pictures::{self, LARGEST, Pictures};
use crate::{Imported, Report, foreign, known, new_id, write_file};

const FOLDER: &str = ".sdPlugin";
/// Steps of a multi action.
const CHILDREN: &str = "opendeck:children";
/// A Stream Deck + has eight. More only when they are used.
const KEYS: usize = 8;
const DIALS: usize = 4;

pub fn read(value: &Value, path: &Path, pictures: &mut Pictures) -> Result<Imported, String> {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let folders = Folders::new(path);
    let mut page = Page {
        id: new_id(),
        ..Page::default()
    };
    let list = |key: &str| value[key].as_array().map_or(&[][..], Vec::as_slice);
    for (at, slot) in list("keys").iter().enumerate() {
        if let (Ok(at), Some(item)) = (u8::try_from(at), item(slot, at, &folders, pictures)) {
            page.keys.insert(at, item);
        }
    }
    for (at, slot) in list("sliders").iter().enumerate() {
        if let (Ok(at), Some(item)) = (u8::try_from(at), item(slot, at, &folders, pictures)) {
            page.strip.push(foreign::widget(at, item));
        }
    }
    if list("infobars").iter().any(|bar| !bar.is_null()) {
        pictures.note("Left out an info bar.");
    }
    Ok(Imported {
        profiles: vec![Profile {
            format: FORMAT,
            id: new_id(),
            name: name.into_owned(),
            pages: vec![page],
            pinned: Page::default(),
            soundboards: Vec::new(),
        }],
        notes: Vec::new(),
    })
}

fn item(slot: &Value, at: usize, folders: &Folders, pictures: &mut Pictures) -> Option<Item> {
    let action = &slot["action"];
    let id = action["uuid"].as_str()?;
    let plugin = action["plugin"].as_str()?;
    let plugin = plugin.strip_suffix(FOLDER).unwrap_or(plugin);
    let states = slot["states"].as_array().map_or(&[][..], Vec::as_slice);
    let current = slot["current_state"].as_u64().unwrap_or(0) as usize;
    let current = if current < states.len() { current } else { 0 };
    let state = states.get(current).unwrap_or(&Value::Null);
    let mut settings = slot["settings"].clone();
    if slot["children"].as_array().is_some_and(|it| !it.is_empty()) {
        let name = action["name"].as_str().unwrap_or(id);
        pictures.note(&format!(
            "{name} has steps, which usrdeck keeps but cannot run."
        ));
        foreign::keep(&mut settings, CHILDREN, slot["children"].clone());
    }
    let usual = &action["states"][current];
    let image = foreign::text(&state["image"]).filter(|image| {
        // The picture of the action itself. The plugin brings it.
        Some(image.as_str()) != usual["image"].as_str()
            && Some(image.as_str()) != action["icon"].as_str()
    });
    let controller = slot["context"].as_str().map(str::to_owned);
    let controller = controller.unwrap_or_else(|| format!("Keypad.{at}.0"));
    let icon = image.and_then(|image| {
        if image.starts_with("data:") {
            return pictures.add_address(&image);
        }
        let bytes = folders.picture(&image, &controller);
        if bytes.is_none() {
            pictures.note("Left out pictures that are not where the profile says.");
        }
        pictures.add(&bytes?)
    });
    let title = foreign::text(&state["text"]);
    let title = title.filter(|title| Some(title.as_str()) != usual["text"].as_str());
    let (action, settings) = known::from_opendeck(id, &settings)
        .unwrap_or_else(|| (foreign::action_id(plugin, id), settings));
    Some(Item {
        id: new_id(),
        action,
        settings,
        extras: Vec::new(),
        menu: None,
        links: Vec::new(),
        size: usrdeck_core::span::KeySize::default(),
        look: Look {
            title,
            icon,
            color: foreign::color(&state["colour"], "#ffffff"),
            background: foreign::color(&state["background_colour"], "#000000"),
            hide_title: state["show"] == false,
            ..Look::default()
        },
    })
}

/// Where a profile keeps its pictures. They are named from the settings folder, or lie in
/// `images/<device>/<profile>/<place>`.
struct Folders {
    config: Option<PathBuf>,
    images: PathBuf,
}

impl Folders {
    fn new(path: &Path) -> Self {
        let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let profiles = path.ancestors().find(|folder| folder.ends_with("profiles"));
        let inside = profiles.and_then(|profiles| path.strip_prefix(profiles).ok());
        let images = inside.unwrap_or(Path::new("")).with_extension("");
        Self {
            config: profiles.and_then(Path::parent).map(Path::to_path_buf),
            images: Path::new("images").join(images),
        }
    }

    /// Only from the settings folder, because a profile can come from anybody.
    fn picture(&self, image: &str, place: &str) -> Option<Vec<u8>> {
        let config = self.config.as_ref()?;
        let places = [
            config.join(image),
            config.join(&self.images).join(place).join(image),
        ];
        let found = places.iter().filter_map(|path| path.canonicalize().ok());
        let mut found = found.filter(|path| path.starts_with(config) && path.is_file());
        crate::read_file(&found.next()?, LARGEST).ok()
    }
}

pub fn write(profile: &Profile, path: &Path, store: &Store) -> Result<Report, String> {
    let mut report = Report::default();
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    // Looks at all files before it writes the first one.
    for number in 1..=profile.pages.len() {
        if number == 1 {
            report.files.push(path.to_path_buf());
            continue;
        }
        let path = path.with_file_name(format!("{stem} {number}.json"));
        if path.exists() {
            return Err(format!("{} exists already", path.display()));
        }
        report.files.push(path);
    }
    if profile.pages.len() > 1 {
        let note = "A profile has one page there, so every page is a file of its own.";
        report.notes.push(note.into());
    }
    let pages = foreign::plain_pages(profile, &mut report.notes);
    for (page, path) in pages.iter().zip(&report.files) {
        let keys = page.keys.iter().map(|(at, item)| (*at, item));
        let dials = foreign::dials(page, &mut report.notes);
        let value = json!({
            "keys": slots(keys, KEYS, "Keypad", &mut report.notes, store),
            "sliders": slots(dials.into_iter(), DIALS, "Encoder", &mut report.notes, store),
            "infobars": [],
        });
        let text = serde_json::to_string_pretty(&value).map_err(|error| error.to_string())?;
        write_file(path, text.as_bytes())?;
    }
    Ok(report)
}

fn slots<'a>(
    items: impl Iterator<Item = (u8, &'a Item)>,
    least: usize,
    controller: &str,
    notes: &mut Vec<String>,
    store: &Store,
) -> Vec<Value> {
    let mut slots = vec![Value::Null; least];
    for (at, item) in items {
        let at = usize::from(at);
        if slots.len() <= at {
            slots.resize(at + 1, Value::Null);
        }
        slots[at] = slot(item, at, controller, notes, store);
    }
    slots
}

fn slot(item: &Item, at: usize, controller: &str, notes: &mut Vec<String>, store: &Store) -> Value {
    let mut settings = item.settings.clone();
    let children = foreign::kept(&mut settings, CHILDREN).unwrap_or(Value::Null);
    let (plugin, action, settings) = match known::to_opendeck(item) {
        Some((action, settings)) => (known::OPENDECK_PLUGIN.into(), action.to_string(), settings),
        None => {
            let (plugin, action) = foreign::plugin_and_action(&item.action, notes);
            (plugin, action, settings)
        }
    };
    let look = &item.look;
    let image = match look
        .icon
        .as_deref()
        .map(|icon| (icon, pictures::load_plain(icon, store)))
    {
        None => String::new(),
        Some((_, Some(Ok(bytes)))) => pictures::to_address(&bytes).unwrap_or_default(),
        Some((_, Some(Err(error)))) => {
            notes.push(format!("Left out a picture: {error}"));
            String::new()
        }
        Some((icon, None)) => {
            notes.push(format!(
                "Left out the icon {icon}: only pictures can be taken along."
            ));
            String::new()
        }
    };
    let state = |text: &str, image: &str| {
        json!({
            "name": "",
            "image": image,
            "image_override": null,
            "image_scale": 100,
            "text": text,
            "text_override": null,
            "show": !look.hide_title,
            "alignment": "bottom",
            "family": "Liberation Sans",
            "style": "Regular",
            "size": 16,
            "underline": false,
            "colour": look.color.as_deref().unwrap_or("#ffffff"),
            "background_colour": look.background.as_deref().unwrap_or("#000000"),
            "stroke_colour": "#000000",
            "stroke_size": 3,
        })
    };
    let title = known::title(item).unwrap_or_default();
    json!({
        "action": {
            "name": action.rsplit('.').next().unwrap_or(&action),
            "uuid": action,
            "plugin": format!("{plugin}{FOLDER}"),
            "tooltip": "",
            "icon": "",
            "controllers": [controller],
            "disable_automatic_states": false,
            "encoder": null,
            "property_inspector": "",
            "supported_in_multi_actions": true,
            "visible_in_action_list": true,
            "states": [state("", "")],
        },
        "context": format!("{controller}.{at}.0"),
        "states": [state(title, &image)],
        "current_state": 0,
        "settings": if settings.is_null() { json!({}) } else { settings },
        "children": children,
    })
}
