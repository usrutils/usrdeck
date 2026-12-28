// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Pages with code of others, which try what they may not do.

mod routines;

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::sync::mpsc::{Sender, channel, sync_channel};
use std::thread::JoinHandle;

use serde_json::json;
use usrdeck_core::api::{Api as Offer, MOST_OPEN, MOST_PER_SECOND, Topic};
use usrdeck_core::grant::{Permission, SubjectKind, hash_item};
use usrdeck_core::ipc::PluginKind;
use usrdeck_core::local::Stream;
use usrdeck_core::paths;
use usrdeck_core::provider::Outbox;

use super::*;
use crate::server;
use crate::services::{Ask, Order, Services, Source};
use crate::testing::Folder;

const PATIENCE: Duration = Duration::from_secs(5);
const ITEM: SubjectKind = SubjectKind::Item;

pub(super) struct Plain;

impl Painter for Plain {
    fn paint(&mut self, _: &Drawing, width: u32, height: u32) -> RgbaImage {
        RgbaImage::new(width, height)
    }

    fn apply(&self, drawing: Drawing, _: &Look, _: u32, _: u32) -> Drawing {
        drawing
    }
}

/// Only passes on what it hears.
struct Ear(&'static str, Sender<(&'static str, ToProvider)>);

impl Provider for Ear {
    fn name(&self) -> &str {
        self.0
    }

    fn handle(&mut self, message: ToProvider) {
        let _ = self.1.send((self.0, message));
    }
}

/// `web` shows pages, `lights` offers something, `greedy` wants something for itself, and `radio`
/// comes with usrdeck.
pub(super) struct Four {
    pub(super) new: Vec<Box<dyn Provider>>,
    radio: Box<dyn Fn() -> Box<dyn Provider>>,
    is_removed: bool,
}

impl Four {
    pub(super) fn new(is_removed: bool, radio: impl Fn() -> Box<dyn Provider> + 'static) -> Self {
        let radio = Box::new(radio);
        Self {
            new: if is_removed {
                Vec::new()
            } else {
                vec![radio()]
            },
            radio,
            is_removed,
        }
    }
}

impl Plugins for Four {
    fn list(&self) -> Vec<PluginInfo> {
        let info = |id: &str| PluginInfo {
            id: id.into(),
            name: id.to_uppercase(),
            version: String::new(),
            author: String::new(),
            kind: PluginKind::Native,
            running: true,
            problem: None,
            removed: false,
            changed: false,
            options: None,
            wants: Vec::new(),
            // A host that says so does not make it true.
            granted: Some(vec![Permission::Commands]),
            hash: format!("hash of {id}"),
            apis: Vec::new(),
        };
        let lights = PluginInfo {
            apis: std::iter::once("color")
                .chain(usrdeck_core::soundboard::APIS.map(|(name, _)| name))
                .map(|name| Offer {
                    name: name.into(),
                    note: String::new(),
                })
                .collect(),
            ..info("lights")
        };
        let greedy = PluginInfo {
            wants: vec![Permission::Profiles],
            ..info("greedy")
        };
        let radio = PluginInfo {
            kind: PluginKind::BuiltIn,
            running: !self.is_removed,
            removed: self.is_removed,
            apis: vec![Offer {
                name: "tune".into(),
                note: "Changes the station".into(),
            }],
            ..info("radio")
        };
        vec![radio, info("web"), lights, greedy]
    }

    fn take_providers(&mut self) -> Vec<Box<dyn Provider>> {
        std::mem::take(&mut self.new)
    }

    fn open_settings_page(&mut self, _: &str, _: &str, _: &Value) -> Result<(), String> {
        Ok(())
    }

    fn set_deck(&mut self, _: Option<DeckInfo>) {}
    fn reload(&mut self) {}

    fn check_draft(&self, _: &str) -> Result<(), String> {
        Err("there is no such draft".into())
    }

    fn install(&mut self, _: &str) -> Result<(), String> {
        unreachable!("nothing passes the check")
    }

    fn remove(&mut self, _: &str) -> Result<(), String> {
        self.is_removed = true;
        Ok(())
    }

    fn restore(&mut self, _: &str) -> Result<(), String> {
        self.is_removed = false;
        self.new.push((self.radio)());
        Ok(())
    }

    fn look_at(&mut self, _: BTreeSet<String>) {}
    fn stop(&mut self) {}
}

/// Answers `System` at once and leaves the rest open.
struct Recorder(Sender<(u64, Ask)>, SyncSender<Event>);

impl Services for Recorder {
    fn ask(&mut self, id: u64, order: Order) {
        let Order::Ask(ask) = order else { return };
        if ask == Ask::System {
            let result = Ok(json!({"cpu": 7}));
            let _ = self.1.try_send(Event::Answer(Answer::Reply { id, result }));
        }
        let _ = self.0.send((id, ask));
    }

    fn watch(&mut self, _: Source, _: bool) {}
}

struct Stage {
    folder: Folder,
    events: SyncSender<Event>,
    outbox: Outbox,
    heard: Receiver<(&'static str, ToProvider)>,
    asked: Receiver<(u64, Ask)>,
    socket: BufReader<Stream>,
    thread: Option<JoinHandle<()>>,
}

fn code(js: &str, wants: &[&str]) -> Value {
    json!({"html": "<p>", "js": js, "wants": wants})
}

/// A key for each item.
fn profile(items: &[(&str, Value)]) -> Profile {
    let keys: serde_json::Map<String, Value> = items
        .iter()
        .enumerate()
        .map(|(key, (id, settings))| {
            let item = json!({"id": id, "action": "web/custom", "settings": settings});
            (key.to_string(), item)
        })
        .collect();
    serde_json::from_value(json!({
        "format": 1, "id": "test", "name": "Test",
        "pages": [{"id": "p", "name": "P", "keys": keys}, {"id": "q", "name": "Q"}],
    }))
    .unwrap()
}

impl Stage {
    fn start(items: &[(&str, Value)]) -> Self {
        let folder = Folder::new();
        let profiles = folder.0.join("profiles");
        fs::create_dir_all(&profiles).unwrap();
        let text = serde_json::to_string(&profile(items)).unwrap();
        fs::write(profiles.join("test.json"), text).unwrap();
        let (events, inbox) = sync_channel(256);
        let sender = events.clone();
        let finder = Decks::start(vec![Simulated::default()], move |event| {
            let _ = sender.send(Event::Deck(event));
        });
        let sender = events.clone();
        let notify = move || {
            let _ = sender.send(Event::Mail);
        };
        let (mailbox, outbox) = Mailbox::start(notify).unwrap();
        let (ear, heard) = channel();
        let (asks, asked) = channel();
        let paths = Paths {
            profiles,
            state: folder.0.join("state.json"),
            settings: folder.0.join("settings.json"),
            stats: folder.0.join("stats"),
            grants: folder.0.join("grants.json"),
            pictures: None,
        };
        let new: Vec<Box<dyn Provider>> = ["web", "lights", "greedy"]
            .map(|name| Box::new(Ear(name, ear.clone())) as Box<dyn Provider>)
            .into();
        let board: Box<dyn Provider> = Box::new(Ear("soundboard", ear.clone()));
        let own = events.clone();
        let file = folder.0.join("plugins.json");
        let thread = std::thread::spawn(move || {
            let services = Recorder(asks, own.clone());
            let mut plugins = Four::new(false, move || Box::new(Ear("radio", ear.clone())));
            plugins.new.extend(new);
            let (painter, plugins) = (Box::new(Plain), Box::new(plugins));
            let mut daemon =
                Daemon::new(paths, own, mailbox, finder, painter, plugins, None).unwrap();
            daemon.set_services(Box::new(services));
            daemon.keep_options(file);
            daemon.add_providers(vec![board], false);
            daemon.run(inbox);
        });
        let path = paths::socket_in(&folder.0);
        fs::create_dir_all(folder.0.join("run")).unwrap();
        server::start(&path, events.clone()).unwrap();
        let stream = Stream::connect(&path).unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        let mut stage = Self {
            folder,
            events,
            outbox,
            heard,
            asked,
            socket: BufReader::new(stream),
            thread: Some(thread),
        };
        // Without a deck, nothing is shown. The tests decide when the plugin tells what it has.
        let start = Instant::now();
        while stage.call(Call::Status).unwrap()["deck"].is_null() {
            assert!(start.elapsed() < PATIENCE);
        }
        stage
    }

    /// With the list of actions, as after a normal start.
    fn ready(items: &[(&str, Value)]) -> Self {
        let mut stage = Self::start(items);
        stage.announce();
        stage
    }

    fn announce(&mut self) {
        let field = |key: &str, language: &str| {
            let example = format!("example of {language}");
            json!({"key": key, "label": key, "type": "code", "language": language, "default": example})
        };
        let custom = json!({
            "id": "web/custom", "name": "Custom", "category": "Web", "icon": "",
            "places": ["key", "strip"], "fields": [field("html", "html"), field("js", "js")],
        });
        for (name, actions) in [
            ("web", json!([custom])),
            ("lights", json!([])),
            ("greedy", json!([])),
        ] {
            let actions = serde_json::from_value(actions).unwrap();
            self.send(name, FromProvider::Actions { actions });
        }
        let start = Instant::now();
        while self.call(Call::Actions).unwrap() == json!([]) {
            assert!(start.elapsed() < PATIENCE);
        }
    }

    fn send(&self, name: &str, message: FromProvider) {
        self.outbox.send((name.into(), message)).unwrap();
    }

    fn call(&mut self, call: Call) -> Result<Value, String> {
        let request = Request { id: 1, call };
        let text = serde_json::to_string(&request).unwrap();
        writeln!(self.socket.get_mut(), "{text}").unwrap();
        loop {
            let mut line = String::new();
            self.socket.read_line(&mut line).unwrap();
            if let Message::Reply { result, .. } = serde_json::from_str(&line).unwrap() {
                return match result {
                    Outcome::Ok(value) => Ok(value),
                    Outcome::Error(error) => Err(error),
                };
            }
        }
    }

    fn states(&mut self) -> Vec<CodeState> {
        serde_json::from_value(self.call(Call::Code).unwrap()).unwrap()
    }

    fn state(&mut self, subject: &str) -> CodeState {
        let mut states = self.states().into_iter();
        states.find(|state| state.subject == subject).unwrap()
    }

    fn grant(&mut self, item: &str, permissions: &[&str]) -> Result<(), String> {
        let state = self.state(item);
        let permissions = permissions.iter().map(|name| name.parse().unwrap());
        let call = Call::Grant {
            kind: state.kind,
            subject: item.into(),
            hash: state.hash,
            permissions: permissions.collect(),
        };
        self.call(call).map(|_| ())
    }

    /// Everything up to now that is not only about pictures.
    fn hear(&self, provider: &str) -> Vec<ToProvider> {
        // The provider has a thread of its own.
        std::thread::sleep(Duration::from_millis(60));
        let all = self.heard.try_iter().filter(|(name, _)| *name == provider);
        let all = all.map(|(_, message)| message);
        all.filter(|message| !matches!(message, ToProvider::Units(_)))
            .collect()
    }

    #[track_caller]
    fn waits_for(&self, provider: &'static str, wanted: &ToProvider) {
        loop {
            let (name, message) = self.heard.recv_timeout(PATIENCE).expect("it did not come");
            if (name, &message) == (provider, wanted) {
                return;
            }
        }
    }

    /// What the page of an item gets for a call.
    fn page(&mut self, item: &str, call: Value) -> Result<Value, String> {
        self.asks("web", Some(item), 1, call);
        self.reply("web", 1)
    }

    fn asks(&self, provider: &str, item: Option<&str>, id: u64, call: Value) {
        let item = item.map(Into::into);
        self.send(provider, FromProvider::Call { id, item, call });
    }

    fn reply(&self, provider: &str, wanted: u64) -> Result<Value, String> {
        loop {
            let (name, message) = self.heard.recv_timeout(PATIENCE).expect("no reply");
            if let ToProvider::Reply { id, result, .. } = message
                && (name, id) == (provider, wanted)
            {
                return match result {
                    Outcome::Ok(value) => Ok(value),
                    Outcome::Error(error) => Err(error),
                };
            }
        }
    }

    fn saved(&mut self, item: &str) -> Value {
        let profiles = self.call(Call::Profiles).unwrap();
        let profiles: Vec<Profile> = serde_json::from_value(profiles).unwrap();
        profiles[0].find(item).unwrap().settings.clone()
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = self.events.send(Event::Stop);
        let result = self.thread.take().unwrap().join();
        if !std::thread::panicking() {
            result.unwrap();
        }
    }
}

fn is_shown(messages: &[ToProvider], id: &str) -> bool {
    let is_it =
        |message: &ToProvider| matches!(message, ToProvider::Show { item, .. } if item == id);
    messages.iter().any(is_it)
}

#[test]
fn code_from_outside_waits_for_the_user() {
    // Before the plugin has said that this action has code.
    let mut stage = Stage::start(&[("a", code("1", &["system"])), ("empty", json!({}))]);
    std::thread::sleep(FIRST_DRAWING);
    assert!(!is_shown(&stage.hear("web"), "a"));
    stage.announce();
    let heard = stage.hear("web");
    assert!(!is_shown(&heard, "a") && is_shown(&heard, "empty"));
    assert_eq!(stage.state("a").granted, None);
    assert_eq!(stage.state("empty").granted, Some(vec![]));
    let error = stage.page("a", json!({"call": "look"})).unwrap_err();
    assert_eq!(error, "this item is not on the deck");

    stage.grant("a", &["system"]).unwrap();
    let heard = stage.hear("web");
    let hash = stage.state("a").hash;
    let granted = ToProvider::Granted {
        item: Some("a".into()),
        hash,
        permissions: vec![Permission::System],
    };
    assert_eq!(heard[0], granted);
    assert!(is_shown(&heard, "a"));
    assert_eq!(
        stage.page("a", json!({"call": "system"})),
        Ok(json!({"cpu": 7}))
    );

    // The same code in another item, as after an import, starts from the beginning.
    let copy = profile(&[("b", code("1", &["system"]))]);
    stage.call(Call::SaveProfile(copy)).unwrap();
    assert_eq!(stage.state("b").granted, None);
    assert!(!is_shown(&stage.hear("web"), "b"));
}

#[test]
fn a_page_cannot_allow_itself_anything() {
    let mut stage = Stage::ready(&[("a", code("1", &["system", "commands"]))]);
    stage.grant("a", &["system"]).unwrap();
    let hash = stage.state("a").hash;
    for call in [
        json!({"call": "grant", "with": {"kind": "item", "subject": "a", "hash": hash, "permissions": ["commands"]}}),
        json!({"call": "save-code", "with": {"item": "a", "settings": {}}}),
        json!({"call": "code"}),
        json!({"call": "quit"}),
        json!("system"),
        json!(null),
    ] {
        let error = stage.page("a", call).unwrap_err();
        assert!(error.starts_with("this is no call"), "{error}");
    }
    for (call, needed) in [
        (
            json!({"call": "run", "with": {"program": "true"}}),
            "commands",
        ),
        (
            json!({"call": "run-action", "with": {"action": "builtin/run"}}),
            "commands",
        ),
        (json!({"call": "profiles"}), "profiles"),
        (
            json!({"call": "save-profile", "with": profile(&[])}),
            "profiles",
        ),
        (
            json!({"call": "input", "with": {"input": "key-down", "key": 1}}),
            "actions",
        ),
        (
            json!({"call": "open", "with": {"address": "https://example.org"}}),
            "open",
        ),
        (
            json!({"call": "ask", "with": {"plugin": "lights", "name": "color"}}),
            "plugin:lights",
        ),
        (
            json!({"call": "subscribe", "with": {"topics": ["system", "profiles"]}}),
            "profiles",
        ),
    ] {
        let error = stage.page("a", call).unwrap_err();
        assert_eq!(error, format!("not allowed: {needed}"));
    }
    assert!(stage.asked.try_iter().next().is_none());

    // Its settings are its code, so it can change only its data.
    let settings = json!({"js": "2", "wants": [], "data": {"n": 1}});
    let item = "a".into();
    stage.send("web", FromProvider::Settings { item, settings });
    let start = Instant::now();
    while stage.saved("a").get("data").is_none() {
        assert!(start.elapsed() < PATIENCE);
    }
    let saved = stage.saved("a");
    assert_eq!(
        (&saved["js"], &saved["data"]),
        (&json!("1"), &json!({"n": 1}))
    );
    assert_eq!(saved["wants"], json!(["system", "commands"]));
    let state = stage.state("a");
    assert_eq!(
        (state.hash, state.granted),
        (hash, Some(vec![Permission::System]))
    );
}

#[test]
fn the_user_allows_only_what_was_shown() {
    let mut stage = Stage::ready(&[("a", code("1", &["system"]))]);
    let state = stage.state("a");
    let grant = |subject: &str, hash: &str, permission: Permission| Call::Grant {
        kind: ITEM,
        subject: subject.into(),
        hash: hash.into(),
        permissions: vec![permission],
    };
    for (call, words) in [
        (grant("a", "0", Permission::System), "has changed"),
        (grant("a", "", Permission::System), "has changed"),
        (
            grant("a", &state.hash, Permission::Commands),
            "does not ask for commands",
        ),
        (grant("b", &state.hash, Permission::System), "is not there"),
    ] {
        let error = stage.call(call).unwrap_err();
        assert!(error.contains(words), "{error}");
    }
    assert_eq!(stage.state("a").granted, None);
    assert_eq!(hash_item("a", &code("1", &["system"])), state.hash);

    stage.grant("a", &["system"]).unwrap();
    assert!(is_shown(&stage.hear("web"), "a"));
    let revoke = Call::Revoke {
        kind: ITEM,
        subject: "a".into(),
    };
    stage.call(revoke).unwrap();
    assert_eq!(stage.hear("web"), [ToProvider::Hide { item: "a".into() }]);
    assert!(stage.page("a", json!({"call": "system"})).is_err());
}

#[test]
fn changed_code_loses_what_it_had() {
    let mut stage = Stage::ready(&[("a", code("1", &["system", "sound"]))]);
    stage.grant("a", &["system", "sound"]).unwrap();
    // This one stays open, see `Recorder`.
    stage.asks("web", Some("a"), 5, json!({"call": "sound"}));
    let (ticket, _) = stage.asked.recv_timeout(PATIENCE).unwrap();
    stage.hear("web");

    let changed = profile(&[("a", code("2", &["system", "sound"]))]);
    stage.call(Call::SaveProfile(changed)).unwrap();
    assert_eq!(stage.hear("web"), [ToProvider::Hide { item: "a".into() }]);
    assert_eq!(stage.state("a").granted, None);

    // The user allows less this time. The new page does not get the answer for the old one.
    stage.grant("a", &["system"]).unwrap();
    assert_eq!(
        stage.page("a", json!({"call": "sound"})),
        Err("not allowed: sound".into())
    );
    let result = Ok(json!("late"));
    let answer = Answer::Reply { id: ticket, result };
    stage.events.send(Event::Answer(answer)).unwrap();
    let heard = stage.hear("web");
    let is_reply = |message: &ToProvider| matches!(message, ToProvider::Reply { .. });
    assert!(!heard.iter().any(is_reply), "{heard:?}");
}

#[test]
fn code_that_the_user_types_keeps_what_it_had() {
    let mut stage = Stage::ready(&[
        ("a", code("1", &["system", "sound"])),
        ("b", code("1", &[])),
    ]);
    stage.grant("a", &["system", "sound"]).unwrap();
    let save = |item: &str, settings: Value| Call::SaveCode {
        item: item.into(),
        settings,
    };
    let call = save("a", code("2", &["system", "commands"]));
    let state: CodeState = serde_json::from_value(stage.call(call).unwrap()).unwrap();
    assert_eq!(state.wants, [Permission::System, Permission::Commands]);
    assert_eq!(state.granted, Some(vec![Permission::System]));
    assert!(is_shown(&stage.hear("web"), "a"));

    // Nobody allowed this one, and typing in it does not either.
    let state = stage.call(save("b", code("2", &[]))).unwrap();
    assert_eq!(state["granted"], Value::Null);
    let state = stage.call(save("a", json!({}))).unwrap();
    assert_eq!(state["granted"], json!([]));

    // A new item starts with the example, and what the user makes of it runs without a question.
    // It still has to ask for what it wants.
    let example = json!({"html": "example of html", "js": "example of js", "wants": ["system"]});
    let new = profile(&[("c", example.clone())]);
    stage.call(Call::SaveProfile(new)).unwrap();
    assert_eq!(stage.state("c").granted, Some(vec![]));
    let mut typed = example;
    typed["js"] = json!("mine");
    let state = stage.call(save("c", typed)).unwrap();
    assert_eq!(state["granted"], json!([]));
}

#[test]
fn a_flood_ends_at_the_limits() {
    let mut stage = Stage::ready(&[
        ("a", code("1", &["system", "sound"])),
        ("b", code("1", &["system"])),
    ]);
    stage.grant("a", &["system", "sound"]).unwrap();
    stage.grant("b", &["system"]).unwrap();
    for id in 100..5100 {
        stage.asks("web", Some("a"), id, json!({"call": "sound"}));
    }
    // The other page and the user do not notice.
    assert_eq!(
        stage.page("b", json!({"call": "system"})),
        Ok(json!({"cpu": 7}))
    );
    stage.call(Call::Status).unwrap();
    // All in one second, or in two when it is slow.
    let asked = stage.asked.try_iter().filter(|(_, ask)| *ask == Ask::Sound);
    let asked = asked.count();
    assert!(
        (1..=2 * MOST_PER_SECOND as usize).contains(&asked),
        "{asked}"
    );
    assert!(asked <= MOST_OPEN);

    std::thread::sleep(Duration::from_millis(1100));
    let long = "x".repeat(70 * 1024);
    let call = json!({"call": "notify", "with": {"title": long}});
    assert_eq!(stage.page("a", call), Err("the call is too long".into()));
}

#[test]
fn plugins_answer_only_what_they_were_asked() {
    let mut stage = Stage::ready(&[
        ("a", code("1", &["plugin:lights"])),
        ("b", code("1", &["plugin:lights"])),
    ]);
    stage.grant("a", &["plugin:lights"]).unwrap();
    stage.grant("b", &[]).unwrap();
    let ask =
        |name: &str| json!({"call": "ask", "with": {"plugin": "lights", "name": name, "with": 3}});
    let error = stage.page("a", ask("secret")).unwrap_err();
    assert_eq!(error, "LIGHTS does not offer secret");
    let topics = json!({"call": "subscribe", "with": {"topics": ["plugin:lights"]}});
    stage.page("a", topics).unwrap();

    stage.asks("web", Some("a"), 9, ask("color"));
    let id = loop {
        let (name, message) = stage.heard.recv_timeout(PATIENCE).unwrap();
        if let ToProvider::Ask {
            id,
            from,
            name: what,
            with,
            ..
        } = message
        {
            assert_eq!(
                (name, from.as_str(), what.as_str()),
                ("lights", "a", "color")
            );
            assert_eq!(with, json!(3));
            break id;
        }
    };
    let answer = |text: &str| FromProvider::Answer {
        id,
        result: Outcome::Ok(text.into()),
    };
    stage.send("greedy", answer("false"));
    stage.send("lights", answer("true"));
    assert_eq!(stage.reply("web", 9), Ok("true".into()));

    let emit = |name: &str| FromProvider::Emit {
        name: name.into(),
        with: json!(1),
    };
    stage.send("greedy", emit("forged"));
    stage.send("lights", emit("changed"));
    let event = ToProvider::Event {
        item: Some("a".into()),
        topic: Topic::Plugin("lights".into()),
        event: json!({"name": "changed", "with": 1}),
    };
    assert_eq!(stage.hear("web"), [event]);
}

#[test]
fn plugins_that_come_with_usrdeck_can_be_asked_too() {
    let mut stage = Stage::ready(&[("a", code("1", &["plugin:radio"]))]);
    let ask =
        |name: &str| json!({"call": "ask", "with": {"plugin": "radio", "name": name, "with": 3}});
    stage.grant("a", &[]).unwrap();
    let error = stage.page("a", ask("tune")).unwrap_err();
    assert_eq!(error, "not allowed: plugin:radio");
    stage.grant("a", &["plugin:radio"]).unwrap();
    let error = stage.page("a", ask("explode")).unwrap_err();
    assert_eq!(error, "RADIO does not offer explode");

    stage.asks("web", Some("a"), 9, ask("tune"));
    let id = loop {
        let (name, message) = stage.heard.recv_timeout(PATIENCE).unwrap();
        if let ToProvider::Ask { id, from, .. } = message {
            assert_eq!((name, from.as_str()), ("radio", "a"));
            break id;
        }
    };
    let result = Outcome::Ok("done".into());
    stage.send("radio", FromProvider::Answer { id, result });
    assert_eq!(stage.reply("web", 9), Ok("done".into()));

    // It is told when somebody listens, and again after it was away.
    let listened = |is_on| ToProvider::Listened { is_on };
    let topics = json!({"call": "subscribe", "with": {"topics": ["plugin:radio"]}});
    // Not `page`: the threads of the providers are not in step.
    stage.asks("web", Some("a"), 20, topics.clone());
    stage.waits_for("radio", &listened(true));
    let id = || "radio".to_owned();
    stage.call(Call::RemovePlugin { id: id() }).unwrap();
    let error = stage.page("a", ask("tune")).unwrap_err();
    assert_eq!(error, "the plugin RADIO is removed");
    stage.call(Call::AddPlugin { id: id() }).unwrap();
    stage.waits_for("radio", &listened(true));
    let mut end = topics.clone();
    end["call"] = json!("unsubscribe");
    stage.asks("web", Some("a"), 21, end);
    stage.waits_for("radio", &listened(false));

    // Without the permission there are no events, so nobody listens.
    stage.asks("web", Some("a"), 22, topics);
    stage.waits_for("radio", &listened(true));
    stage.grant("a", &[]).unwrap();
    stage.waits_for("radio", &listened(false));
}

#[test]
fn a_plugin_asks_for_itself_and_not_for_others() {
    let mut stage = Stage::ready(&[("a", code("1", &["system"]))]);
    stage.grant("a", &["system"]).unwrap();
    // What the host says about it does not count.
    stage.asks(
        "greedy",
        None,
        1,
        json!({"call": "run", "with": {"program": "true"}}),
    );
    assert_eq!(
        stage.reply("greedy", 1),
        Err("not allowed: commands".into())
    );
    stage.asks("greedy", Some("a"), 2, json!({"call": "system"}));
    assert!(stage.reply("greedy", 2).is_err());
    stage.asks("greedy", None, 3, json!({"call": "profiles"}));
    assert!(stage.reply("greedy", 3).is_err());
    stage.grant("greedy", &["profiles"]).unwrap();
    stage.asks("greedy", None, 4, json!({"call": "profiles"}));
    assert!(stage.reply("greedy", 4).is_ok());

    // Nothing about it is in the files that people pass on.
    let file = stage.folder.0.join("profiles/test.json");
    assert!(!fs::read_to_string(file).unwrap().contains("grant"));
    let settings = stage.call(Call::Settings).unwrap();
    assert!(!settings.to_string().contains("grant"));
}

#[test]
fn a_hidden_page_can_do_nothing_and_holds_nothing() {
    let mut stage = Stage::ready(&[("a", code("1", &["actions", "deck"])), ("b", json!({}))]);
    stage.grant("a", &["actions", "deck"]).unwrap();
    let press = json!({"call": "input", "with": {"input": "key-down", "key": 1}});
    stage.asks("web", Some("a"), 2, press);
    let down = ToProvider::KeyDown { item: "b".into() };
    stage.waits_for("web", &down);
    let next = json!({"call": "command", "with": {"name": "next-page"}});
    stage.asks("web", Some("a"), 3, next);
    let up = ToProvider::KeyUp { item: "b".into() };
    stage.waits_for("web", &up);
    let error = stage.page("a", json!({"call": "status"})).unwrap_err();
    assert_eq!(error, "this item is not on the deck");
    // The key can be pressed again by the user.
    stage.call(Call::Command(Command::PreviousPage)).unwrap();
    stage.call(Call::Input(Input::KeyDown { key: 1 })).unwrap();
    stage.waits_for("web", &down);
}

/// Key 0 shows something else when the code of its test says so.
fn with_condition(js: &str, wants: &[&str]) -> Profile {
    let mut profile = profile(&[]);
    let block = json!({"id": "block", "keys": [0], "branches": [{
        "id": "yes",
        "when": {"id": "t", "kind": "web/code", "settings": {"js": js, "wants": wants}},
        "keys": {"0": {"id": "k", "action": "lights/on", "settings": {}}},
    }]});
    profile.pages[0].blocks = vec![serde_json::from_value(block).unwrap()];
    profile
}

#[test]
fn code_in_a_condition_waits_for_the_user_too() {
    let mut stage = Stage::ready(&[]);
    let field = json!({
        "key": "js", "label": "JavaScript", "type": "code", "language": "js", "default": "example",
    });
    let conditions = json!([{
        "id": "web/code", "name": "JavaScript", "category": "", "icon": "", "fields": [field],
    }]);
    let conditions = serde_json::from_value(conditions).unwrap();
    stage.send("web", FromProvider::Conditions { conditions });
    stage
        .call(Call::SaveProfile(with_condition("1", &["system"])))
        .unwrap();
    let is_watch = |message: &ToProvider| matches!(message, ToProvider::Watch { .. });
    assert!(!stage.hear("web").iter().any(is_watch));
    let why = |stage: &mut Stage| {
        let blocks = stage.call(Call::Blocks).unwrap();
        blocks[0]["tests"][0].clone()
    };
    let told = why(&mut stage);
    assert_eq!(told["value"], Value::Null);
    assert!(told["message"].as_str().unwrap().contains("allowed"));
    assert_eq!(stage.state("t").granted, None);
    assert!(stage.page("t", json!({"call": "system"})).is_err());

    stage.grant("t", &["system"]).unwrap();
    let heard = stage.hear("web");
    assert!(matches!(&heard[0], ToProvider::Granted { item: Some(item), .. } if item == "t"));
    assert!(is_watch(&heard[1]));
    assert_eq!(
        stage.page("t", json!({"call": "system"})),
        Ok(json!({"cpu": 7}))
    );
    let error = stage.page("t", json!({"call": "run", "with": {"program": "true"}}));
    assert_eq!(error, Err("not allowed: commands".into()));
    // Only the one who watches it can speak for it.
    let state = |value| FromProvider::State {
        id: "t".into(),
        value: Some(value),
        message: None,
    };
    stage.send("lights", state(false));
    stage.send("web", state(true));
    stage.hear("web");
    assert_eq!(why(&mut stage)["value"], json!(true));

    // What the user types keeps what it had, and starts again.
    let settings = json!({"js": "2", "wants": ["system", "sound"]});
    let call = Call::SaveCode {
        item: "t".into(),
        settings,
    };
    let saved = stage.call(call).unwrap();
    assert_eq!(saved["granted"], json!(["system"]));
    let heard = stage.hear("web");
    assert!(matches!(heard[0], ToProvider::Unwatch { .. }));
    assert!(is_watch(&heard[2]));

    // Other code from outside does not run.
    stage
        .call(Call::SaveProfile(with_condition("evil", &["system"])))
        .unwrap();
    let heard = stage.hear("web");
    assert!(matches!(heard[..], [ToProvider::Unwatch { .. }]));
    assert!(stage.page("t", json!({"call": "system"})).is_err());
}

#[test]
fn soundboards_are_only_what_the_actions_for_them_can_use() {
    let mut stage = Stage::ready(&[]);
    let boards = vec![usrdeck_core::soundboard::Board {
        id: "lights".into(),
        name: "LIGHTS".into(),
    }];
    let told = ToProvider::Soundboards { boards };
    assert!(stage.hear("soundboard").contains(&told));
    let ask =
        |plugin: &str, name: &str| json!({"call": "ask", "with": {"plugin": plugin, "name": name}});
    stage.asks("soundboard", None, 1, ask("lights", "sounds"));
    let asked = |stage: &Stage| {
        let mut heard = stage.hear("lights").into_iter();
        heard.find_map(|message| match message {
            ToProvider::Ask { id, name, .. } => Some((id, name)),
            _ => None,
        })
    };
    assert_eq!(asked(&stage).unwrap().1, "sounds");
    stage.asks("soundboard", None, 2, ask("radio", "tune"));
    assert!(stage.reply("soundboard", 2).is_err());

    // The same for the window and the command line.
    let none = stage.call(Call::Sounds {
        board: "radio".into(),
    });
    assert!(none.unwrap_err().contains("no soundboard"));
    let request = Request {
        id: 9,
        call: Call::Sounds {
            board: "lights".into(),
        },
    };
    let text = serde_json::to_string(&request).unwrap();
    writeln!(stage.socket.get_mut(), "{text}").unwrap();
    let (id, _) = asked(&stage).unwrap();
    let result = Outcome::Ok(json!([{"id": "a", "name": "A"}]));
    // Somebody else cannot answer.
    let forged = Outcome::Ok(json!("forged"));
    stage.send("greedy", FromProvider::Answer { id, result: forged });
    stage.send("lights", FromProvider::Answer { id, result });
    let mut line = String::new();
    stage.socket.read_line(&mut line).unwrap();
    assert!(line.contains("\"name\":\"A\""), "{line}");
}
