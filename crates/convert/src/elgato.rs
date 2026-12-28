// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! `.streamDeckProfile` files, as versions 6 and 7 of Elgato's app write them. There is no public
//! description, so this follows files that people have published:
//!
//! ```text
//! package.json                                     version 7
//! Profiles/<ID>.sdProfile/manifest.json            name, deck and order of the pages
//! Profiles/<ID>.sdProfile/Profiles/<PAGE>/manifest.json
//! Profiles/<ID>.sdProfile/Profiles/<PAGE>/Images/
//! ```
//!
//! Version 6 has no `Profiles/` at the start. Keys are named `column,row`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read, Write};
use std::path::Path;

use serde_json::{Map, Value, json};
use usrdeck_core::model::{FORMAT, Item, Look, Page, Profile};
use usrdeck_pictures::Store;
use uuid::Uuid;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::pictures::{self, LARGEST, Pictures};
use crate::{Imported, Report, foreign, known, new_id, write_file};

const MOST_FILES: usize = 10_000;
const MOST_BYTES: u64 = 512 * 1024 * 1024;
/// Enough to see whether a file is a picture.
const START: u64 = 4096;
/// Of an original. It is kept much smaller.
const LARGEST_PICTURE: u64 = 128 * 1024 * 1024;
const MOST_PAGES: usize = 500;
/// Steps of a multi action or a stack of dials.
const STEPS: &str = "elgato:actions";
const MANIFEST: &str = "/manifest.json";

/// Decks and their keys in a row, by the number in the profile.
const DECKS: [(&str, u8); 6] = [
    ("20GBD", 4), // Stream Deck +
    ("20GBJ", 4), // Neo
    ("20GAA", 5),
    ("20GBA", 5), // MK.2
    ("20GAI", 3), // Mini
    ("20GAT", 8), // XL
];

pub fn read(bytes: Vec<u8>, pictures: &mut Pictures) -> Result<Imported, String> {
    let files = unpack(bytes, pictures)?;
    let mut imported = Imported::default();
    for (path, bytes) in &files {
        // Pages have a manifest too, but only the one of a profile has pages.
        let Some(folder) = path.strip_suffix(MANIFEST) else {
            continue;
        };
        if !folder.ends_with(".sdProfile") || imported.profiles.len() >= super::MOST_PROFILES {
            continue;
        }
        let manifest = parse(path, bytes)?;
        if manifest["Pages"].is_object() {
            let profile = profile(folder, &manifest, &files, pictures)?;
            imported.profiles.push(profile);
        }
    }
    if imported.profiles.is_empty() {
        return Err(
            "this file has no profile that usrdeck knows. Files of Elgato's app before \
                    version 6 have to be exported again with a newer one"
                .into(),
        );
    }
    Ok(imported)
}

/// Reads everything into memory and writes nothing, so the names in the file cannot reach any
/// other place. The sizes that the file claims are not trusted. Videos and other files that are no
/// pictures are not needed, and pictures that are too large do not stop the rest.
fn unpack(bytes: Vec<u8>, pictures: &mut Pictures) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let damaged = |error: &dyn std::fmt::Display| format!("this file is damaged: {error}");
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|error| damaged(&error))?;
    if archive.len() > MOST_FILES {
        return Err("this file has too many files in it".into());
    }
    let mut files = BTreeMap::new();
    let mut total = 0;
    let mut left_out = 0;
    for number in 0..archive.len() {
        let mut file = archive.by_index(number).map_err(|error| damaged(&error))?;
        if !file.is_file() {
            continue;
        }
        let name = file.name().map_err(|error| damaged(&error))?;
        let name = name.replace('\\', "/");
        if name.starts_with('/') || name.split('/').any(|part| part == "..") {
            return Err(format!("this file has a forbidden path in it: {name}"));
        }
        let mut content = Vec::new();
        let mut read = |content: &mut Vec<u8>, most: u64| {
            let part = file.by_ref().take(most).read_to_end(content);
            part.map_err(|error| damaged(&error))
        };
        if name.ends_with(".json") {
            read(&mut content, LARGEST + 1)?;
            total += content.len() as u64;
            if content.len() as u64 > LARGEST || total > MOST_BYTES {
                return Err("this file unpacks to more than a profile can have".into());
            }
        } else {
            read(&mut content, START)?;
            if pictures::kind(&content).is_none() {
                continue;
            }
            let most = LARGEST_PICTURE.min(MOST_BYTES.saturating_sub(total));
            read(&mut content, most)?;
            // What was read for nothing counts too, or a small file could keep us busy for long.
            total += content.len() as u64;
            if content.len() as u64 > most {
                left_out += 1;
                continue;
            }
        }
        files.insert(name, content);
    }
    if left_out > 0 {
        pictures.note(&format!(
            "Left out pictures that are too large: {left_out}."
        ));
    }
    Ok(files)
}

fn parse(path: &str, bytes: &[u8]) -> Result<Value, String> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    serde_json::from_slice(bytes).map_err(|error| format!("{path} is damaged: {error}"))
}

fn profile(
    folder: &str,
    manifest: &Value,
    files: &BTreeMap<String, Vec<u8>>,
    pictures: &mut Pictures,
) -> Result<Profile, String> {
    let inside = format!("{folder}/Profiles/");
    let mut found = BTreeMap::new();
    for (path, bytes) in files.range(inside.clone()..) {
        let Some(rest) = path.strip_prefix(&inside) else {
            break;
        };
        let id = rest.strip_suffix(MANIFEST).filter(|id| !id.contains('/'));
        if let Some(id) = id {
            let id = id.strip_suffix(".sdProfile").unwrap_or(id);
            found.insert(id.to_ascii_lowercase(), (path, parse(path, bytes)?));
        }
    }
    let columns = columns(manifest, found.values().map(|(_, page)| page));
    let listed = manifest["Pages"]["Pages"].as_array();
    let mut order: Vec<String> = listed
        .into_iter()
        .flatten()
        .filter_map(|id| Some(id.as_str()?.to_ascii_lowercase()))
        .collect();
    if order.iter().any(|id| !found.contains_key(id)) {
        // Version 6 writes the names of the folders in another way.
        pictures.note("The order of the pages may be different.");
        order.retain(|id| found.contains_key(id));
    }
    let listed: BTreeSet<String> = order.iter().cloned().collect();
    // The rest are folders, and an empty page that every profile has.
    for (id, (_, page)) in &found {
        if !order.contains(id) && actions(page).next().is_some() {
            order.push(id.clone());
        }
    }
    order.truncate(MOST_PAGES);
    let mut seen = BTreeSet::new();
    order.retain(|id| seen.insert(id.clone()));

    let mut pages = Vec::new();
    for id in order {
        let (path, content) = &found[&id];
        let folder = path.strip_suffix(MANIFEST).unwrap_or(path);
        let name = content["Name"].as_str().unwrap_or_default().to_owned();
        let mut page = Page {
            id,
            name,
            ..Page::default()
        };
        for (controller, place, action) in actions(content) {
            let dial = controller == "Encoder";
            let position = position(place);
            let at = position.and_then(|(column, row)| {
                let at = if dial {
                    column
                } else {
                    row.checked_mul(columns)?.checked_add(column)?
                };
                (row == 0 || !dial).then_some(at)
            });
            let Some(at) = at else {
                pictures.note(&format!("Left out something at the unknown place {place}."));
                continue;
            };
            let Some(item) = item(action, folder, files, pictures) else {
                pictures.note("Left out a key without an action.");
                continue;
            };
            match controller {
                "Keypad" => {
                    page.keys.insert(at, item);
                }
                "Encoder" => page.strip.push(foreign::widget(at, item)),
                other => pictures.note(&format!("Left out something on the part {other}.")),
            }
        }
        page.strip.sort_by_key(|widget| widget.x);
        pages.push(page);
    }
    if pages.is_empty() {
        pages.push(Page {
            id: new_id(),
            ..Page::default()
        });
    }
    if columns != 4 {
        let note = format!(
            "This profile is for a deck with {columns} keys in a row. On another deck the keys \
             are in other places, and some may be missing."
        );
        pictures.note(&note);
    }
    let mut profile = Profile {
        format: FORMAT,
        id: new_id(),
        name: foreign::text(&manifest["Name"]).unwrap_or_else(|| "Imported profile".into()),
        pages,
        pinned: Page::default(),
        soundboards: Vec::new(),
    };
    known::make_folders(&mut profile, &listed);
    Ok(profile)
}

/// Controller, place and action of everything on a page.
fn actions(page: &Value) -> impl Iterator<Item = (&str, &str, &Value)> {
    let controllers = page["Controllers"].as_array().into_iter().flatten();
    controllers.flat_map(|controller| {
        let kind = controller["Type"].as_str().unwrap_or_default();
        let actions = controller["Actions"].as_object().into_iter().flatten();
        actions.map(move |(place, action)| (kind, place.as_str(), action))
    })
}

fn position(place: &str) -> Option<(u8, u8)> {
    let (column, row) = place.split_once(',')?;
    Some((column.parse().ok()?, row.parse().ok()?))
}

fn columns<'a>(manifest: &Value, pages: impl Iterator<Item = &'a Value>) -> u8 {
    let model = manifest["Device"]["Model"].as_str().unwrap_or_default();
    if let Some((_, columns)) = DECKS.iter().find(|(start, _)| model.starts_with(start)) {
        return *columns;
    }
    // A virtual deck, or a new one. Take the smallest deck that has all the keys.
    let keys = pages
        .flat_map(actions)
        .filter(|(kind, ..)| *kind == "Keypad");
    let last = keys
        .filter_map(|(_, place, _)| Some(position(place)?.0))
        .max();
    match last.unwrap_or(0) {
        0..=3 => 4,
        4 => 5,
        5..=7 => 8,
        last => last.saturating_add(1),
    }
}

fn item(
    action: &Value,
    folder: &str,
    files: &BTreeMap<String, Vec<u8>>,
    pictures: &mut Pictures,
) -> Option<Item> {
    let id = action["UUID"].as_str()?;
    let plugin = action["Plugin"]["UUID"].as_str().unwrap_or(id);
    let mut settings = action["Settings"].clone();
    if action["Actions"]
        .as_array()
        .is_some_and(|steps| !steps.is_empty())
    {
        let name = action["Name"].as_str().unwrap_or(id);
        pictures.note(&format!(
            "{name} has steps, which usrdeck keeps but cannot run."
        ));
        let mut steps = action["Actions"].clone();
        without_pictures(&mut steps);
        foreign::keep(&mut settings, STEPS, steps);
    }
    let states = action["States"].as_array().map_or(&[][..], Vec::as_slice);
    let current = action["State"].as_u64().unwrap_or(0) as usize;
    let state = states
        .get(current)
        .or(states.first())
        .unwrap_or(&Value::Null);
    let image = foreign::text(&state["Image"]);
    let icon = image.and_then(|image| {
        let bytes = files.get(&format!("{folder}/{image}"));
        if bytes.is_none() {
            pictures.note("Left out pictures that are missing or cannot be used.");
        }
        pictures.add(bytes?)
    });
    let (action, settings) = known::from_elgato(id, &settings)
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
            title: foreign::text(&state["Title"]),
            icon,
            color: foreign::color(&state["TitleColor"], "#ffffff"),
            background: None,
            hide_title: state["ShowTitle"] == false,
            ..Look::default()
        },
    })
}

/// The pictures of steps are not taken along, so their names would lead nowhere.
fn without_pictures(value: &mut Value) {
    match value {
        Value::Array(list) => list.iter_mut().for_each(without_pictures),
        Value::Object(object) => {
            if let Some(states) = object.get_mut("States").and_then(Value::as_array_mut) {
                for state in states.iter_mut().filter_map(Value::as_object_mut) {
                    state.remove("Image");
                }
            }
            object.values_mut().for_each(without_pictures);
        }
        _ => {}
    }
}

pub fn write(profile: &Profile, path: &Path, store: &Store) -> Result<Report, String> {
    let mut notes = Vec::new();
    let plain = foreign::plain_pages(profile, &mut notes);
    let has_dials = |page: &Page| !page.strip.is_empty() || !page.dials.is_empty();
    let last = plain.iter().filter_map(|page| page.keys.keys().max()).max();
    let (model, columns) = match last.unwrap_or(&0) {
        0..=7 => ("20GBD9901", 4),
        _ if plain.iter().any(has_dials) => {
            notes.push("Keys after the eighth are not on a Stream Deck +.".into());
            ("20GBD9901", 4)
        }
        8..=14 => ("20GBA9901", 5),
        _ => ("20GAT9901", 8),
    };

    // The app wants UUIDs, and our ids can be anything.
    let page_id = |id: &str| {
        Uuid::parse_str(id).unwrap_or_else(|_| Uuid::new_v5(&Uuid::NAMESPACE_OID, id.as_bytes()))
    };
    let folder_name = |id: Uuid| id.to_string().to_ascii_uppercase();
    let root = format!("Profiles/{}.sdProfile", folder_name(Uuid::new_v4()));
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut plugins = BTreeSet::new();
    for page in &plain {
        let folder = format!("{root}/Profiles/{}", folder_name(page_id(&page.id)));
        let dials = foreign::dials(page, &mut notes);
        let keys = page.keys.iter().map(|(at, item)| {
            let place = format!("{},{}", at % columns, at / columns);
            (place, item)
        });
        let dials = dials
            .into_iter()
            .map(|(at, item)| (format!("{at},0"), item));
        let mut writer = PageWriter {
            folder: &folder,
            files: &mut files,
            plugins: &mut plugins,
            notes: &mut notes,
            store,
        };
        let manifest = json!({
            "Controllers": [
                { "Actions": writer.actions(keys, &page_id), "Type": "Keypad" },
                { "Actions": writer.actions(dials, &page_id), "Type": "Encoder" },
            ],
            "Icon": "",
            "Name": page.name,
        });
        files.push((folder + MANIFEST, manifest.to_string().into_bytes()));
    }
    // Every exported profile has an empty page that is not in the list.
    let empty = Uuid::new_v4();
    let manifest = json!({
        "Controllers": [
            { "Actions": null, "Type": "Keypad" },
            { "Actions": null, "Type": "Encoder" },
        ],
        "Icon": "",
        "Name": "",
    });
    let folder = format!("{root}/Profiles/{}", folder_name(empty));
    files.push((folder + MANIFEST, manifest.to_string().into_bytes()));
    // A folder is not in the list, only a key opens it.
    let is_opened = |folder: &Page| {
        let mut items = plain.iter().flat_map(Page::items);
        items.any(|item| known::opened(item) == Some(folder.id.as_str()))
    };
    let mut listed: Vec<&Page> = Vec::new();
    for page in &plain {
        if page.parent.is_none() {
            listed.push(page);
        } else if !is_opened(page) {
            notes.push("Pages in folders that no key opens are now outside of them.".into());
            listed.push(page);
        }
    }
    let pages: Vec<String> = listed
        .iter()
        .map(|page| page_id(&page.id).to_string())
        .collect();
    let manifest = json!({
        "Device": { "Model": model, "UUID": "" },
        "Name": profile.name,
        "Pages": { "Current": Uuid::nil().to_string(), "Default": empty.to_string(), "Pages": pages },
        "Version": "3.0",
    });
    files.push((root + MANIFEST, manifest.to_string().into_bytes()));
    // The app compares its own version with this one, so it names the version of the format.
    let package = json!({
        "AppVersion": "7.0.0.0",
        "DeviceModel": model,
        "DeviceSettings": null,
        "FormatVersion": 1,
        "OSType": "Windows",
        "OSVersion": "10.0.0",
        "RequiredPlugins": plugins,
    });
    files.push(("package.json".into(), package.to_string().into_bytes()));
    write_file(path, &pack(files).map_err(|error| error.to_string())?)?;
    Ok(Report {
        files: vec![path.to_path_buf()],
        notes,
    })
}

fn pack(files: Vec<(String, Vec<u8>)>) -> zip::result::ZipResult<Vec<u8>> {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut written = BTreeSet::new();
    for (name, bytes) in files {
        // The same picture on two keys is one file.
        if written.insert(name.clone()) {
            archive.start_file(name, options)?;
            archive.write_all(&bytes)?;
        }
    }
    Ok(archive.finish()?.into_inner())
}

struct PageWriter<'a> {
    folder: &'a str,
    files: &'a mut Vec<(String, Vec<u8>)>,
    plugins: &'a mut BTreeSet<String>,
    notes: &'a mut Vec<String>,
    store: &'a Store,
}

impl PageWriter<'_> {
    fn actions<'b>(
        &mut self,
        items: impl Iterator<Item = (String, &'b Item)>,
        page_id: &impl Fn(&str) -> Uuid,
    ) -> Value {
        let actions: Map<String, Value> = items
            .map(|(place, item)| (place, self.action(item, page_id)))
            .collect();
        if actions.is_empty() {
            Value::Null
        } else {
            Value::Object(actions)
        }
    }

    fn action(&mut self, item: &Item, page_id: &impl Fn(&str) -> Uuid) -> Value {
        let mut settings = item.settings.clone();
        let steps = foreign::kept(&mut settings, STEPS);
        let (plugin, action, settings) = match known::to_elgato(item, page_id) {
            Some((plugin, action, settings)) => (plugin.into(), action.into(), settings),
            None => {
                let (plugin, action) = foreign::plugin_and_action(&item.action, self.notes);
                (plugin, action, settings)
            }
        };
        self.plugins.insert(plugin.clone());
        let look = &item.look;
        let mut state = json!({
            "FontFamily": "",
            "FontSize": 12,
            "FontStyle": "",
            "FontUnderline": false,
            "OutlineThickness": 2,
            "ShowTitle": !look.hide_title,
            "TitleAlignment": "bottom",
            "TitleColor": look.color.as_deref().unwrap_or("#ffffff"),
        });
        let title = known::title(item).filter(|title| !title.is_empty());
        if let Some(title) = title {
            state["Title"] = title.into();
        }
        if look.background.is_some() {
            self.notes.push("Background colors are left out.".into());
        }
        if let Some(icon) = &look.icon {
            match pictures::load_plain(icon, self.store) {
                None => self.notes.push(format!(
                    "Left out the icon {icon}: only pictures can be taken along."
                )),
                Some(Err(error)) => self.notes.push(format!("Left out a picture: {error}")),
                Some(Ok(bytes)) => {
                    let name = Uuid::new_v5(&Uuid::NAMESPACE_OID, &bytes)
                        .simple()
                        .to_string();
                    let extension = pictures::kind(&bytes).unwrap_or("png");
                    let image = format!("Images/{}.{extension}", name.to_ascii_uppercase());
                    self.files.push((format!("{}/{image}", self.folder), bytes));
                    state["Image"] = image.into();
                }
            }
        }
        let name = action.rsplit('.').next().unwrap_or(&action).to_owned();
        let mut value = json!({
            "ActionID": Uuid::new_v4().to_string(),
            "LinkedTitle": title.is_none(),
            "Name": name,
            "Plugin": { "Name": plugin, "UUID": plugin, "Version": "1.0" },
            "Resources": null,
            "Settings": if settings.is_null() { json!({}) } else { settings },
            "State": 0,
            "States": [state],
            "UUID": action,
        });
        if let Some(steps) = steps {
            value["Actions"] = steps;
        }
        value
    }
}
