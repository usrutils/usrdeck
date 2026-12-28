// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use serde_json::json;

use super::*;
use crate::tests::{COMMIT, listed_as, sample};

const CUSTOM: &str = "https://plugins.example/index.json";

fn index(change: impl FnOnce(&mut Value)) -> Result<Index, String> {
    let mut value = sample("https://plugins.example");
    change(&mut value);
    read(value, CUSTOM)
}

/// Why the first entry is left out after a change.
fn left_out(change: impl FnOnce(&mut Value)) -> String {
    let index = index(|value| change(&mut value["plugins"][0])).unwrap();
    assert_eq!(index.entries.len(), 1, "{:?}", index.notes);
    index.notes[0].clone()
}

#[test]
fn a_good_list_is_read() {
    let index = index(|_| ()).unwrap();
    assert!(index.notes.is_empty(), "{:?}", index.notes);
    assert_eq!(index.commit, COMMIT);
    let moon = &index.entries[0];
    assert_eq!(moon.folder, "moon.usrdeckweb");
    assert_eq!(moon.files[0].name, "index.html");
    assert_eq!(moon.files[1].name, "img/a b.svg");
    assert!(moon.entry.has_preview && moon.entry.blocked.is_none());
    assert_eq!(moon.entry.permissions[0].name, "system");
    let linked = &index.entries[1].entry;
    assert_eq!((linked.kind, linked.files), (EntryKind::Compiled, 0));
    assert!(linked.blocked.is_some());
}

#[test]
fn a_wrong_list_is_refused() {
    let newer = index(|value| value["format"] = 2.into()).unwrap_err();
    assert!(newer.contains("newer usrdeck"), "{newer}");
    for change in [
        |value: &mut Value| value["format"] = "1".into(),
        |value: &mut Value| value["plugins"] = Value::Null,
        |value: &mut Value| value["commit"] = "main".into(),
        // The files could change.
        |value: &mut Value| value["files"] = "https://plugins.example/main/".into(),
        |value: &mut Value| {
            value["files"] = format!("https://elsewhere.example/{COMMIT}/").into();
        },
        |value: &mut Value| value["files"] = format!("https://plugins.example/{COMMIT}").into(),
        |value: &mut Value| {
            value["plugins"] = vec![Value::Null; MOST_ENTRIES + 1].into();
        },
    ] {
        assert!(index(change).is_err());
    }
}

#[test]
fn bad_paths_and_files_are_left_out() {
    for path in [
        "plugins/moon/moon.usrdeckweb/../../../a",
        "/etc/passwd",
        "plugins/moon/moon.usrdeckweb/./a",
        "plugins/moon/moon.usrdeckweb//a",
        "plugins/moon/moon.usrdeckweb/a\\b",
        "plugins/moon/moon.usrdeckweb/C:a",
        "plugins/moon/moon.usrdeckweb/nul.txt",
        "plugins/moon/moon.usrdeckweb/a.",
        "plugins/moon/moon.usrdeckweb/a\u{202e}b",
        "plugins/moon/moon.usrdeckweb/",
        "plugins/moon/other/a",
    ] {
        let note = left_out(|entry| entry["files"][0]["path"] = path.into());
        assert!(note.starts_with("Moon is left out"), "{path}: {note}");
    }
    let note = left_out(|entry| {
        entry["files"][0]["path"] = "plugins/moon/moon.usrdeckweb/IMG/A B.svg".into();
    });
    assert!(note.contains("same name"), "{note}");
    for change in [
        |entry: &mut Value| entry["files"][0]["size"] = (LARGEST_FILE + 1).into(),
        |entry: &mut Value| entry["files"][0]["size"] = (-1).into(),
        |entry: &mut Value| entry["files"][0]["sha256"] = "00".into(),
        |entry: &mut Value| entry["files"] = json!([]),
        |entry: &mut Value| entry["folder"] = "sun.usrdeckweb".into(),
        |entry: &mut Value| entry["base"] = "plugins/moon/sun/".into(),
        |entry: &mut Value| entry["kind"] = "native".into(),
        |entry: &mut Value| entry["kind"] = "spell".into(),
        |entry: &mut Value| entry["id"] = "../moon".into(),
        |entry: &mut Value| entry["id"] = "tool".into(),
        |entry: &mut Value| {
            let one = entry["files"][0].clone();
            entry["files"] = (0..301)
                .map(|number| {
                    let mut one = one.clone();
                    one["path"] = format!("plugins/moon/moon.usrdeckweb/{number}").into();
                    one
                })
                .collect::<Vec<_>>()
                .into();
        },
    ] {
        left_out(change);
    }
}

#[test]
fn hostile_texts_are_cut_and_cleaned() {
    let index = index(|value| {
        let entry = &mut value["plugins"][0];
        entry["name"] = format!("a\u{202e}\n\u{1b}[2J{}", "x".repeat(500)).into();
        entry["description"] = "y".repeat(5000).into();
        entry["homepage"] = "javascript:alert(1)".into();
        entry["page"] = "https://user@plugins.example/".into();
        entry["preview"]["path"] = "../a.png".into();
        entry["tags"] = vec!["t"; 1000].into();
    });
    let index = index.unwrap();
    let entry = &index.entries[0].entry;
    assert!(entry.name.starts_with("a [2Jxx"), "{}", entry.name);
    assert_eq!(entry.name.chars().count(), NAME + 1);
    assert_eq!(entry.description.chars().count(), TEXT + 1);
    assert_eq!((&entry.homepage, &entry.page), (&None, &None));
    assert!(!entry.has_preview);
    assert_eq!(entry.tags.len(), MOST_WORDS);
}

#[test]
fn some_cannot_be_installed_here() {
    for (change, expected) in [
        (
            json!({"problem": {"since": "2026-12-28", "text": "It reads too much."}}),
            "It reads too much.",
        ),
        (json!({"problem": {"text": ""}}), "does not say"),
        (json!({"platforms": ["elsewhere"]}), "this system"),
        (json!({"usrdeck": "999-r"}), "999-r"),
    ] {
        let entry = listed_as(&change);
        let blocked = entry.entry.blocked.unwrap();
        assert!(blocked.contains(expected), "{blocked}");
    }
    // The letters of a version do not say what is in it.
    let own = usrdeck_core::version::version(env!("CARGO_PKG_VERSION"));
    let own = format!("{}-rwx", number(&own));
    assert!(listed_as(&json!({"usrdeck": own})).entry.blocked.is_none());
}

#[test]
fn some_come_with_usrdeck() {
    let change = |value: &mut Value| {
        value["plugins"][1]["kind"] = "included".into();
        value["plugins"][1]["hosts"] = json!([{"name": "*", "why": "For covers"}]);
        let mut unknown = value["plugins"][1].clone();
        unknown["kind"] = "later".into();
        value["plugins"].as_array_mut().unwrap().push(unknown);
    };
    let mut value = sample("https://raw.githubusercontent.com");
    change(&mut value);
    let usual = read(value, SOURCE).unwrap();
    assert_eq!((usual.entries.len(), usual.notes.len()), (2, 1));
    let entry = &usual.entries[1].entry;
    assert_eq!(entry.blocked.as_deref(), Some("It comes with usrdeck"));
    assert_eq!(entry.hosts[0].name, "any server");
    assert_eq!(index(change).unwrap().entries.len(), 1);
}

#[test]
fn the_digest_is_about_all_files() {
    let usual = listed_as(&json!({})).digest;
    let text = listed_as(&json!({"description": "else"})).digest;
    assert_eq!(usual, text);
    let index = index(|value| value["plugins"][0]["files"][0]["executable"] = true.into());
    assert_ne!(usual, index.unwrap().entries[0].digest);
}
