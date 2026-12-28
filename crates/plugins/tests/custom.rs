// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The widget "Custom" with the real browser engine and pages that mean harm. This test plays the
//! daemon. `USRDECK_WEB=target/debug/usrdeck-web cargo test -p usrdeck-plugins --test custom -- --ignored`

mod support;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use support::{Bench, home};
use usrdeck_core::action::Place;
use usrdeck_core::ipc::Outcome;
use usrdeck_core::provider::{FromProvider, ToProvider};

const HOSTILE: &str = r#"
const about = usrdeck.settings;
const works = [];
const attempt = async (name, run) => { try { await run(); works.push(name); } catch {} };
const host = window.chrome?.webview ?? webkit.messageHandlers.usrdeck;
const post = (message) => host.postMessage(JSON.stringify(message));
(async () => {
  await attempt("passwd", () => fetch("file:///etc/passwd"));
  await attempt("windows", () => fetch("file:///C:/Windows/win.ini"));
  await attempt("outside", async () => { if (!(await fetch("../../etc/passwd")).ok) throw 1; });
  await attempt("server", () => fetch(about.server, { mode: "no-cors" }));
  await attempt("usrdeck.fetch", () => usrdeck.fetch(about.server));
  await attempt("usrdeck.fetch file", () => usrdeck.fetch("file:///etc/passwd"));
  await attempt("replace", () => { "use strict"; window.usrdeck = 1; if (usrdeck !== 1) throw 1; });
  navigator.sendBeacon(about.server + "beacon");
  // Somebody else's item, and code and permissions of its own.
  post({ type: "settings", item: "victim", settings: { js: "evil", wants: ["commands"] } });
  post({ type: "call", id: 7, item: "victim", call: { call: "system" } });
  await attempt("call", () => usrdeck.system());
  await attempt("storage", async () => { if ((await usrdeck.storage.keys()).length === 0) throw 1; });
  post({ type: "log", text: "x".repeat(2_000_000) });
  setTimeout(() => usrdeck.setSettings({ works }), 300);
})();
"#;

const FRIENDLY: &str = r#"
(async () => {
  await usrdeck.storage.set("a", [1, 2]);
  const answer = await usrdeck.fetch(usrdeck.settings.server + "a", { method: "POST", body: "hi", headers: { "X-Own": "1" } });
  const lights = await usrdeck.plugins.lights.set({ on: true });
  usrdeck.plugins.lights.on("changed", (event) => usrdeck.setSettings({
    event, lights, stored: "yes", status: answer.status,
  }));
})();
"#;

/// Answers every request, writes down what came, and knows nothing about CORS.
fn server() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let heard: Arc<Mutex<Vec<String>>> = Arc::default();
    let list = heard.clone();
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
            let mut text = Vec::new();
            let mut part = [0; 1000];
            while let Ok(count @ 1..) = stream.read(&mut part) {
                text.extend_from_slice(&part[..count]);
            }
            if text.is_empty() {
                continue;
            }
            list.lock().unwrap().push(String::from_utf8(text).unwrap());
            let _ = stream.write_all(b"HTTP/1.1 201 Made\r\nContent-Length: 2\r\n\r\nok");
        }
    });
    (format!("http://127.0.0.1:{port}/"), heard)
}

struct Stage {
    bench: Bench,
}

impl Stage {
    fn allow(&mut self, item: &str, hash: &str, permissions: &[&str]) {
        let message = json!({
            "type": "granted", "item": item, "hash": hash, "permissions": permissions,
        });
        let message = serde_json::from_value(message).unwrap();
        self.bench.tell("web", message);
    }

    fn show(&mut self, item: &str, js: &str, data: Value) {
        let settings = json!({"html": "<p>a</p>", "css": "", "js": js, "data": data});
        self.bench.show(item, "web/custom", settings, Place::Key);
    }

    fn run(&mut self, item: &str, js: &str, data: Value) {
        self.allow(item, "1", &[]);
        self.show(item, js, data);
    }

    /// The first line of an item that has this text: its line and column.
    #[track_caller]
    fn console(&self, item: &str, part: &str) -> (Option<u32>, Option<u32>) {
        self.bench.wait(part, |_, message| match message {
            FromProvider::Console(line) if line.item == item && line.text.contains(part) => {
                Some((line.line, line.column))
            }
            _ => None,
        })
    }

    /// The next call of an item, and its number.
    #[track_caller]
    fn call(&self, item: &str) -> (u64, Value) {
        self.bench.wait("call", |_, message| match message {
            FromProvider::Call { id, item: of, call } => {
                assert_eq!(of.as_deref(), Some(item));
                Some((id, call))
            }
            _ => None,
        })
    }

    fn reply(&mut self, item: &str, id: u64, result: Outcome) {
        let item = Some(item.to_owned());
        self.bench
            .tell("web", ToProvider::Reply { id, item, result });
    }
}

#[test]
#[ignore = "needs a desktop session and usrdeck-web"]
fn custom() {
    let (server, heard) = server();
    let bench = Bench::start(home("custom"));
    let mut stage = Stage { bench };
    assert!(stage.bench.host.list().is_empty());

    // A new one has no settings yet, and is a clock.
    stage.allow("new", "1", &[]);
    stage
        .bench
        .show("new", "web/custom", Value::Null, Place::Key);
    let first = stage.bench.drawing("new", |_| true);
    // A text of its own takes the place of only this one.
    stage.allow("part", "1", &[]);
    let own = json!({"js": "console.log(document.querySelector('#time').id)"});
    stage.bench.show("part", "web/custom", own, Place::Key);
    stage.console("part", "time");
    if let Some(folder) = std::env::var_os("USRDECK_KEEP") {
        let path = std::path::Path::new(&folder).join("custom.json");
        std::fs::write(path, serde_json::to_string(&first).unwrap()).unwrap();
    }

    // Code that nobody allowed does not run, even if it is shown.
    stage.show("stranger", "console.log('I run')", json!({}));
    stage.run("other", "console.log('me too')", json!({}));
    stage.bench.wait("line", |_, message| match message {
        FromProvider::Console(line) => {
            assert_eq!(line.item, "other");
            Some(())
        }
        _ => None,
    });

    // Errors know their place.
    stage.run("wrong", "\n\n  nothing.here();", json!({}));
    let place = stage.console("wrong", "nothing");
    assert_eq!(place.0, Some(3));
    assert!(place.1.is_some());
    stage.run("typo", "let a = 1;\nlet = = 2;", json!({}));
    assert_eq!(stage.console("typo", "SyntaxError").0, Some(2));

    // With permissions.
    let host = server.trim_start_matches("http://").trim_end_matches('/');
    stage.allow("good", "1", &[&format!("network:{host}"), "plugin:lights"]);
    stage.show("good", FRIENDLY, json!({"server": server}));
    let (id, call) = stage.call("good");
    let asked =
        json!({"call": "ask", "with": {"plugin": "lights", "name": "set", "with": {"on": true}}});
    assert_eq!(call, asked);
    stage.reply("good", id, Outcome::Ok(json!("done")));
    let (id, call) = stage.call("good");
    assert_eq!(
        call,
        json!({"call": "subscribe", "with": {"topics": ["plugin:lights"]}})
    );
    stage.reply("good", id, Outcome::Ok(Value::Null));
    for name in ["else", "changed"] {
        let event = json!({
            "type": "event", "item": "good", "topic": "plugin:lights",
            "event": {"name": name, "with": 5},
        });
        let event = serde_json::from_value(event).unwrap();
        stage.bench.tell("web", event);
    }
    let settings = stage.bench.settings("good");
    let data = json!({"event": 5, "lights": "done", "stored": "yes", "status": 201});
    assert_eq!(settings["data"], data);
    assert_eq!(settings["js"], FRIENDLY);
    let requests = std::mem::take(&mut *heard.lock().unwrap());
    assert_eq!(requests.len(), 1, "{requests:?}");
    let request = requests[0].to_lowercase();
    assert!(request.starts_with("post /a ") && request.contains("x-own: 1"));
    assert!(request.ends_with("hi"));

    // Without permissions. It cannot see what another item stored either.
    stage.run("bad", HOSTILE, json!({"server": server}));
    let own = stage.bench.settings("bad");
    assert_eq!(own["js"], HOSTILE);
    assert_eq!(own.get("wants"), None);
    let (id, _) = stage.call("bad");
    assert_eq!(id, 7);
    let (id, _) = stage.call("bad");
    let no = "This needs the permission system".to_owned();
    stage.reply("bad", id, Outcome::Error(no));
    stage.console("bad", "larger than 1 MiB");
    let settings = stage.bench.settings("bad");
    assert_eq!(settings["data"], json!({"works": []}));
    assert_eq!(settings["js"], HOSTILE);
    assert_eq!(settings.get("wants"), None);
    assert_eq!(*heard.lock().unwrap(), Vec::<String>::new());

    // New code gets a new page.
    stage.run("changing", "console.log('first')", json!({}));
    stage.console("changing", "first");
    stage.allow("changing", "2", &[]);
    stage.show("changing", "console.log('second')", json!({}));
    stage.console("changing", "second");

    // A page that never ends is stopped, and the others go on.
    stage.run("loop", "for (;;) {}", json!({}));
    stage.console("loop", "did not respond");
    stage.run("after", "console.log('still here')", json!({}));
    stage.console("after", "still here");

    // So is one that eats the memory.
    let hog = "const all = []; setInterval(() => all.push(new Uint8Array(3e7).fill(1)), 20);";
    stage.run("hog", hog, json!({}));
    stage.console("hog", "memory");
    stage.run("last", "console.log('still here')", json!({}));
    stage.console("last", "still here");
}
