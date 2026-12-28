// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Runs the program against a small daemon that only keeps profiles and settings.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::{Value, json};
use usrdeck_core::catalog::InstallFrom;
use usrdeck_core::ipc::{Call, Message, Outcome, Request, Settings};
use usrdeck_core::local::{Listener, Stream};
use usrdeck_core::model::Profile;
use usrdeck_core::paths;

#[derive(Default)]
struct Store {
    profiles: Vec<Profile>,
    settings: Settings,
    /// Calls that a real daemon would act on.
    orders: Vec<Value>,
    /// Changes the profile between reading and saving, once.
    disturb: bool,
    has_deck: bool,
}

struct Daemon {
    home: PathBuf,
    store: Arc<Mutex<Store>>,
}

fn actions() -> Value {
    json!([
        {"id": "test/count", "name": "Count", "category": "Test", "icon": "", "width": 150,
         "places": ["key", "strip"], "fields": [
            {"type": "number", "key": "step", "label": "Step", "default": 1,
             "min": 1, "max": 9, "step": 1},
            {"type": "choice", "key": "mode", "label": "Mode", "options": [
                {"value": "up", "label": "Up"}, {"value": "down", "label": "Down"}]}]},
        {"id": "test/volume", "name": "Volume", "category": "Sound", "icon": "",
         "places": ["dial", "strip"], "menu": {
            "left": {"action": "test/mute", "title": "Mute", "icon": "ph-bold:x"},
            "right": {"action": "test/mute", "title": "Loud", "icon": "ph-bold:x"}}},
        {"id": "web/custom", "name": "Custom", "category": "Web", "icon": "",
         "places": ["key"], "fields": [
            {"type": "code", "language": "html", "key": "html", "label": "HTML",
             "default": "<p>example"}]},
        {"id": "test/mute", "name": "Mute", "category": "Sound", "icon": "",
         "places": ["key", "dial"]},
        {"id": "test/bars", "name": "Bars", "category": "Test", "icon": "",
         "places": ["key", "strip"], "spans_keys": true},
        {"id": "test/town", "name": "Town", "category": "Test", "icon": "",
         "places": ["key"], "fields": [
            {"type": "choice", "key": "place", "label": "Place", "default": "",
             "options": [{"value": "9 9 Used", "label": "Used"}],
             "search": {"placeholder": "Search", "old_text": "search"}}]}
    ])
}

/// What the daemon knows about code.
fn state(item: &str, settings: &Value) -> Value {
    json!({"subject": item, "kind": "item", "name": "Custom", "hash": "abc",
        "wants": settings["wants"], "granted": null})
}

fn question(from: &InstallFrom) -> Value {
    let is_code = *from == InstallFrom::Catalog("clock".into());
    let kind = if is_code { "custom" } else { "native" };
    json!({
        "ticket": if is_code { "code" } else { "t" }, "id": "moon", "name": "Moon", "kind": kind,
        "author": "somebody", "version": "1.0", "description": "The moon", "license": "MIT",
        "artwork": [], "parts": [], "permissions": [{"permission": "system", "why": "For light",
        "is_new": true}], "hosts": [{"name": "moon.example", "why": "Pictures", "is_new": false}],
        "needs": [], "account": null, "page": null, "reviewed": null, "files": 1, "bytes": 900,
        "source": "https://plugins.example/\u{1b}[2Jindex.json", "commit": null, "replaces": null,
        "warnings": [{"warning": "program"}], "needs_trust": !is_code, "problem": null
    })
}

fn answer(store: &mut Store, call: Call) -> Value {
    match call {
        Call::Status => {
            let deck = json!({"id": "1", "name": "Deck", "columns": 4, "rows": 2, "key_size": 120,
                "dials": 4, "strip": [800, 100], "simulated": true});
            let deck = store.has_deck.then_some(deck);
            return json!({"version": "1", "deck": deck, "problem": null,
                "profile": "main", "page": "p1", "brightness": 50});
        }
        Call::Profiles => {
            let all = serde_json::to_value(&store.profiles).unwrap();
            if std::mem::take(&mut store.disturb) {
                store.profiles[0].name = "Changed".into();
            }
            return all;
        }
        Call::Actions => return actions(),
        Call::Plugins => {
            return json!([{
                "id": "radio", "name": "Radio", "version": "1", "author": "", "kind": "built-in",
                "running": true, "problem": null, "options": {
                    "status": "Off", "warning": "You will be heard again",
                    "fields": [{"type": "number", "key": "level", "label": "Level",
                                "default": 1, "min": 1, "max": 9, "step": 1}],
                    "buttons": [{"id": "connect", "label": "Connect"}], "values": {}}}]);
        }
        Call::Code => {
            let item = &store.profiles[0].pages[0].keys[&0];
            return json!([state(&item.id, &item.settings)]);
        }
        Call::SaveCode { item, settings } => {
            let state = state(&item, &settings);
            store.profiles[0].pages[0]
                .keys
                .get_mut(&0)
                .unwrap()
                .settings = settings;
            return state;
        }
        Call::Fonts => return json!(["Inter"]),
        Call::LookUp {
            action, key, text, ..
        } => {
            assert_eq!((&*action, &*key), ("test/town", "place"));
            let town =
                |value: &str, note: &str| json!({"value": value, "label": text, "note": note});
            return match &*text {
                "Offline" => json!({"problem": "The server cannot be reached"}),
                "Nowhere" => json!({"options": [], "note": "No place found. Try a larger one"}),
                "Clear" => {
                    json!({"options": [town("1 1", "A"), town("2 2", "B")], "is_clear": true})
                }
                "Twin" => json!({"options": [town("1 1 Twin", "A"), town("2 2 Twin", "B")]}),
                _ => json!({"options": [town("3 3", "C")]}),
            };
        }
        Call::Conditions => {
            return json!([{"id": "when/program", "name": "Program", "category": "Computer",
                "note": "Looks at names only.", "icon": "", "sentence": "{program} is open",
                "fields": [{"type": "text", "key": "program", "label": "Program",
                            "default": ""}]}]);
        }
        Call::Blocks => {
            return json!([{"block": "b", "open": 1, "is_held": false, "tests": [
                {"id": "t1", "value": false},
                {"id": "t2", "value": null, "message": "no program is chosen yet"}]}]);
        }
        Call::Settings => return serde_json::to_value(&store.settings).unwrap(),
        Call::SaveSettings(settings) => store.settings = settings,
        Call::SaveProfile(profile) => {
            let own = store.profiles.iter_mut().find(|own| own.id == profile.id);
            match own {
                Some(own) => *own = profile,
                None => store.profiles.push(profile),
            }
        }
        Call::DeleteProfile { id } => store.profiles.retain(|profile| profile.id != id),
        Call::PrepareInstall { from } => return question(&from),
        Call::ConfirmInstall { ref ticket, .. } => {
            let code = (ticket == "code")
                .then(|| json!({"html": "<p>", "css": "", "js": "let a;", "wants": ["system"]}));
            let installed = json!({"id": "moon", "name": "Moon", "version": "1.0",
                "kind": "native", "code": code, "notes": []});
            store.orders.push(serde_json::to_value(call).unwrap());
            return installed;
        }
        call => store.orders.push(serde_json::to_value(call).unwrap()),
    }
    Value::Null
}

fn serve(stream: Stream, store: &Mutex<Store>) {
    let mut output = stream.try_clone().unwrap();
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else { return };
        let request: Request = serde_json::from_str(&line).unwrap();
        let value = answer(&mut store.lock().unwrap(), request.call);
        let reply = Message::Reply {
            id: request.id,
            result: Outcome::Ok(value),
        };
        let mut text = serde_json::to_string(&reply).unwrap();
        text.push('\n');
        if output.write_all(text.as_bytes()).is_err() {
            return;
        }
    }
}

impl Daemon {
    fn start(name: &str) -> Self {
        let home = std::env::temp_dir().join(format!("usrdeckctl-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        // The program itself says where its socket is.
        let socket = paths::socket_in(&home);
        fs::create_dir_all(home.join("run")).unwrap();
        let profile = json!({"format": 1, "id": "main", "name": "Main",
            "pages": [{"id": "p1", "name": "First"}, {"id": "p2", "name": "Second"}]});
        let store = Arc::new(Mutex::new(Store {
            profiles: vec![serde_json::from_value(profile).unwrap()],
            ..Store::default()
        }));
        let listener = Listener::bind(&socket).unwrap();
        let shared = Arc::clone(&store);
        thread::spawn(move || {
            while let Ok(stream) = listener.accept() {
                let store = Arc::clone(&shared);
                thread::spawn(move || serve(stream, &store));
            }
        });
        Self { home, store }
    }

    fn output(&self, words: &str) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_usrdeckctl"));
        command.args(words.split_whitespace());
        command.env("USRDECK_HOME", &self.home).output().unwrap()
    }

    /// What it prints. It has to work.
    fn run(&self, words: &str) -> String {
        let output = self.output(words);
        let problem = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{words}: {problem}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    /// What it complains about. It must not work.
    fn fail(&self, words: &str) -> String {
        let output = self.output(words);
        assert_eq!(output.status.code(), Some(1), "{words}");
        String::from_utf8(output.stderr).unwrap().trim().to_owned()
    }

    fn page(&self, page: usize) -> Value {
        let store = self.store.lock().unwrap();
        serde_json::to_value(&store.profiles[0].pages[page]).unwrap()
    }

    /// The words for fish, without the options that are always there too.
    fn complete(&self, words: &str) -> Vec<String> {
        let output = Command::new(env!("CARGO_BIN_EXE_usrdeckctl"))
            .arg("--")
            .args(words.split(' '))
            .env("USRDECK_HOME", &self.home)
            .env("USRDECKCTL_COMPLETE", "fish")
            .output()
            .unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        let lines = text.lines();
        lines
            .map(|line| line.split('\t').next().unwrap().to_owned())
            .filter(|word| !word.starts_with("--"))
            .collect()
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.home);
    }
}

#[test]
fn items_come_change_and_go() {
    let daemon = Daemon::start("items");
    let id = daemon.run("item add key3 test/count step=5 --look title=Hello");
    let page = daemon.page(0);
    assert_eq!(page["keys"]["2"]["id"], id.as_str());
    assert_eq!(page["keys"]["2"]["settings"], json!({"step": 5}));
    assert_eq!(page["keys"]["2"]["look"]["title"], "Hello");
    daemon.run("item set key3 mode=down --reset step");
    let expected = json!({"step": 1, "mode": "down"});
    assert_eq!(daemon.page(0)["keys"]["2"]["settings"], expected);
    daemon.run(&format!("item look {id} color=#fff --reset title"));
    let shown = daemon.run("item show key3");
    assert!(
        shown.contains("mode=down") && shown.contains("#ffffff"),
        "{shown}"
    );

    let copy = daemon.run("item copy key3 key3 --to-page Second");
    assert_eq!(daemon.page(1)["keys"]["2"]["id"], copy.as_str());
    assert_ne!(copy, id);
    // Two items change places, also between a key and the strip.
    daemon.run("item add strip200 Count --dials 1,4");
    daemon.run("item move key3 strip250");
    let page = daemon.page(0);
    assert_eq!(page["strip"][0]["id"], id.as_str());
    assert_eq!(page["strip"][0]["width"], 150);
    assert_eq!(page["strip"][0]["dials"], json!([0, 3]));
    daemon.run("item resize strip200 --x 0 --width 400");
    assert_eq!(daemon.page(0)["strip"][0]["width"], 400);
    daemon.run("item remove strip0 key3");
    let page = daemon.page(0);
    assert_eq!((&page["strip"], &page["keys"]), (&json!([]), &json!({})));
}

#[test]
fn items_go_into_files_and_back() {
    let daemon = Daemon::start("share");
    let id = daemon.run("item add key1 test/count step=5");
    daemon.run("item add key2 web/custom html=<b>");
    daemon.run("slideshow new Two --keys 5 --slides 2");
    daemon.run("item add key5 test/count --slideshow Two --slide 2");
    let file = daemon.home.join("mine.usrdeckitem");
    let file = file.to_str().unwrap();
    let written = daemon.run(&format!("item export key1 key2 key5 {file}"));
    assert!(written.contains("Custom: HTML"), "{written}");
    let text = fs::read_to_string(file).unwrap();
    assert!(!text.contains("Main") && !text.contains("First"));

    let problem = daemon.fail(&format!("item import {file} key2"));
    assert!(problem.contains("key2 already, --replace"), "{problem}");
    let added = daemon.run(&format!("item import {file} key3 --page Second"));
    assert!(added.starts_with("Added key3, key4, key7"), "{added}");
    let page = daemon.page(1);
    assert_eq!(page["keys"]["2"]["settings"], json!({"step": 5}));
    assert_ne!(page["keys"]["2"]["id"], id.as_str());
    assert_eq!(page["shows"][0]["keys"], json!([6]));
    let problem = daemon.fail(&format!("item import {file} strip0"));
    assert!(problem.contains("touch strip"), "{problem}");
    let problem = daemon.fail(&format!("import {file}"));
    assert!(problem.contains("needs a place"), "{problem}");
    daemon.fail(&format!("item export key8 {file}"));
}

#[test]
fn an_item_can_cover_several_keys() {
    let daemon = Daemon::start("keys");
    let id = daemon.run("item add key1 test/bars --columns 3");
    let keys = |daemon: &Daemon| daemon.page(0)["keys"].clone();
    assert_eq!(keys(&daemon)["0"]["size"], json!({"columns": 3, "rows": 1}));
    // Each of its keys means the item.
    let shown = daemon.run("item show key3");
    assert!(
        shown.contains("key1 on") && shown.contains("3 wide"),
        "{shown}"
    );
    assert!(daemon.fail("item add key2 test/count").contains("on key1"));
    daemon.run("item add key4 test/count");
    let problem = daemon.fail("item resize key1 --columns all");
    assert!(problem.contains("something on key4"), "{problem}");
    let problem = daemon.fail("item resize key4 --rows 2");
    assert!(problem.contains("cannot cover"), "{problem}");
    assert!(daemon.fail("item resize key1 --width 40").contains("strip"));
    // By one key, and into the other row. It keeps its size.
    daemon.run("item remove key4");
    daemon.run("item move key1 key2");
    daemon.run("item move key2 key5");
    daemon.run("item resize key5 --columns all");
    assert_eq!(keys(&daemon)["4"]["id"], id.as_str());
    let copy = daemon.run("item copy key8 key1");
    assert_eq!(keys(&daemon)["0"]["id"], copy.as_str());
    assert_eq!(keys(&daemon)["0"]["size"]["columns"], 32);
    daemon.run("item resize key1 --columns 1");
    assert_eq!(keys(&daemon)["0"].get("size"), None);
    // A toggle has all of its keys.
    daemon.run("item toggle key7");
    let shows = daemon.page(0)["shows"].clone();
    assert_eq!(shows[0]["keys"], json!([4, 5, 6, 7]));
    assert_eq!(keys(&daemon).as_object().unwrap().len(), 1);
}

#[test]
fn settings_can_be_searched_for() {
    let daemon = Daemon::start("search");
    daemon.run("item add key1 test/town place=One");
    let settings = |daemon: &Daemon| daemon.page(0)["keys"]["0"]["settings"].clone();
    assert_eq!(settings(&daemon), json!({"place": "3 3"}));
    // With a text from before there was a search.
    daemon.run("item set key1 --unchecked search=Old place=");
    daemon.run("item set key1 place=Clear");
    assert_eq!(settings(&daemon), json!({"place": "1 1"}));
    let problem = daemon.fail("item set key1 place=Twin");
    assert!(problem.contains("place=\"1 1 Twin\""), "{problem}");
    assert!(problem.contains("2 2 Twin  Twin, B"), "{problem}");
    assert!(
        daemon
            .fail("item set key1 place=Nowhere")
            .contains("a larger one")
    );
    assert!(
        daemon
            .fail("item set key1 place=Offline")
            .contains("reached")
    );
    assert_eq!(settings(&daemon), json!({"place": "1 1"}));
    daemon.run("item set key1 place=");
    assert_eq!(settings(&daemon), json!({"place": ""}));
    let shown = daemon.run("action show test/town");
    assert!(
        shown.contains("search for, or a known value such as 9 9 Used"),
        "{shown}"
    );
}

#[test]
fn problems_say_what_is_allowed() {
    let daemon = Daemon::start("problems");
    daemon.run("item add key1 test/count");
    let before = daemon.page(0);
    for (words, part) in [
        ("item set key1 mode=side", "mode takes up, down, not side"),
        ("item set key1 speed=1", "It has step, mode"),
        ("item set key1 step=10", "step takes 1 to 9"),
        ("item set key2 step=1", "nothing on key2"),
        ("item add key1 test/mute", "--replace"),
        ("item add key9 test/count", "only 8 keys"),
        ("item add key2 test/volume", "only on a dial and the strip"),
        ("item add key2 nothing", "no action nothing"),
        ("item look key1 font=Nothing", "no font Nothing"),
        ("item move key1 dial1", "does not fit on a dial"),
        ("item set 123 step=1", "no item 123"),
        ("page delete Third", "no page Third"),
        ("profile delete Main", "the last profile stays"),
        ("settings set units.temperature x", "fahrenheit"),
    ] {
        let problem = daemon.fail(words);
        assert!(problem.contains(part), "{words}: {problem}");
    }
    assert_eq!(daemon.page(0), before);
    let problem = daemon.fail("--json item show key2");
    let problem: Value = serde_json::from_str(&problem).unwrap();
    assert_eq!(problem["error"], "there is nothing on key2");
}

#[test]
fn widgets_have_extras_and_menus() {
    let daemon = Daemon::start("extras");
    daemon.run("item add strip0 test/volume");
    let first = daemon.run("item extra add strip0 press test/mute");
    let second = daemon.run("item extra add strip0 press test/mute");
    daemon.run(&format!("item extra move {second} 1"));
    daemon.run("item menu suggested strip0");
    let widget = &daemon.page(0)["strip"][0];
    assert_eq!(widget["extras"][0]["id"], second.as_str());
    assert_eq!(widget["menu"]["left"]["look"]["title"], "Mute");
    daemon.run(&format!("item look {first} title=Later"));
    assert_eq!(
        daemon.page(0)["strip"][0]["extras"][1]["look"]["title"],
        "Later"
    );
    daemon.run(&format!("item extra remove {first}"));
    daemon.run("item menu remove strip0 left");
    let widget = &daemon.page(0)["strip"][0];
    assert_eq!(widget["extras"].as_array().unwrap().len(), 1);
    assert_eq!(widget["menu"]["left"], Value::Null);
    daemon.run("item menu remove strip0");
    assert_eq!(daemon.page(0)["strip"][0]["menu"], Value::Null);
    let problem = daemon.fail("item extra add strip0 tap test/count");
    assert!(problem.contains("does not fit on a dial"), "{problem}");
}

#[test]
fn a_key_becomes_a_toggle() {
    let daemon = Daemon::start("toggle");
    let problem = daemon.fail("item toggle key1");
    assert!(problem.contains("nothing on"), "{problem}");
    daemon.run("item add key1 test/count");
    let problem = daemon.fail("item flip key1");
    assert!(problem.contains("no toggle"), "{problem}");
    let id = daemon.run("item toggle key1");
    let show = &daemon.page(0)["shows"][0];
    assert_eq!(show["runs"], "short");
    let [off, on] = [0, 1].map(|slide| show["slides"][slide]["keys"]["0"].clone());
    assert_eq!(off["action"], on["action"]);
    assert_ne!(off["id"], on["id"]);
    daemon.run("item flip key1");
    let orders = daemon.store.lock().unwrap().orders.clone();
    let next = json!({"call": "command", "with": {"name": "next-slide", "show": id}});
    assert_eq!(orders, [next]);
    daemon.run(&format!("slideshow set {id} --run held"));
    assert_eq!(daemon.page(0)["shows"][0]["runs"], "held");
}

#[test]
fn slideshows_take_turns() {
    let daemon = Daemon::start("shows");
    daemon.run("item add key1 test/count");
    let id = daemon.run("slideshow new Photos --keys 1,2 --strip 0 400 --every 5 --change cover");
    let page = daemon.page(0);
    assert_eq!(page["keys"], json!({}));
    assert_eq!(
        page["shows"][0]["slides"][0]["keys"]["0"]["action"],
        "test/count"
    );
    daemon.run("item add strip100 test/count --slideshow Photos --slide 2");
    daemon.run("slide duplicate Photos 2");
    daemon.run("slide move Photos 1 3");
    let slides = &daemon.page(0)["shows"][0]["slides"];
    assert_eq!(slides[0]["strip"][0]["x"], 100);
    assert_ne!(slides[0]["strip"][0]["id"], slides[1]["strip"][0]["id"]);
    assert_eq!(slides[2]["keys"]["0"]["action"], "test/count");
    let problem = daemon.fail("item add key1 test/count");
    assert!(problem.contains("--slideshow"), "{problem}");
    daemon.run("slide next Photos");
    let orders = daemon.store.lock().unwrap().orders.clone();
    let next = json!({"call": "command", "with": {"name": "next-slide", "show": id}});
    assert_eq!(orders, [next]);
    daemon.run("slideshow set Photos --every 0 --on press,tap");
    assert_eq!(
        daemon.page(0)["shows"][0]["changes_on"],
        json!(["press", "tap"])
    );
    assert!(
        daemon
            .run("slideshow show Photos")
            .contains("next one on press")
    );
    daemon.run("slideshow set Photos --on none");
    assert_eq!(daemon.page(0)["shows"][0]["changes_on"], Value::Null);
    daemon.run("slideshow delete Photos --keep 3");
    let page = daemon.page(0);
    assert_eq!(page["keys"]["0"]["action"], "test/count");
    assert_eq!(page["shows"], Value::Null);
}

#[test]
fn conditions_say_why() {
    let daemon = Daemon::start("conditions");
    let test = |id: &str, program: &str| json!({"id": id, "kind": "when/program", "settings": {"program": program}});
    let block = json!({"id": "b", "name": "", "keys": [0], "dial": 1, "branches": [
        {"id": "x", "when": {"all": [test("t1", "firefox"), {"not": test("t2", "")}]},
         "keys": {"0": {"id": "inside", "action": "test/mute", "settings": {}}}},
        {"id": "y", "keys": {"0": {"id": "other", "action": "test/count", "settings": {}}}}]});
    let block = serde_json::from_value(block).unwrap();
    daemon.store.lock().unwrap().profiles[0].pages[0].blocks = vec![block];

    assert_eq!(
        daemon.run("condition list"),
        "key1, dial2 (b): shows 2 of 2"
    );
    let text = daemon.run("condition show key1");
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(
        lines[1],
        "  1  If firefox is open and not ((Program is not set) is open): no"
    );
    assert_eq!(lines[2], "     firefox is open: no");
    assert_eq!(
        lines[3],
        "     (Program is not set) is open: unknown, which counts as no (no program is chosen yet)"
    );
    assert!(
        lines[4].contains("key1") && lines[4].contains("test/mute"),
        "{text}"
    );
    assert_eq!(lines[5], "* 2  Otherwise");
    assert_eq!(daemon.run("condition show dial2"), text);
    let value: Value = serde_json::from_str(&daemon.run("condition show b --json")).unwrap();
    assert_eq!(value["state"]["open"], 1);
    assert!(daemon.fail("condition show key2").contains("no conditions"));
    assert!(
        daemon
            .run("condition kinds prog")
            .contains("Looks at names only.")
    );
    assert!(daemon.run("profile show").contains("Branch 2, otherwise"));

    let text = daemon.run("code show t2 js");
    assert_eq!(text, "", "it has no code, and that is no problem");

    // What it cannot do, it says.
    let problem = daemon.fail("item add key1 test/mute");
    assert!(problem.contains("key1 depends on conditions"), "{problem}");
    assert!(
        daemon
            .fail("item add dial2 test/mute")
            .contains("conditions")
    );
    assert!(
        daemon
            .fail("item show inside")
            .contains("under a condition")
    );
    let problem = daemon.fail("slideshow new --keys 1,2");
    assert!(problem.contains("do not work on the slides"), "{problem}");
}

#[test]
fn profiles_pages_and_settings() {
    let daemon = Daemon::start("pages");
    let new = daemon.run("page new Inner --in Second");
    let list: Value = serde_json::from_str(&daemon.run("--json page list")).unwrap();
    assert_eq!(list[2]["id"], new.as_str());
    assert_eq!(list[2]["parent"], "p2");
    daemon.run("page move First");
    daemon.run("item add key1 test/count --page Inner");
    let copy = daemon.run("profile duplicate Main Other");
    let store = daemon.store.lock().unwrap();
    let ids = |ix: usize| store.profiles[ix].pages.iter().map(|page| page.id.clone());
    assert_eq!(store.profiles[1].id, copy);
    assert!(ids(0).eq(ids(1)), "pages keep their ids");
    let item = |ix: usize| store.profiles[ix].pages[1].keys[&0].id.clone();
    assert_ne!(item(0), item(1));
    drop(store);
    daemon.run("profile rename Other Third");
    daemon.run("profile delete third");
    assert_eq!(daemon.store.lock().unwrap().profiles.len(), 1);

    daemon.run("settings set tray off");
    daemon.run("settings set units.temperature celsius");
    assert_eq!(daemon.run("settings get units.temperature"), "celsius");
    daemon.run("settings reset tray");
    assert!(daemon.store.lock().unwrap().settings.tray);
}

#[test]
fn standby_has_orders_and_settings() {
    let daemon = Daemon::start("standby");
    assert_eq!(daemon.run("standby").trim(), "off");
    daemon.run("standby on");
    daemon.run("standby off");
    daemon.run("show-closed");
    let order =
        |is_on: bool| json!({"call": "command", "with": {"name": "standby", "is_on": is_on}});
    let orders = daemon.store.lock().unwrap().orders.clone();
    let show = json!({"call": "show-closed", "with": {"closed": null}});
    assert_eq!(orders, [order(true), order(false), show]);
    daemon.run("settings set standby.shows profile");
    daemon.run("settings set standby.profile main");
    assert!(
        daemon
            .fail("settings set standby.profile gone")
            .contains("gone")
    );
    daemon.run("settings set decks.AB1.standby.on on");
    let own = |daemon: &Daemon| {
        let settings = daemon.store.lock().unwrap().settings.clone();
        settings
            .decks
            .get("AB1")
            .and_then(|deck| deck.standby.clone())
    };
    let standby = own(&daemon).unwrap();
    assert!(standby.on && standby.profile.as_deref() == Some("main"));
    daemon.run("settings reset decks.AB1.standby.on");
    assert!(!own(&daemon).unwrap().on);
    daemon.run("settings reset decks.AB1.standby");
    assert_eq!(own(&daemon), None);
}

#[test]
fn a_change_from_somebody_else_stays() {
    let daemon = Daemon::start("both");
    daemon.store.lock().unwrap().disturb = true;
    daemon.run("item add key1 test/count");
    let store = daemon.store.lock().unwrap();
    assert_eq!(store.profiles[0].name, "Changed");
    assert_eq!(store.profiles[0].pages[0].keys.len(), 1);
}

#[test]
fn the_shell_gets_names() {
    let daemon = Daemon::start("shell");
    let words = |words: &str| daemon.complete(&format!("usrdeckctl {words}"));
    assert_eq!(words("page switch "), ["First", "Second"]);
    assert_eq!(words("profile switch m"), ["Main"]);
    assert_eq!(
        words("item add key1 test/"),
        [
            "test/count",
            "test/volume",
            "test/mute",
            "test/bars",
            "test/town"
        ]
    );
    assert_eq!(words("item add key1 test/count mo"), ["mode="]);
    assert_eq!(
        words("item add key1 test/count mode="),
        ["mode=up", "mode=down"]
    );
    daemon.run("item add key2 test/count");
    assert_eq!(words("item set key2 s"), ["step="]);
    assert_eq!(
        words("item look key2 hide-title=o"),
        ["hide-title=on", "hide-title=off"]
    );
    assert!(words("item add key").contains(&"key8".to_owned()));
    assert!(words("settings set un").contains(&"units.data".to_owned()));
}

#[test]
fn code_comes_from_files_and_needs_a_yes() {
    let daemon = Daemon::start("code");
    daemon.run("item add key1 web/custom");
    assert_eq!(daemon.run("code show key1 html"), "<p>example");
    let file = daemon.home.join("own.js");
    fs::write(&file, "one();").unwrap();
    let path = file.display();
    daemon.run(&format!(
        "code set key1 --js {path} --wants system,network:example.org"
    ));
    let settings = daemon.page(0)["keys"]["0"]["settings"].clone();
    let wants = json!(["system", "network:example.org"]);
    let new = json!({"html": "", "css": "", "js": "one();", "wants": wants});
    assert_eq!(settings, new);
    assert!(
        daemon
            .fail("code set key1 --wants everything")
            .contains("everything")
    );

    // Nobody is there to ask.
    assert!(daemon.fail("code allow key1").contains("--yes"));
    assert!(
        daemon
            .fail("code allow key1 commands --yes")
            .contains("does not ask")
    );
    assert!(daemon.store.lock().unwrap().orders.is_empty());
    daemon.run("code allow key1 system --yes");
    daemon.run("code forbid key1");
    let orders = daemon.store.lock().unwrap().orders.clone();
    let id = daemon.page(0)["keys"]["0"]["id"].clone();
    let grant = json!({"call": "grant", "with": {"kind": "item", "subject": id, "hash": "abc",
        "permissions": ["system"]}});
    let revoke = json!({"call": "revoke", "with": {"kind": "item", "subject": id}});
    assert_eq!(orders, [grant, revoke]);
}

#[test]
fn plugins_have_settings_and_buttons() {
    let daemon = Daemon::start("plugins");
    assert!(daemon.run("plugin show radio").contains("Connect"));
    assert!(daemon.fail("plugin remove radio").contains("heard again"));
    assert!(daemon.fail("plugin set radio level=20").contains('9'));
    assert!(daemon.fail("plugin press radio other").contains("other"));
    daemon.run("plugin set Radio level=3");
    daemon.run("plugin press radio connect");
    daemon.run("plugin remove radio --yes");
    let orders = daemon.store.lock().unwrap().orders.clone();
    let expected = [
        json!({"call": "set-plugin-options", "with": {"id": "radio", "values": {"level": 3}}}),
        json!({"call": "press-plugin-button", "with": {"id": "radio", "button": "connect"}}),
        json!({"call": "remove-plugin", "with": {"id": "radio"}}),
    ];
    assert_eq!(orders, expected);
}

#[test]
fn a_deck_in_use_is_not_checked() {
    let daemon = Daemon::start("check");
    let output = daemon.output("check-deck");
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(text.contains("usrdeckctl quit"), "{text}");
}

/// Silence of one second.
fn wave() -> Vec<u8> {
    let mut bytes = b"RIFF".to_vec();
    bytes.extend(16_036u32.to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend([16, 0, 0, 0, 1, 0, 1, 0]);
    bytes.extend(8000u32.to_le_bytes());
    bytes.extend(16_000u32.to_le_bytes());
    bytes.extend([2, 0, 16, 0]);
    bytes.extend(b"data");
    bytes.extend(16_000u32.to_le_bytes());
    bytes.resize(16_044, 0);
    bytes
}

#[test]
fn soundboards() {
    let daemon = Daemon::start("soundboards");
    let folder = daemon.home.join("horns");
    fs::create_dir_all(folder.join("old")).unwrap();
    for name in ["1.wav", "2.wav", "old/air_horn.wav"] {
        fs::write(folder.join(name), wave()).unwrap();
    }
    let path = folder.to_str().unwrap();
    // There is no deck, and nobody can know its keys.
    daemon.fail(&format!("soundboard create {path}"));

    daemon.store.lock().unwrap().has_deck = true;
    daemon.store.lock().unwrap().disturb = true;
    let made = daemon.run(&format!(
        "soundboard create {path} --folder 4 --dial none --press stop --color #abc --copy"
    ));
    assert_eq!(made, "3 sounds, 1 new pages");
    let main = || daemon.store.lock().unwrap().profiles[0].clone();
    let profile = main();
    let made = &profile.soundboards[0];
    assert_eq!(made.name, "horns");
    let item = profile.find(&made.sounds[2].item).unwrap();
    assert_eq!(item.look.title.as_deref(), Some("air horn"));
    assert_eq!(item.look.background.as_deref(), Some("#aabbcc"));
    assert_eq!(item.settings["press"], "stop");
    // The first try was in vain, but it must not leave copies.
    let copy = PathBuf::from(item.settings["file"].as_str().unwrap());
    assert!(copy.is_file() && !copy.starts_with(&folder));
    assert_eq!(fs::read_dir(copy.parent().unwrap()).unwrap().count(), 1);

    fs::write(folder.join("3.wav"), wave()).unwrap();
    let file = folder.join("3.wav");
    daemon.run(&format!("soundboard add horns {}", file.display()));
    daemon.run("soundboard change horns --no-paging --volume 30");
    let profile = main();
    let made = &profile.soundboards[0];
    assert_eq!(
        (made.sounds.len(), made.options.paging.is_none()),
        (4, true)
    );
    let item = profile.find(&made.sounds[0].item).unwrap();
    assert_eq!(item.settings["volume"], 30);
    let list: Value = serde_json::from_str(&daemon.run("--json soundboard list")).unwrap();
    assert_eq!(list[0]["sounds"], 4);
}

#[test]
fn an_installation_shows_the_facts_and_needs_a_yes() {
    let daemon = Daemon::start("install");
    for words in ["plugin get moon", "plugin get moon --yes"] {
        let text = daemon.fail(words);
        for part in [
            "somebody",
            "moon.example",
            "For light",
            "what you can do",
            "--trust",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        assert!(!text.contains('\u{1b}'));
    }
    assert!(daemon.store.lock().unwrap().orders.is_empty());
    assert_eq!(
        daemon.output("plugin get moon --trust").status.code(),
        Some(2)
    );
    let text = daemon.run("plugin get moon --yes --trust");
    assert!(text.contains("plugin allow moon"), "{text}");
    let confirmed = json!({"call": "confirm-install", "with": {"ticket": "t", "trust": true}});
    assert_eq!(daemon.store.lock().unwrap().orders, [confirmed]);

    let folder = daemon.home.join("clock");
    let words = format!("plugin get clock --yes --out {}", folder.display());
    let text = daemon.run(&words);
    assert!(
        text.contains("code set") && text.contains("--wants system"),
        "{text}"
    );
    assert_eq!(
        fs::read_to_string(folder.join("main.js")).unwrap(),
        "let a;"
    );
    // Never over files that are there.
    assert!(daemon.fail(&words).contains("--out"));
}
