// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Native plugins from start to end, with small programs in Python.

// The scripts in here start only there. `programs.rs` tests all systems.
#![cfg(target_os = "linux")]

mod support;

use serde_json::json;
use support::{Bench, home, until, write};
use usrdeck_core::action::Place;
use usrdeck_core::ipc::PluginKind;
use usrdeck_core::provider::{Command, FromProvider, ToProvider};

const FAKE: &str = r##"#!/usr/bin/env python3
import json, os, sys

def send(**message):
    print(json.dumps(message), flush=True)

print("hello log", file=sys.stderr, flush=True)
for line in sys.stdin:
    message = json.loads(line)
    kind, item = message["type"], message.get("item")
    if kind == "show":
        text = json.dumps(message["settings"])
        area = {"x": 0, "y": 0, "width": 10, "height": 10}
        shapes = [
            {"type": "text", "area": area, "text": text, "size": 10, "color": "#ffffff"},
            {"type": "image", "area": area, "source": "a.png"},
        ]
        send(type="draw", item="somebody-else", drawing={"shapes": shapes})
        send(type="draw", item=item, drawing={"shapes": shapes})
    elif kind == "settings":
        send(type="settings", item=item, settings={"got": message["settings"]})
    elif kind == "key-down":
        send(type="command", command={"name": "next-page"})
        action = {"id": "builtin/clock", "name": "A", "category": "", "icon": "", "places": []}
        send(type="actions", actions=[action])
    elif kind == "key-up":
        os._exit(3)
    elif kind == "dial-down":
        print("x" * 9_000_000, flush=True)
"##;

/// Offers something, and tries to speak for an item.
const LIGHTS: &str = r##"#!/usr/bin/env python3
import json, sys

def send(**message):
    print(json.dumps(message), flush=True)

kinds = []
for line in sys.stdin:
    message = json.loads(line)
    kinds.append(message["type"])
    if message["type"] == "ask":
        send(type="answer", id=message["id"], result={"ok": [kinds, message["with"]]})
        send(type="emit", name="changed", **{"with": 1})
        send(type="call", id=1, item="victim", call={"call": "system"})
"##;

const MANIFEST: &str = r#"
name = "Fake"
version = "2.0"
author = "Mia"
command = ["./run"]

[[actions]]
id = "one"
name = "One"
places = ["key"]

[[actions.fields]]
key = "speed"
label = "Speed"
type = "number"
min = 1
max = 9
step = 1
default = 5
"#;

#[test]
fn native_plugins() {
    let home = home("native");
    // The widget Custom is only in the list when its helper is missing, and here it never runs.
    // SAFETY: no thread runs yet.
    unsafe { std::env::set_var("USRDECK_WEB", "/nowhere/usrdeck-web") };
    let plugins = home.join("data/plugins");
    write(plugins.join("fake.usrdeck/plugin.toml"), MANIFEST);
    write(plugins.join("fake.usrdeck/run"), FAKE);
    let broken = MANIFEST.replace("./run", "./missing");
    write(plugins.join("broken.usrdeck/plugin.toml"), &broken);
    write(plugins.join("builtin.usrdeck/plugin.toml"), MANIFEST);
    let api = "name = 'Lights'\ncommand = ['./run']\nwants = ['system']\n\
        [[api]]\nname = 'set'\nnote = 'Turns them on'\n";
    write(plugins.join("lights.usrdeck/plugin.toml"), api);
    write(plugins.join("lights.usrdeck/run"), LIGHTS);
    let mut bench = Bench::start(home);

    let list = bench.host.list();
    let ids: Vec<_> = list.iter().map(|plugin| plugin.id.as_str()).collect();
    assert_eq!(ids, ["broken", "builtin", "fake", "lights"]);
    assert!(list[0].problem.as_ref().unwrap().contains("./missing"));
    assert!(list[1].problem.as_ref().unwrap().contains("taken"));
    assert_eq!((list[2].kind, list[2].running), (PluginKind::Native, false));
    let actions = bench.wait("actions", |name, message| match message {
        FromProvider::Actions { actions } if name == "fake" => Some(actions),
        _ => None,
    });
    assert_eq!(actions[0].id, "fake/one");
    assert_eq!(actions[0].fields[0].default, json!(5));

    // A question starts it, and it knows the grant and the units before that.
    assert_eq!((list[3].apis.len(), list[3].wants.len()), (1, 1));
    assert!(!list[3].hash.is_empty());
    for message in [
        json!({"type": "granted", "item": null, "hash": "1", "permissions": ["system"]}),
        json!({"type": "ask", "id": 9, "from": "a", "from_name": "A", "name": "set", "with": 5}),
    ] {
        assert!(!bench.host.list()[3].running);
        bench.tell("lights", serde_json::from_value(message).unwrap());
    }
    let mut told = Vec::new();
    bench.wait("a call", |name, message| {
        if name == "lights" && message != FromProvider::Listed {
            told.push(serde_json::to_value(message).unwrap());
        }
        (told.len() == 4).then_some(())
    });
    assert_eq!(told[0]["type"], "actions");
    assert_eq!(told[1]["result"]["ok"], json!([["granted", "ask"], 5]));
    assert_eq!(told[2]["name"], "changed");
    assert_eq!(told[3]["item"], json!(null));

    // One that offers nothing says so.
    let nothing = json!({"type": "ask", "id": 3, "from": "a", "from_name": "A", "name": "x"});
    bench.tell("fake", serde_json::from_value(nothing).unwrap());
    bench.wait("an answer", |_, message| match message {
        FromProvider::Answer { id: 3, result } => {
            matches!(result, usrdeck_core::ipc::Outcome::Error(_)).then_some(())
        }
        _ => None,
    });

    // It starts with the first item. Pictures are found in its folder, and items of others are
    // left alone.
    bench.show("a", "fake/one", json!({"n": 1}), Place::Key);
    let (item, drawing) = bench.wait("drawing", |_, message| match message {
        FromProvider::Draw { item, drawing } => Some((item, drawing)),
        _ => None,
    });
    assert_eq!(item, "a");
    let drawing = serde_json::to_string(&drawing).unwrap();
    assert!(drawing.contains("fake.usrdeck/a.png"), "{drawing}");
    assert!(bench.host.list()[2].running);
    until("the log", || bench.log("fake").contains("hello log"));

    let settings = json!({"n": 2});
    let item = || String::from("a");
    let changed = ToProvider::Settings {
        item: item(),
        settings,
    };
    bench.tell("fake", changed);
    assert_eq!(bench.settings("a"), json!({"got": {"n": 2}}));

    // Commands are fine, actions of others are not.
    bench.tell("fake", ToProvider::KeyDown { item: item() });
    bench.wait("command", |_, message| match message {
        FromProvider::Command { command } => (command == Command::NextPage).then_some(()),
        FromProvider::Actions { .. } => panic!("it took an action of another plugin"),
        _ => None,
    });
    until("the problem", || {
        let problem = bench.host.list()[2].problem.clone();
        problem.is_some_and(|problem| problem.contains("another plugin"))
    });

    // After a crash it starts again and gets the item with its newest settings.
    bench.tell("fake", ToProvider::KeyUp { item: item() });
    until("the crash", || !bench.host.list()[2].running);
    let problem = bench.host.list()[2].problem.clone().unwrap();
    assert!(problem.contains("code 3"), "{problem}");
    bench.drawing("a", |text| text.contains(r#"\"got\""#));
    assert_eq!(bench.host.list()[2].problem, None);

    // A line without end does not fill the memory.
    let dial = ToProvider::DialDown {
        item: item(),
        dial: 0,
    };
    bench.tell("fake", dial);
    until("the end", || {
        let problem = bench.host.list()[2].problem.clone();
        problem.is_some_and(|problem| problem.contains("MiB"))
    });
    bench.drawing("a", |_| true);

    // Old providers are dead after this, new ones work.
    bench.host.reload();
    assert!(bench.host.list().iter().all(|plugin| !plugin.running));
    bench.providers = bench.host.take_providers();
    bench.show("b", "fake/one", json!({}), Place::Key);
    bench.drawing("b", |_| true);
    assert!(
        bench
            .host
            .open_settings_page("b", "fake/one", &json!({}))
            .is_err()
    );
}
