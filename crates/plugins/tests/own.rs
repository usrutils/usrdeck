// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Plugins that come with usrdeck, as processes. Small programs in Python stand for them.

// The scripts in here start only there. `programs.rs` tests all systems.
#![cfg(target_os = "linux")]

mod support;

use std::collections::BTreeSet;
use std::fs;
use std::thread::sleep;
use std::time::Duration;

use serde_json::json;
use support::{Bench, home, until, write};
use usrdeck_core::action::Place;
use usrdeck_core::ipc::{PluginInfo, PluginKind};
use usrdeck_core::provider::{FromProvider, ToProvider};
use usrdeck_plugins::Own;

/// Says what it hears, and with which variables it runs.
const RADIO: &str = r##"#!/usr/bin/env python3
import json, os, sys

def send(**message):
    print(json.dumps(message), flush=True)

name = sys.argv[1]
action = {"id": name + "/play", "name": "Play", "category": "", "icon": "ph-bold:radio",
          "places": ["key"], "help": "radio"}
send(type="actions", actions=[action])
send(type="options", status="Fine", fields=[], buttons=[], values={})
if name == "busy":
    send(type="busy", is_on=True)
print("NOTIFY_SOCKET" in os.environ, "SECRET" in os.environ, "PATH" in os.environ,
      file=sys.stderr, flush=True)
for line in sys.stdin:
    message = json.loads(line)
    if message["type"] == "button" and message["id"] == "crash":
        os._exit(1)
    send(type="log", message="heard " + json.dumps(message))
    if message["type"] == "look-up":
        option = {"value": "1", "label": message["text"], "note": "Berlin"}
        send(type="found", id=message["id"], options=[option])
    if message["type"] == "show":
        send(type="draw", item=message["item"], drawing={"shapes": []})
print("a clean end", file=sys.stderr, flush=True)
"##;

fn info(bench: &Bench, id: &str) -> PluginInfo {
    let mut list = bench.host.list().into_iter();
    list.find(|info| info.id == id).unwrap()
}

#[test]
fn own_plugins() {
    let home = home("own");
    let plugins = home.join("data/plugins");
    // SAFETY: no thread runs yet.
    unsafe {
        std::env::set_var("NOTIFY_SOCKET", "/nowhere");
        std::env::set_var("SECRET", "1");
        // The widget Custom is there on every computer, and never runs here.
        std::env::set_var("USRDECK_WEB", "/nowhere/usrdeck-web");
    }
    write(home.join("radio"), RADIO);
    let own = |id: &str| Own {
        id: id.into(),
        name: id.to_uppercase(),
        version: "1".into(),
        description: String::new(),
        icon: "<svg/>".into(),
        apis: Vec::new(),
        program: home.join("radio"),
        arguments: vec![id.into()],
        starts_programs: false,
        leftovers: vec![home.join(format!("{id}.json"))],
    };
    // Somebody else took a name, and one is there in another format.
    write(
        plugins.join("busy.usrdeck/plugin.toml"),
        "name = 'Good'\ncommand = ['./run']\nwants = ['profiles']\n",
    );
    write(plugins.join("radio.sdPlugin/manifest.json"), "{}");
    let all = vec![own("radio"), own("busy")];
    let mut bench = Bench::start_with(home.clone(), all);

    // It gets nothing for its name, not even the name on the list.
    let busy = info(&bench, "busy");
    assert_eq!(
        (busy.kind, busy.name.as_str()),
        (PluginKind::BuiltIn, "BUSY")
    );
    assert!(busy.changed && !busy.running && busy.wants.is_empty());
    assert!(busy.problem.unwrap().contains("Restore"));
    assert_eq!(bench.providers.len(), 2, "radio and the widget Custom");
    let taken = bench.host.list();
    let taken = taken.iter().rfind(|info| info.id == "radio").unwrap();
    assert!(taken.problem.as_ref().unwrap().contains("taken"));

    // It starts once by itself to say what it has.
    let actions = bench.wait("actions", |name, message| match message {
        FromProvider::Actions { actions } if name == "radio" => Some(actions),
        _ => None,
    });
    assert_eq!(actions[0].icon, "ph-bold:radio");
    assert_eq!(actions[0].help.as_deref(), Some("radio"));
    bench.wait("options", |_, message| {
        matches!(message, FromProvider::Options(_)).then_some(())
    });
    until("the log", || {
        bench.log("radio").contains("False False True")
    });

    // One that must go on does, and the other one ends by itself.
    bench.host.restore("busy").unwrap();
    assert!(plugins.join("busy.usrdeck.old/plugin.toml").exists());
    bench.providers.extend(bench.host.take_providers());
    assert!(!info(&bench, "busy").changed);
    until("the start", || info(&bench, "busy").running);
    until("the end", || !info(&bench, "radio").running);
    until("the last words", || {
        bench.log("radio").contains("a clean end")
    });
    sleep(Duration::from_secs(7));
    assert!(info(&bench, "busy").running);

    // Each of these starts it, and it gets its settings first.
    let values = json!({"station": "One"}).as_object().unwrap().clone();
    bench.tell("radio", ToProvider::Options { values });
    bench.tell("radio", ToProvider::Listened { is_on: true });
    until("the messages", || {
        let log = bench.log("radio");
        let options = log.find(r#"{"type": "options""#);
        let listened = log.find(r#"{"type": "listened""#);
        options.is_some() && options < listened
    });
    // After a crash it knows both again.
    let crash = || ToProvider::Button { id: "crash".into() };
    bench.tell("radio", crash());
    until("the second start", || {
        bench.log("radio").matches(r#"{"type": "listened""#).count() == 2
    });
    until("no problem", || info(&bench, "radio").problem.is_none());
    bench.show("a", "radio/play", json!({}), Place::Key);
    bench.drawing("a", |_| true);

    // Its folder goes with it, and so does what it found out.
    write(home.join("radio.json"), "{}");
    bench.host.remove("radio").unwrap();
    let radio = info(&bench, "radio");
    assert!(radio.removed && !radio.running && radio.problem.is_none());
    assert!(!plugins.join("radio.usrdeck").exists() && !home.join("radio.json").exists());
    assert!(bench.host.remove("nothing").is_err());
    bench.host.reload();
    assert!(info(&bench, "radio").removed);

    bench.host.restore("radio").unwrap();
    bench.providers = bench.host.take_providers();
    until("the new start", || info(&bench, "radio").running);
    until("the end", || !info(&bench, "radio").running);
    bench.host.look_at(BTreeSet::from(["radio".to_owned()]));
    until("the start for the settings", || {
        info(&bench, "radio").running
    });
    bench.host.look_at(BTreeSet::new());

    bench.host.remove("radio").unwrap();
    bench.host.restore("radio").unwrap();
    bench.providers = bench.host.take_providers();
    until("another start", || info(&bench, "radio").running);
    until("the end", || !info(&bench, "radio").running);
    // A search starts it as well, although nothing of it is shown.
    let search = ToProvider::LookUp {
        id: 4,
        action: "radio/play".into(),
        key: "station".into(),
        text: "Jazz".into(),
        known: Vec::new(),
    };
    bench.tell("radio", search);
    let found = bench.wait("what was found", |_, message| match message {
        FromProvider::Found { id: 4, found } => Some(found),
        _ => None,
    });
    assert_eq!(found.only().unwrap().full_name(), "Jazz, Berlin");
    assert!(fs::read_dir(&plugins).unwrap().count() >= 4);
}
