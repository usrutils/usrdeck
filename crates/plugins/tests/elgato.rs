// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A plugin in the format of Elgato from start to end. The program is a small WebSocket client in
//! Python, so that the test needs neither Node.js nor a browser engine.

// The scripts in here start only there. `programs.rs` tests all systems.
#![cfg(target_os = "linux")]

mod support;

use std::os::unix::fs::PermissionsExt;

use serde_json::{Value, json};
use support::{Bench, home, until, write};
use usrdeck_core::action::Place;
use usrdeck_core::provider::{FromProvider, ToProvider};

/// Logs every event, and sends what the settings of a key say when it is pressed.
const FAKE: &str = r##"#!/usr/bin/env python3
import base64, json, os, socket, struct, sys

given = dict(zip(sys.argv[1::2], sys.argv[2::2]))
info = json.loads(given["-info"])
print("info", info["plugin"]["uuid"], info["devices"][0]["type"], flush=True)
server = socket.create_connection(("127.0.0.1", int(given["-port"])))
key = base64.b64encode(os.urandom(16)).decode()
server.sendall((
    f"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
    f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n").encode())
stream = server.makefile("rb")
while stream.readline().strip():
    pass

def send(message):
    data = json.dumps(message).encode()
    size = struct.pack("!BBH", 0x81, 0xFE, len(data))
    server.sendall(size + b"\0\0\0\0" + data)

def receive():
    _, size = stream.read(2)
    if size == 126:
        size, = struct.unpack("!H", stream.read(2))
    elif size == 127:
        size, = struct.unpack("!Q", stream.read(8))
    return json.loads(stream.read(size))

send({"event": given["-registerEvent"], "uuid": given["-pluginUUID"]})
while True:
    message = receive()
    print("got", json.dumps(message, sort_keys=True), flush=True)
    if message["event"] in ("keyDown", "dialDown"):
        for answer in message["payload"]["settings"].get("send", []):
            send({"context": message["context"], **answer})
"##;

const MANIFEST: &str = r##"{
    "Name": "Fake", "Version": "1.2", "Author": "Mia", "CodePath": "fake", "SDKVersion": 2,
    "OS": [{"Platform": "linux"}], "Icon": "icon",
    "Actions": [
        {"UUID": "com.example.fake.key", "Name": "Key", "Icon": "icon",
         "States": [{"Image": "off", "Title": "Off"}, {"Image": "on", "Title": "On"}]},
        {"UUID": "com.example.fake.dial", "Name": "Dial", "Icon": "icon", "States": [{}],
         "Controllers": ["Encoder"], "Encoder": {"layout": "layouts/own.json"}}
    ]
}"##;

const LAYOUT: &str = r##"{"id": "own", "items": [
    {"key": "title", "type": "text", "rect": [0, 0, 200, 20]},
    {"key": "level", "type": "bar", "rect": [0, 50, 200, 20], "value": 10}]}"##;

const KEY: &str = "com.example.fake/com.example.fake.key";
const DIAL: &str = "com.example.fake/com.example.fake.dial";
const ID: &str = "com.example.fake";

/// Presses a key that makes the plugin send these messages.
fn say(bench: &mut Bench, messages: Value) {
    let item = || String::from("key");
    let settings = json!({ "send": messages });
    let changed = ToProvider::Settings {
        item: item(),
        settings,
    };
    bench.tell(ID, changed);
    bench.tell(ID, ToProvider::KeyDown { item: item() });
}

fn heard(bench: &Bench, event: &str) -> Vec<Value> {
    let log = bench.log(ID);
    let events = log.lines().filter_map(|line| line.strip_prefix("got "));
    // The last line may be written just now.
    let events = events.filter_map(|line| serde_json::from_str::<Value>(line).ok());
    events.filter(|message| message["event"] == event).collect()
}

#[test]
fn plugins_in_the_format_of_elgato() {
    let home = home("elgato");
    let folder = home.join("data/plugins/com.example.fake.sdPlugin");
    write(folder.join("manifest.json"), MANIFEST);
    write(folder.join("fake"), FAKE);
    write(folder.join("layouts/own.json"), LAYOUT);
    for picture in ["icon.svg", "off.svg", "on.svg", "extra.svg"] {
        write(
            folder.join(picture),
            "<svg xmlns='http://www.w3.org/2000/svg'/>",
        );
    }
    let mac = home.join("data/plugins/com.example.mac.sdPlugin");
    write(
        mac.join("manifest.json"),
        &MANIFEST.replace("\"fake\"", "\"Fake.app\""),
    );
    let mut bench = Bench::start(home);
    let list = bench.host.list();
    assert_eq!((list[0].name.as_str(), list[0].running), ("Fake", false));
    assert!(list[1].problem.as_ref().unwrap().contains("Fake.app"));

    // It is drawn at once, from the manifest.
    bench.show("key", KEY, json!({"a": 1}), Place::Key);
    let first = bench.drawing("key", |_| true);
    let first = serde_json::to_string(&first).unwrap();
    assert!(
        first.contains("off.svg") && first.contains("Off"),
        "{first}"
    );
    until("willAppear", || heard(&bench, "willAppear").len() == 1);
    assert!(bench.log(ID).contains("info com.example.fake 7"));
    assert_eq!(heard(&bench, "deviceDidConnect")[0]["device"], "TEST1");
    let appeared = &heard(&bench, "willAppear")[0];
    // The sixth key, in the second row of four.
    assert_eq!(
        appeared["payload"]["coordinates"],
        json!({"column": 1, "row": 1})
    );
    assert_eq!(appeared["context"], "key");
    assert_eq!(appeared["action"], "com.example.fake.key");
    assert_eq!(appeared["payload"]["settings"], json!({"a": 1}));

    // The plugin does not hear that the user gave the key another look. The plugin answers in
    // order, so a second key shows that nothing came before it.
    bench.show("key", KEY, json!({"a": 1}), Place::Key);
    bench.show("second", KEY, json!({}), Place::Key);
    until("willAppear", || heard(&bench, "willAppear").len() == 2);
    assert_eq!(heard(&bench, "willAppear")[1]["context"], "second");
    assert!(heard(&bench, "willDisappear").is_empty());
    bench.tell(
        ID,
        ToProvider::Hide {
            item: "second".into(),
        },
    );
    until("willDisappear", || {
        heard(&bench, "willDisappear").len() == 1
    });
    assert_eq!(appeared["payload"]["controller"], "Keypad");
    assert_eq!(appeared["payload"]["state"], 0);

    // Titles, pictures and states.
    let title = json!([
        {"event": "setImage", "payload": {"image": "extra.svg", "state": 0}},
        {"event": "setTitle", "payload": {"title": "Not here", "target": 2}},
        {"event": "setTitle", "payload": {"title": "Two\nlines"}},
    ]);
    say(&mut bench, title);
    let drawing = bench.drawing("key", |text| text.contains("lines"));
    let drawing = serde_json::to_string(&drawing).unwrap();
    assert!(drawing.contains("extra.svg") && !drawing.contains("Not here"));
    bench.tell(ID, ToProvider::KeyUp { item: "key".into() });
    bench.drawing("key", |text| text.contains("on.svg"));
    until("keyUp", || heard(&bench, "keyUp").len() == 1);
    assert_eq!(heard(&bench, "keyUp")[0]["payload"]["state"], 1);
    say(
        &mut bench,
        json!([{"event": "setState", "payload": {"state": 0}}]),
    );
    bench.drawing("key", |text| text.contains("extra.svg"));

    // Settings, global settings and feedback.
    let others = json!([
        {"event": "setGlobalSettings", "payload": {"token": "x"}},
        {"event": "getGlobalSettings", "id": "7"},
        {"event": "openUrl", "payload": {"url": "file:///etc/passwd"}},
        {"event": "logMessage", "payload": {"message": "a note"}},
        {"event": "setSettings", "payload": {"new": true}},
        {"event": "getSettings"},
        {"event": "showOk"},
        {"event": "showAlert"},
    ]);
    say(&mut bench, others);
    assert_eq!(bench.settings("key"), json!({"new": true}));
    bench.wait("ok", |_, message| {
        matches!(message, FromProvider::Done { .. }).then_some(())
    });
    bench.wait("alert", |_, message| {
        matches!(message, FromProvider::Failed { .. }).then_some(())
    });
    until("the settings", || {
        let answers = heard(&bench, "didReceiveSettings");
        answers
            .iter()
            .any(|m| m["payload"]["settings"] == json!({"new": true}))
    });
    let globals = &heard(&bench, "didReceiveGlobalSettings")[0];
    assert_eq!(globals["payload"]["settings"], json!({"token": "x"}));
    assert_eq!(globals["id"], "7");
    let log = bench.log(ID);
    assert!(log.contains("a note") && log.contains("an address was not opened"));
    let saved = bench.home.join("config/plugins/com.example.fake.json");
    let mode = saved.metadata().unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);

    // A dial with a layout of the plugin, and then one with a documented name.
    let feedback = json!({"send": [
        {"event": "setFeedback", "payload": {"title": "Loud", "level": {"value": 90}}},
        {"event": "setFeedbackLayout", "payload": {"layout": "$A1"}},
        {"event": "setFeedback", "payload": {"value": "90 %"}},
    ]});
    bench.show("dial", DIAL, feedback, Place::Strip);
    bench.drawing("dial", |text| text.contains(r#""text":"Dial""#));
    let press = ToProvider::DialDown {
        item: "dial".into(),
        dial: 2,
    };
    bench.tell(ID, press);
    bench.drawing("dial", |text| text.contains("Loud"));
    bench.drawing("dial", |text| {
        text.contains("90 %") && text.contains("icon.svg")
    });
    let turn = ToProvider::DialTurn {
        item: "dial".into(),
        dial: 2,
        steps: -3,
        pressed: true,
    };
    bench.tell(ID, turn);
    let tap = ToProvider::Tap {
        item: "dial".into(),
        x: 10,
        y: 20,
        long: true,
    };
    bench.tell(ID, tap);
    until("touchTap", || heard(&bench, "touchTap").len() == 1);
    let turned = &heard(&bench, "dialRotate")[0]["payload"];
    assert_eq!(
        (&turned["ticks"], &turned["pressed"]),
        (&json!(-3), &json!(true))
    );
    assert_eq!(turned["coordinates"]["column"], 2);
    let tapped = &heard(&bench, "touchTap")[0]["payload"];
    assert_eq!(
        (&tapped["tapPos"], &tapped["hold"]),
        (&json!([10, 20]), &json!(true))
    );

    bench.tell(ID, ToProvider::Hide { item: "key".into() });
    until("willDisappear", || {
        heard(&bench, "willDisappear").len() == 2
    });
    assert!(
        bench
            .host
            .open_settings_page("key", "nobody/x", &json!({}))
            .is_err()
    );
}
