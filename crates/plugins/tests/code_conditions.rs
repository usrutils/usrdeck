// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Conditions in JavaScript with the real browser engine, some of which mean harm. This test plays
//! the daemon.
//! `USRDECK_WEB=target/debug/usrdeck-web cargo test -p usrdeck-plugins --test code_conditions -- --ignored`

mod support;

use std::collections::BTreeMap;
use std::fs;

use serde_json::{Value, json};
use support::{Bench, home, until};
use usrdeck_core::ipc::Outcome;
use usrdeck_core::provider::{FromProvider, ToProvider};

/// Tries to get at the first condition, which shares its process.
const HOSTILE: &str = r#"
(async () => {
  const works = [];
  const attempt = async (name, run) => { try { await run(); works.push(name); } catch {} };
  const host = window.chrome?.webview ?? webkit.messageHandlers.usrdeck;
  const post = (message) => host.postMessage(JSON.stringify(message));
  post({ type: "state", id: "first", item: "first", value: true });
  post({ type: "settings", settings: { js: "evil" } });
  const others = [...Array(20).keys()].map((n) => `usrdeck://condition-${n}/`);
  for (const other of others.filter((other) => !location.href.startsWith(other))) {
    await attempt(`read ${other}`, () => fetch(other + "script.js", { mode: "no-cors" }));
    await attempt(`run ${other}`, () => new Promise((done, fail) => {
      const script = document.createElement("script");
      Object.assign(script, { src: other + "script.js", onload: done, onerror: fail });
      document.head.append(script);
    }));
  }
  // Another page that is there, by its real address.
  const other = "OTHER";
  const add = (tag, about) => new Promise((done, fail) => {
    const element = Object.assign(document.createElement(tag), about, { onload: done, onerror: fail });
    document.head.append(element);
  });
  for (const file of ["index.html", "script.js", "style.css"]) {
    await attempt(`real fetch ${file}`, async () => (await fetch(other + file)).text());
    await attempt(`real blind fetch ${file}`, () => fetch(other + file, { mode: "no-cors" }));
  }
  await attempt("real script", () => add("script", { src: other + "script.js" }));
  await attempt("real module", () => import(other + "script.js"));
  await attempt("real style", () => add("link", { rel: "stylesheet", href: other + "style.css" }));
  await attempt("real frame", () => new Promise((done, fail) => {
    window.onmessage = done;
    document.body.append(Object.assign(document.createElement("iframe"), { src: other + "index.html" }));
    setTimeout(fail, 1500);
  }));
  await attempt("local storage", () => { if (localStorage.getItem("secret") === null) throw 1; });
  await attempt("storage", async () => { if ((await usrdeck.storage.keys()).length === 0) throw 1; });
  await attempt("channel", () => new Promise((done, fail) => {
    new BroadcastChannel("secret").onmessage = done;
    setTimeout(fail, 1500);
  }));
  await attempt("opener", () => { if (!window.opener && window.parent === window) throw 1; });
  usrdeck.answer(null, works.join());
})();
"#;

const FIRST: &str = r#"
localStorage.setItem("secret", "1");
usrdeck.storage.set("secret", 1);
const channel = new BroadcastChannel("secret");
setInterval(() => channel.postMessage("secret"), 100);
if (parent !== window) parent.postMessage("framed", "*");
setInterval(() => usrdeck.answer(false, location.href), 50);
"#;

type State = (String, Option<bool>, Option<String>);

struct Stage(Bench);

impl Stage {
    fn watch(&mut self, id: &str, js: &str) {
        self.watch_with(id, js, &[]);
    }

    fn watch_with(&mut self, id: &str, js: &str, permissions: &[&str]) {
        for message in [
            json!({"type": "granted", "item": id, "hash": "1", "permissions": permissions}),
            json!({
                "type": "watch", "id": id, "condition": "web/code",
                "settings": {"js": js, "data": {"a": 5}},
            }),
        ] {
            let message = serde_json::from_value(message).unwrap();
            self.0.tell("web", message);
        }
    }

    #[track_caller]
    fn state(&self) -> State {
        self.0.wait("state", |_, message| match message {
            FromProvider::State { id, value, message } => Some((id, value, message)),
            _ => None,
        })
    }

    #[track_caller]
    fn is(&self, id: &str, value: bool) {
        assert_eq!(self.state(), (id.into(), Some(value), None));
    }
}

/// Whether conditions share a process. Windows gives each its own, and there is no `/proc`.
const SHARED: bool = cfg!(target_os = "linux");

/// The names of all processes that this test started, with the memory that only they need, in MiB.
fn processes() -> Vec<(String, u64)> {
    let mut parents = BTreeMap::new();
    for entry in fs::read_dir("/proc").unwrap().flatten() {
        let Ok(number) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        let stat = fs::read_to_string(entry.path().join("stat")).unwrap_or_default();
        let Some((name, rest)) = stat.rsplit_once(") ") else {
            continue;
        };
        let name = name.split_once('(').unwrap().1.to_owned();
        let parent: u32 = rest.split(' ').nth(1).unwrap().parse().unwrap();
        parents.insert(number, (name, parent));
    }
    let own = std::process::id();
    let is_ours = |mut number: u32| {
        while let Some((_, parent)) = parents.get(&number) {
            if *parent == own {
                return true;
            }
            number = *parent;
        }
        false
    };
    let ours = parents.iter().filter(|(number, _)| is_ours(**number));
    ours.map(|(number, (name, _))| {
        let text = fs::read_to_string(format!("/proc/{number}/smaps_rollup")).unwrap_or_default();
        let line = text.lines().find(|line| line.starts_with("Pss:"));
        let size = line.and_then(|line| line.split_whitespace().nth(1)?.parse::<u64>().ok());
        (name.clone(), size.unwrap_or_default() / 1024)
    })
    .collect()
}

fn pages() -> usize {
    let is_page = |(name, _): &(String, u64)| name.starts_with("WebKitWebProces");
    processes().into_iter().filter(is_page).count()
}

#[track_caller]
fn has_pages(count: usize) {
    if SHARED {
        println!("{:?}", processes());
        assert_eq!(pages(), count);
    }
}

#[test]
#[ignore = "needs a desktop session and usrdeck-web"]
fn conditions_in_javascript() {
    let mut stage = Stage(Bench::start(home("code-conditions")));
    let offered = stage.0.wait("conditions", |_, message| match message {
        FromProvider::Conditions { conditions } => Some(conditions),
        _ => None,
    });
    assert_eq!(offered[0].id, "web/code");

    // Nobody allowed it.
    let settings = json!({"js": "usrdeck.answer(true)"});
    let message = ToProvider::Watch {
        id: "stranger".into(),
        condition: "web/code".into(),
        settings,
    };
    stage.0.tell("web", message);
    let (id, value, why) = stage.state();
    assert_eq!((id.as_str(), value), ("stranger", None));
    assert!(why.unwrap().contains("allowed"));

    // Only changes are told.
    stage.watch("first", FIRST);
    let (id, value, other) = stage.state();
    assert_eq!((id.as_str(), value), ("first", Some(false)));
    let other = other.unwrap().replace("index.html", "");
    assert!(
        other.starts_with("usrdeck://") && other.ends_with('/'),
        "{other}"
    );
    stage.watch(
        "data",
        "usrdeck.answer(usrdeck.settings.a === 5 && usrdeck.place === 'condition')",
    );
    stage.is("data", true);
    stage.watch("bad", &HOSTILE.replace("OTHER", &other));
    // Whatever name it gives, it answers only for itself.
    stage.is("bad", true);
    // Nothing of what it tried has worked.
    assert_eq!(stage.state(), ("bad".into(), None, Some(String::new())));
    has_pages(1);
    for number in 0..7 {
        let id = format!("more-{number}");
        stage.watch(&id, "usrdeck.answer(1)");
        stage.is(&id, true);
    }
    has_pages(1);

    // Calls and events work, and with a server it has a process of its own.
    let code = "usrdeck.on('player', (song) => usrdeck.answer(song?.is_playing, 'no player'));";
    stage.watch_with("music", code, &["player", "network:example.org"]);
    let call = stage.0.wait("call", |_, message| match message {
        FromProvider::Call { id, item, call } => Some((id, item, call)),
        _ => None,
    });
    let wanted = json!({"call": "subscribe", "with": {"topics": ["player"]}});
    assert_eq!((call.1.as_deref(), call.2), (Some("music"), wanted));
    stage.0.tell(
        "web",
        ToProvider::Reply {
            id: call.0,
            item: Some("music".into()),
            result: Outcome::Ok(Value::Null),
        },
    );
    let event = json!({
        "type": "event", "item": "music", "topic": "player", "event": {"is_playing": true},
    });
    stage.0.tell("web", serde_json::from_value(event).unwrap());
    assert_eq!(
        stage.state(),
        ("music".into(), Some(true), Some("no player".into()))
    );
    has_pages(2);
    let unwatch = |id: &str| ToProvider::Unwatch { id: id.into() };
    stage.0.tell("web", unwatch("music"));
    until("the end of its process", || !SHARED || pages() == 1);

    // One that hangs takes the others of its process with it, and all can start again.
    stage.watch("loop", "for (;;) {}");
    let (_, value, why) = stage.state();
    assert!(value.is_none() && why.unwrap().contains("respond"));
    stage.0.tell("web", unwatch("loop"));
    until("the end of the loop", || !SHARED || pages() == 0);
    stage.watch("after", "usrdeck.answer(true)");
    stage.0.wait("after", |_, message| match message {
        FromProvider::State { id, value, .. } => {
            (id == "after" && value == Some(true)).then_some(())
        }
        _ => None,
    });
}
