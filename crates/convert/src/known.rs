// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Actions that mean the same in usrdeck and elsewhere.
//!
//! Only settings that fit exactly are taken over. Everything else keeps its id, so that it can go
//! back to where it came from without a loss.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use serde_json::{Value, json};
use usrdeck_core::block::Block;
use usrdeck_core::model::{Item, Profile};
use uuid::Uuid;

use crate::each_item;

pub const OPENDECK_PLUGIN: &str = "com.amansprojects.starterpack";
const OPENDECK_RUN: &str = "com.amansprojects.starterpack.runcommand";

const OPENDECK_SWITCH: &str = "com.amansprojects.starterpack.switchprofile";

const ELGATO_WEBSITE: &str = "com.elgato.streamdeck.system.website";
const ELGATO_OPEN: &str = "com.elgato.streamdeck.system.open";
const ELGATO_TEXT: &str = "com.elgato.streamdeck.system.text";
const ELGATO_HOTKEY: &str = "com.elgato.streamdeck.system.hotkey";
const ELGATO_FOLDER: &str = "com.elgato.streamdeck.profile.openchild";
const ELGATO_BACK: &str = "com.elgato.streamdeck.profile.backtoparent";
const ELGATO_PAGES: &str = "com.elgato.streamdeck.page";
const ELGATO_NEXT: &str = "com.elgato.streamdeck.page.next";
const ELGATO_PREVIOUS: &str = "com.elgato.streamdeck.page.previous";

/// Opens a page that is a folder on this one.
pub const FOLDER: &str = "builtin/folder";
/// Opens the page that the folder is on.
const BACK: &str = "builtin/folder-back";

/// The code of an entry without a key, in Qt and in Windows.
const NO_KEY: (u32, i64) = (0x01ff_ffff, -1);
/// Our name, the code of Qt and the code of Windows.
const KEYS: [(&str, u32, i64); 18] = [
    ("escape", 0x0100_0000, 27),
    ("tab", 0x0100_0001, 9),
    ("backspace", 0x0100_0003, 8),
    ("enter", 0x0100_0004, 13),
    ("insert", 0x0100_0006, 45),
    ("delete", 0x0100_0007, 46),
    ("pause", 0x0100_0008, 19),
    ("print", 0x0100_0009, 44),
    ("home", 0x0100_0010, 36),
    ("end", 0x0100_0011, 35),
    ("left", 0x0100_0012, 37),
    ("up", 0x0100_0013, 38),
    ("right", 0x0100_0014, 39),
    ("down", 0x0100_0015, 40),
    ("pageup", 0x0100_0016, 33),
    ("pagedown", 0x0100_0017, 34),
    ("space", 0x20, 32),
    ("menu", 0x0100_0055, 93),
];
const QT_F1: u32 = 0x0100_0030;
const WINDOWS_F1: i64 = 112;

pub fn from_elgato(id: &str, settings: &Value) -> Option<(String, Value)> {
    let (action, settings) = match id {
        // Without the browser it only sends a request.
        ELGATO_WEBSITE if settings["openInBrowser"] != false => (
            "open",
            json!({ "target": settings["path"].as_str().filter(|path| path.contains("://"))? }),
        ),
        // Paths of the other system are no use here.
        ELGATO_OPEN => (
            "open",
            json!({ "target": settings["path"].as_str().filter(|path| Path::new(path).is_absolute())? }),
        ),
        ELGATO_TEXT => (
            "text",
            json!({
                "text": settings["pastedText"].as_str()?,
                "enter": settings["isSendingEnter"].as_bool()?,
            }),
        ),
        ELGATO_HOTKEY => ("hotkey", json!({ "keys": shortcut(settings)? })),
        ELGATO_FOLDER => {
            let page = settings["ProfileUUID"].as_str()?.to_ascii_lowercase();
            ("page", json!({ "to": page }))
        }
        ELGATO_BACK => ("folder-back", Value::Null),
        ELGATO_NEXT => ("page", json!({ "to": "next" })),
        ELGATO_PREVIOUS => ("page", json!({ "to": "previous" })),
        _ => return None,
    };
    Some((format!("builtin/{action}"), settings))
}

pub fn from_opendeck(id: &str, settings: &Value) -> Option<(String, Value)> {
    let settings = settings.as_object().filter(|_| id == OPENDECK_RUN)?;
    // Commands for the release and for turning, output into files and output on the key.
    let has_more = settings.iter().any(|(key, value)| {
        key != "down" && value.as_str().is_none_or(|text| !text.is_empty()) && value != false
    });
    let command = settings.get("down")?.as_str()?;
    (!has_more).then(|| ("builtin/run".into(), json!({ "command": command })))
}

/// The plugin, the action and its settings.
pub fn to_elgato(
    item: &Item,
    page: &impl Fn(&str) -> Uuid,
) -> Option<(&'static str, &'static str, Value)> {
    let settings = &item.settings;
    let text = |key: &str| settings[key].as_str().unwrap_or_default();
    Some(match item.action.strip_prefix("builtin/")? {
        "open" if text("target").contains("://") => (
            ELGATO_WEBSITE,
            ELGATO_WEBSITE,
            json!({ "openInBrowser": true, "path": text("target") }),
        ),
        "open" if Path::new(text("target")).is_absolute() => {
            (ELGATO_OPEN, ELGATO_OPEN, json!({ "path": text("target") }))
        }
        "text" => (
            ELGATO_TEXT,
            ELGATO_TEXT,
            json!({
                "isSendingEnter": settings["enter"] == true,
                "isTypingMode": true,
                "pastedText": text("text"),
            }),
        ),
        "hotkey" if text("left").is_empty() && text("right").is_empty() => {
            (ELGATO_HOTKEY, ELGATO_HOTKEY, hotkey(text("keys"))?)
        }
        "page" => match text("to") {
            "" | "next" => (ELGATO_PAGES, ELGATO_NEXT, json!({})),
            "previous" => (ELGATO_PAGES, ELGATO_PREVIOUS, json!({})),
            id => (
                ELGATO_FOLDER,
                ELGATO_FOLDER,
                json!({ "ProfileUUID": page(id).to_string() }),
            ),
        },
        "folder" => (
            ELGATO_FOLDER,
            ELGATO_FOLDER,
            json!({ "ProfileUUID": page(text("page")).to_string() }),
        ),
        "folder-back" => (ELGATO_BACK, ELGATO_BACK, json!({})),
        _ => return None,
    })
}

pub fn to_opendeck(item: &Item) -> Option<(&'static str, Value)> {
    let settings = &item.settings;
    let has_folder = settings["folder"]
        .as_str()
        .is_some_and(|folder| !folder.is_empty());
    if item.action != "builtin/run" || has_folder || settings["report"] == true {
        return None;
    }
    let down = settings["command"].as_str()?;
    let settings = json!({ "down": down, "up": "", "rotate": "", "file": "", "show": false });
    Some((OPENDECK_RUN, settings))
}

/// Our actions can have a name in their settings. Elsewhere that is the title.
pub fn title(item: &Item) -> Option<&str> {
    let name = || item.settings["name"].as_str().filter(|_| is_own(item));
    item.look.title.as_deref().or_else(name)
}

fn is_own(item: &Item) -> bool {
    item.action.starts_with("builtin/")
}

fn shortcut(settings: &Value) -> Option<String> {
    let mut used = settings["Hotkeys"].as_array()?.iter().filter(|entry| {
        entry["QTKeyCode"] != NO_KEY.0 && entry["VKeyCode"] != NO_KEY.1 && entry.is_object()
    });
    let (Some(entry), None) = (used.next(), used.next()) else {
        return None;
    };
    let code = u32::try_from(entry["QTKeyCode"].as_u64()?).ok()?;
    let key = match code {
        0x30..=0x39 | 0x41..=0x5a => char::from_u32(code)?.to_ascii_lowercase().to_string(),
        QT_F1..=0x0100_0047 => format!("f{}", code - QT_F1 + 1),
        _ => KEYS.iter().find(|key| key.1 == code)?.0.to_string(),
    };
    let mut keys: Vec<&str> = [
        ("KeyCtrl", "ctrl"),
        ("KeyShift", "shift"),
        ("KeyOption", "alt"),
        ("KeyCmd", "super"),
    ]
    .into_iter()
    .filter(|(name, _)| entry[*name] == true)
    .map(|(_, name)| name)
    .collect();
    keys.push(&key);
    Some(keys.join("+"))
}

fn hotkey(keys: &str) -> Option<Value> {
    let (mut shift, mut ctrl, mut alt, mut cmd) = (false, false, false, false);
    let mut key = None;
    for name in keys.split('+').map(|name| name.trim().to_lowercase()) {
        match name.as_str() {
            "ctrl" | "control" => ctrl = true,
            "shift" => shift = true,
            "alt" => alt = true,
            "super" | "meta" | "cmd" | "win" | "platform" => cmd = true,
            _ if key.is_some() => return None,
            name => key = Some(codes(name)?),
        }
    }
    let (qt, windows) = key?;
    let modifiers = [(shift, 1), (ctrl, 2), (alt, 4), (cmd, 8)];
    let modifiers: u32 = modifiers.iter().filter(|(on, _)| *on).map(|(_, n)| n).sum();
    let entry = |(qt, windows): (u32, i64), native: i64| {
        let used = windows != NO_KEY.1;
        json!({
            "KeyCmd": used && cmd,
            "KeyCtrl": used && ctrl,
            "KeyModifiers": if used { modifiers } else { 0 },
            "KeyOption": used && alt,
            "KeyShift": used && shift,
            "NativeCode": native,
            "QTKeyCode": qt,
            "VKeyCode": windows,
        })
    };
    let empty = entry(NO_KEY, 146);
    Some(json!({
        "Coalesce": true,
        "Hotkeys": [entry((qt, windows), windows), empty, empty, empty],
    }))
}

fn codes(name: &str) -> Option<(u32, i64)> {
    let mut letters = name.chars();
    if let (Some(letter), None) = (letters.next(), letters.next()) {
        let code = u32::from(letter.to_ascii_uppercase());
        return letter.is_ascii_alphanumeric().then(|| (code, code.into()));
    }
    let number = name.strip_prefix('f').and_then(|rest| rest.parse().ok());
    if let Some(number @ 1..=24) = number {
        return Some((QT_F1 + number - 1, WINDOWS_F1 + i64::from(number) - 1));
    }
    let name = match name {
        "return" => "enter",
        "esc" => "escape",
        "del" => "delete",
        "printscreen" => "print",
        name => name,
    };
    let key = KEYS.iter().find(|key| key.0 == name)?;
    Some((key.1, key.2))
}

/// Gives the pages new ids, because the same profile can be there already, and corrects the
/// actions that open them.
pub fn link_pages(profile: &mut Profile) {
    let ids: HashMap<String, String> = profile
        .pages
        .iter()
        .map(|page| (page.id.clone(), crate::new_id()))
        .collect();
    each_item(profile, |item| {
        let keys: Vec<String> = match item.action.as_str() {
            "builtin/page" => vec!["to".into()],
            FOLDER => vec!["page".into()],
            "builtin/multi" => {
                let steps = item.settings.as_object().into_iter().flatten();
                let steps = steps.filter(|(_, value)| *value == "page");
                let steps = steps.filter_map(|(key, _)| key.strip_prefix("do"));
                steps.map(|step| format!("with{step}")).collect()
            }
            _ => return,
        };
        let Some(settings) = item.settings.as_object_mut() else {
            return;
        };
        for key in keys {
            if let Some(Value::String(to)) = settings.get_mut(&key)
                && let Some(id) = ids.get(to.trim())
            {
                to.clone_from(id);
            }
        }
    });
    let blocks = profile.all_pages_mut().flat_map(|page| &mut page.blocks);
    for test in blocks.flat_map(Block::tests_mut) {
        // One page or a list of them.
        let pages: Vec<&mut Value> = match test.settings.get_mut("page") {
            Some(Value::Array(pages)) => pages.iter_mut().collect(),
            page => page.into_iter().collect(),
        };
        for page in pages {
            if let Some(id) = page.as_str().and_then(|page| ids.get(page)) {
                *page = id.as_str().into();
            }
        }
    }
    for page in &mut profile.pages {
        for id in [Some(&mut page.id), page.parent.as_mut()]
            .into_iter()
            .flatten()
        {
            if let Some(new) = ids.get(id.as_str()) {
                id.clone_from(new);
            }
        }
    }
}

/// Makes folders out of pages that a key of Elgato's app opens as one. `listed` are the pages
/// outside of all folders.
pub fn make_folders(profile: &mut Profile, listed: &BTreeSet<String>) {
    let ids: Vec<String> = profile.pages.iter().map(|page| page.id.clone()).collect();
    for from in &ids {
        let Some(page) = profile.page(from) else {
            continue;
        };
        let targets: Vec<String> = page.items().filter_map(opened).map(Into::into).collect();
        for to in targets {
            // A folder can be on one page only, and not inside of itself.
            let is_around = profile.path(from).iter().any(|page| page.id == to);
            let page = profile.pages.iter_mut().find(|page| page.id == to);
            if let Some(page) = page
                && !is_around
                && !listed.contains(&to)
                && page.parent.is_none()
            {
                page.parent = Some(from.clone());
            }
        }
    }
    let folders: BTreeSet<(String, String)> = profile
        .pages
        .iter()
        .filter_map(|page| Some((page.parent.clone()?, page.id.clone())))
        .collect();
    for page in &mut profile.pages {
        let own = page.id.clone();
        let is_folder = page.parent.is_some();
        for item in page.items_mut() {
            if let Some(to) = opened(item).map(str::to_owned) {
                if folders.contains(&(own.clone(), to.clone())) {
                    item.action = FOLDER.into();
                    item.settings = json!({ "page": to });
                }
            } else if item.action == BACK && !is_folder {
                item.action = "builtin/page".into();
                item.settings = json!({ "to": ids[0] });
            }
        }
    }
}

/// The page that a key opens by its id.
pub fn opened(item: &Item) -> Option<&str> {
    let key = match item.action.as_str() {
        "builtin/page" => "to",
        FOLDER => "page",
        _ => return None,
    };
    item.settings[key].as_str()
}

/// OpenDeck opens profiles by name. That works when the profile came in at the same time.
pub fn link_profiles(profiles: &mut [Profile]) {
    let mut ids: HashMap<String, Option<String>> = HashMap::new();
    for profile in profiles.iter() {
        // A name that is there twice could mean both.
        ids.entry(profile.name.clone())
            .and_modify(|id| *id = None)
            .or_insert_with(|| Some(profile.id.clone()));
    }
    let foreign = crate::foreign::action_id(OPENDECK_PLUGIN, OPENDECK_SWITCH);
    for profile in profiles {
        each_item(profile, |item| {
            let name = item.settings["profile"].as_str().unwrap_or_default();
            if item.action == foreign
                && let Some(Some(id)) = ids.get(name)
            {
                item.action = "builtin/profile".into();
                item.settings = json!({ "profile": id });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(action: &str, settings: Value) -> Item {
        Item {
            id: "1".into(),
            action: format!("builtin/{action}"),
            settings,
            look: Default::default(),
            extras: Vec::new(),
            menu: None,
            links: Vec::new(),
            size: usrdeck_core::span::KeySize::default(),
        }
    }

    #[test]
    fn known_actions_come_back_the_same() {
        let page = |id: &str| Uuid::parse_str(id).unwrap();
        let id = "9478e015-4a88-4b07-8d44-f57ab28ea25d";
        for (action, settings) in [
            ("open", json!({"target": "https://example.org/a?b=c"})),
            (
                "open",
                json!({"target": if cfg!(windows) { r"C:\music" } else { "/srv/music" }}),
            ),
            ("text", json!({"text": "Hello ", "enter": true})),
            ("hotkey", json!({"keys": "ctrl+shift+alt+super+m"})),
            ("hotkey", json!({"keys": "f13"})),
            ("hotkey", json!({"keys": "alt+pagedown"})),
            ("page", json!({"to": "next"})),
            ("page", json!({"to": "previous"})),
            ("page", json!({"to": id})),
        ] {
            let (_, there, theirs) = to_elgato(&item(action, settings.clone()), &page).unwrap();
            let back = from_elgato(there, &theirs).unwrap();
            assert_eq!(back, (format!("builtin/{action}"), settings));
        }
        let command = json!({"command": "notify-send hi"});
        let (there, theirs) = to_opendeck(&item("run", command.clone())).unwrap();
        let back = from_opendeck(there, &theirs).unwrap();
        assert_eq!(back, ("builtin/run".into(), command));
    }

    #[test]
    fn what_does_not_fit_stays_foreign() {
        let run = |settings| from_opendeck(OPENDECK_RUN, &settings);
        assert!(run(json!({"down": "a", "up": "b", "show": false})).is_none());
        assert!(run(json!({"down": "a", "show": true})).is_none());
        let foreign = if cfg!(windows) { "/srv/a" } else { r"C:\a.exe" };
        assert!(from_elgato(ELGATO_OPEN, &json!({"path": foreign})).is_none());
        let request = json!({"path": "https://example.org", "openInBrowser": false});
        assert!(from_elgato(ELGATO_WEBSITE, &request).is_none());
        assert!(from_elgato(ELGATO_HOTKEY, &json!({"Hotkeys": []})).is_none());
        let page = |_: &str| Uuid::nil();
        for keys in ["", "ctrl", "a+b", "ctrl++", "f25"] {
            assert!(to_elgato(&item("hotkey", json!({"keys": keys})), &page).is_none());
        }
        let dial = json!({"keys": "a", "left": "b"});
        assert!(to_elgato(&item("hotkey", dial), &page).is_none());
    }

    #[test]
    fn profiles_are_linked_by_name() {
        let switch = |name: &str| Item {
            action: format!("{OPENDECK_PLUGIN}/{OPENDECK_SWITCH}"),
            ..item("", json!({"device": "x", "profile": name}))
        };
        let profile = |id: &str, name: &str, key: Item| Profile {
            format: 1,
            id: id.into(),
            name: name.into(),
            pages: vec![usrdeck_core::model::Page {
                keys: [(0, key)].into(),
                ..Default::default()
            }],
            pinned: Default::default(),
            soundboards: Vec::new(),
        };
        let mut profiles = [
            profile("1", "One", switch("Two")),
            profile("2", "Two", switch("Gone")),
        ];
        link_profiles(&mut profiles);
        let key = |at: usize| &profiles[at].pages[0].keys[&0];
        assert_eq!(key(0).action, "builtin/profile");
        assert_eq!(key(0).settings, json!({"profile": "2"}));
        assert_eq!(*key(1), switch("Gone"));
    }
}
