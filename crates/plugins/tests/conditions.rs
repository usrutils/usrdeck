// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A native plugin with conditions for if blocks.

// The scripts in here start only there. `programs.rs` tests all systems.
#![cfg(target_os = "linux")]

mod support;

use serde_json::{Value, json};
use support::{Bench, home, until, write};
use usrdeck_core::provider::{FromProvider, ToProvider};

/// Says that a door is open when its settings do, and ends once if they say so.
const DOORS: &str = r##"#!/usr/bin/env python3
import json, os, sys

def send(**message):
    print(json.dumps(message), flush=True)

for line in sys.stdin:
    message = json.loads(line)
    if message["type"] == "watch":
        settings = message["settings"]
        if settings.get("crash") and not os.path.exists("crashed"):
            open("crashed", "w").close()
            os._exit(1)
        send(type="state", id="somebody-else", value=True)
        send(type="state", id=message["id"], value=settings.get("open"), message="x" * 999)
    elif message["type"] == "unwatch":
        send(type="conditions", conditions=[{"id": "window", "name": "Window", "icon": "", "category": ""}])
        send(type="conditions", conditions=[{"id": "when/file", "name": "A", "icon": "", "category": ""}])
"##;

const FILE: &str = r#"
name = "Doors"
command = ["./run"]

[[conditions]]
id = "door"
name = "Door"
sentence = "The door is {open}"

[[conditions.fields]]
key = "open"
label = "Open"
type = "switch"
"#;

fn watch(id: &str, settings: Value) -> ToProvider {
    ToProvider::Watch {
        id: id.into(),
        condition: "doors/door".into(),
        settings,
    }
}

#[test]
fn a_plugin_answers_conditions() {
    let home = home("conditions");
    let folder = home.join("data/plugins/doors.usrdeck");
    write(folder.join("plugin.toml"), FILE);
    write(folder.join("run"), DOORS);
    let mut bench = Bench::start(home);
    let ids = |bench: &Bench| {
        // The widget Custom has one of its own where `usrdeck-web` is installed.
        bench.wait("conditions", |name, message| match message {
            FromProvider::Conditions { conditions } if name == "doors" => Some(
                conditions
                    .into_iter()
                    .map(|one| (one.id, one.category))
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
    };
    // From the file, without the program.
    assert_eq!(ids(&bench), [("doors/door".into(), "Doors".into())]);
    let state = |bench: &Bench| {
        bench.wait("state", |_, message| match message {
            FromProvider::State { id, value, message } => {
                Some((id, value, message.unwrap_or_default().len()))
            }
            _ => None,
        })
    };
    let is_running = |bench: &Bench| {
        let list = bench.host.list();
        list.iter()
            .any(|plugin| plugin.id == "doors" && plugin.running)
    };
    assert!(!is_running(&bench));
    bench.tell("doors", watch("a", json!({"open": true})));
    // Not the one of somebody else.
    assert_eq!(state(&bench), ("a".into(), Some(true), 300));
    assert!(is_running(&bench));

    // Its end makes everything unknown, and it is asked again after the start.
    bench.tell("doors", watch("b", json!({"open": false, "crash": true})));
    let mut lost = [state(&bench), state(&bench)].map(|(id, value, _)| (id, value));
    lost.sort();
    assert_eq!(lost, [("a".into(), None), ("b".into(), None)]);
    let mut again = [state(&bench), state(&bench)].map(|(id, value, _)| (id, value));
    again.sort();
    assert_eq!(again, [("a".into(), Some(true)), ("b".into(), Some(false))]);

    bench.tell("doors", ToProvider::Unwatch { id: "a".into() });
    assert_eq!(ids(&bench)[0].0, "doors/window");
    until("the problem", || {
        let list = bench.host.list();
        let problem = list.iter().find_map(|plugin| plugin.problem.clone());
        problem.is_some_and(|problem| problem.contains("another plugin"))
    });
}
