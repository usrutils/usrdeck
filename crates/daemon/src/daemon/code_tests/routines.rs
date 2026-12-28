// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Scripts of routines: what they may do, and what is left of it afterwards.

use usrdeck_core::routine::{Routine, RoutineState};

use super::*;

fn script(id: &str, when: Value, js: &str, wants: &[&str]) -> Routine {
    let mut trigger = when;
    trigger["id"] = json!("t");
    serde_json::from_value(json!({
        "id": id, "name": id.to_uppercase(), "on": true, "triggers": [trigger],
        "does": {"do": "script", "js": js, "wants": wants},
    }))
    .unwrap()
}

fn by_page() -> Value {
    json!({"when": "page-changed"})
}

/// A key with something, a script, and what it may do.
fn stage(wants: &[&str]) -> Stage {
    let mut stage = Stage::ready(&[("a", json!({})), ("b", json!({}))]);
    let actions = json!([{
        "id": "lights/lamp", "name": "Lamp", "category": "Test", "icon": "", "places": ["key"],
    }]);
    let actions = serde_json::from_value(actions).unwrap();
    stage.send("lights", FromProvider::Actions { actions });
    let start = Instant::now();
    while stage.call(Call::Actions).unwrap().as_array().unwrap().len() < 2 {
        assert!(start.elapsed() < PATIENCE);
    }
    stage.add(script("r", by_page(), "1", wants));
    stage.grant("r", wants).unwrap();
    stage.hear("web");
    stage
}

impl Stage {
    fn add(&mut self, routine: Routine) {
        self.call(Call::SaveRoutine(routine)).unwrap();
    }

    fn run(&mut self, id: &str) -> Result<Value, String> {
        self.call(Call::RunRoutine { routine: id.into() })
    }

    /// The numbers and events of the runs that began.
    fn runs(&self) -> Vec<(String, u64, Value)> {
        let runs = self
            .hear("web")
            .into_iter()
            .filter_map(|message| match message {
                ToProvider::Run { id, run, event, .. } => Some((id, run, event)),
                _ => None,
            });
        runs.collect()
    }

    /// Runs `r` by hand, and has its number.
    fn begin(&mut self) -> u64 {
        self.run("r").unwrap();
        let runs = self.runs();
        assert_eq!(runs.len(), 1);
        runs[0].1
    }

    /// The helper says so, and the daemon knows it.
    fn end(&mut self, id: &str, run: u64, error: Option<&str>) {
        self.says_end(id, run, error);
        let start = Instant::now();
        while self.state_of(id).is_running {
            assert!(start.elapsed() < PATIENCE);
        }
    }

    fn says_end(&self, id: &str, run: u64, error: Option<&str>) {
        let error = error.map(Into::into);
        let id = id.into();
        self.send("web", FromProvider::Ended { id, run, error });
    }

    fn state_of(&mut self, id: &str) -> RoutineState {
        let states = self.call(Call::RoutineStates).unwrap();
        let states: Vec<RoutineState> = serde_json::from_value(states).unwrap();
        states.into_iter().find(|state| state.id == id).unwrap()
    }

    fn items(&mut self) -> Value {
        self.page("r", json!({"call": "items"})).unwrap()
    }

    fn does(&mut self, call: &str, with: Value) -> Result<Value, String> {
        self.page("r", json!({"call": call, "with": with}))
    }

    fn next_page(&mut self) {
        self.call(Call::Command(Command::NextPage)).unwrap();
    }

    fn file(&mut self) -> Profile {
        let profiles = self.call(Call::Profiles).unwrap();
        serde_json::from_value::<Vec<Profile>>(profiles)
            .unwrap()
            .remove(0)
    }
}

fn keys(items: &Value) -> Vec<(u64, &str)> {
    let items = items.as_array().unwrap().iter();
    let key = |item: &'_ Value| item["spot"]["key"].as_u64().unwrap();
    items
        .map(|item| (key(item), item["action"].as_str().unwrap()))
        .collect()
}

#[test]
fn a_script_waits_for_the_user() {
    let mut stage = Stage::ready(&[]);
    stage.add(script("r", by_page(), "1", &["deck"]));
    let state = stage.state("r");
    assert_eq!((state.kind, state.granted), (SubjectKind::Routine, None));
    let error = stage.run("r").unwrap_err();
    assert_eq!(error, "the script of R is not allowed yet");
    stage.next_page();
    assert!(stage.runs().is_empty());
    let problem = stage.state_of("r").problem;
    assert_eq!(problem.as_deref(), Some("its script is not allowed yet"));

    stage.grant("r", &["deck"]).unwrap();
    // Format 1 of the other file stays as it is.
    let folder = &stage.folder.0;
    assert!(folder.join("routine-grants.json").exists() && !folder.join("grants.json").exists());
    stage.next_page();
    let heard = stage.hear("web");
    let hash = stage.state("r").hash;
    let granted = ToProvider::Granted {
        item: Some("r".into()),
        hash,
        permissions: vec![Permission::Deck],
    };
    assert_eq!(heard[0], granted);
    let ToProvider::Run {
        run,
        settings,
        event,
        ..
    } = &heard[1]
    else {
        panic!("{heard:?}");
    };
    assert_eq!(settings, &json!({"js": "1", "wants": ["deck"]}));
    let wanted = json!({"when": "page-changed", "trigger": "t", "data": null, "deck": "simulated"});
    assert_eq!(event, &wanted);
    stage.end("r", *run, None);

    // Only what the user types changes the code, and that stays allowed.
    stage.add(script("r", by_page(), "evil", &["deck", "commands"]));
    assert!(stage.state("r").granted.is_some());
    let settings = json!({"js": "2", "wants": ["deck", "commands"]});
    let item = "r".to_owned();
    stage.call(Call::SaveCode { item, settings }).unwrap();
    let state = stage.state("r");
    assert_eq!(state.granted, Some(vec![Permission::Deck]));
    assert_eq!(state.wants.len(), 2);

    let id = "r".to_owned();
    stage.call(Call::DeleteRoutine { id }).unwrap();
    stage.add(script("r", by_page(), "2", &["deck", "commands"]));
    assert_eq!(stage.state("r").granted, None);
}

#[test]
fn a_script_changes_the_deck_for_a_while() {
    let mut stage = stage(&["deck", "commands"]);
    let run = stage.begin();
    assert_eq!(keys(&stage.items()), [(0, "web/custom"), (1, "web/custom")]);
    let look = json!({"spot": {"key": 0}, "look": {"title": "Hi"}});
    stage.does("change-look", look.clone()).unwrap();
    stage
        .does("clear-spot", json!({"spot": {"key": 1}}))
        .unwrap();
    let new = json!({"spot": {"key": 2}, "item": {"action": "lights/lamp"}});
    stage.does("put-item", new).unwrap();
    let items = stage.items();
    assert_eq!(keys(&items), [(0, "web/custom"), (2, "lights/lamp")]);
    assert_eq!(items[0]["look"]["title"], "Hi");
    // Nothing of it is in the profile.
    let saved = stage.file();
    assert_eq!(saved.find("a").unwrap().look.title, None);
    assert!(saved.find("b").is_some());

    for (call, with, wanted) in [
        (
            "clear-spot",
            json!({"spot": {"key": 99}}),
            "the deck has no such place",
        ),
        (
            "change-look",
            json!({"spot": {"key": 5}, "look": {}}),
            "nothing is there",
        ),
        (
            "change-look",
            json!({"spot": {"key": 0}, "look": {"size": 3}}),
            "a look has no size",
        ),
        (
            "put-item",
            json!({"spot": {"key": 3}, "item": {"action": "web/custom"}}),
            "an action with code",
        ),
        ("keep", Value::Null, "not allowed: profiles"),
    ] {
        let error = stage.does(call, with).unwrap_err();
        assert!(error.starts_with(wanted), "{error}");
    }

    // It is still there after the end, until another page opens.
    stage.end("r", run, None);
    let error = stage.does("items", Value::Null).unwrap_err();
    assert_eq!(error, "this item is not on the deck");
    stage.begin();
    assert_eq!(stage.items().as_array().unwrap().len(), 2);
    stage.does("restore", Value::Null).unwrap();
    assert_eq!(keys(&stage.items()), [(0, "web/custom"), (1, "web/custom")]);
    stage.does("change-look", look).unwrap();
    stage.next_page();
    stage.next_page();
    assert!(stage.items()[0]["look"]["title"].is_null());
}

#[test]
fn a_script_saves_its_changes_only_with_keep() {
    let mut stage = stage(&["deck", "commands", "profiles"]);
    stage.begin();
    let look = json!({"spot": {"key": 0}, "look": {"title": "Hi"}});
    stage.does("change-look", look).unwrap();
    stage
        .does("clear-spot", json!({"spot": {"key": 1}}))
        .unwrap();
    let new = json!({"spot": {"key": 2}, "item": {"action": "lights/lamp"}});
    stage.does("put-item", new).unwrap();
    stage.does("keep", Value::Null).unwrap();
    let saved = stage.file();
    assert_eq!(saved.find("a").unwrap().look.title.as_deref(), Some("Hi"));
    assert!(saved.find("b").is_none());
    let new = &saved.pages[0].keys[&2];
    assert!(new.action == "lights/lamp" && !new.id.contains(' '));
    stage.next_page();
    stage.next_page();
    assert_eq!(
        keys(&stage.items()),
        [(0, "web/custom"), (2, "lights/lamp")]
    );
}

#[test]
fn the_brightness_of_a_script_goes_back() {
    let mut stage = stage(&["deck"]);
    let brightness = |stage: &mut Stage| stage.call(Call::Status).unwrap()["brightness"].clone();
    let before = brightness(&mut stage);
    stage.begin();
    let dim = json!({"name": "brightness", "value": 12});
    stage.does("command", dim).unwrap();
    assert_eq!(brightness(&mut stage), 12);
    stage.next_page();
    stage.hear("web");
    assert_eq!(brightness(&mut stage), before);
}

#[test]
fn a_script_starts_neither_itself_nor_in_a_circle() {
    let mut stage = stage(&["deck", "actions"]);
    stage.add(script("other", json!({"when": "standby-starts"}), "", &[]));
    let run = stage.begin();
    // Its own trigger.
    let next = json!({"name": "next-page"});
    stage.does("command", next.clone()).unwrap();
    assert!(stage.runs().is_empty());
    let start = |id: &str| json!({"name": "routine", "id": id});
    let error = stage.does("command", start("r")).unwrap_err();
    assert_eq!(error, "a routine cannot start itself");
    stage.does("command", start("other")).unwrap();
    let runs = stage.runs();
    assert_eq!((runs.len(), runs[0].0.as_str()), (1, "other"));
    // What `other` does started with `r`.
    let with = json!({"call": "command", "with": start("r")});
    stage.end("r", run, None);
    assert!(stage.page("other", with).is_err());

    // The user still can.
    std::thread::sleep(Duration::from_millis(2100));
    stage.next_page();
    let runs = stage.runs();
    assert_eq!((runs.len(), runs[0].0.as_str()), (1, "r"));
}

#[test]
fn a_script_that_fails_is_turned_off() {
    let mut stage = stage(&[]);
    let old = stage.begin();
    stage.end("r", old, Some("line 1: oh no"));
    let last = stage.state_of("r").last.unwrap();
    assert_eq!(last.error.as_deref(), Some("line 1: oh no"));
    let run = stage.begin();
    // Late, or made up.
    stage.says_end("r", old, Some("again"));
    stage.send(
        "greedy",
        FromProvider::Ended {
            id: "r".into(),
            run,
            error: None,
        },
    );
    stage.hear("web");
    assert!(stage.state_of("r").is_running);
    stage.end("r", run, Some("oh no"));
    let run = stage.begin();
    stage.end("r", run, Some("oh no"));
    let state = stage.state_of("r");
    let problem = state.problem.unwrap();
    assert!(
        problem.starts_with("it failed 3 times in a row"),
        "{problem}"
    );
    let routines = stage.call(Call::Routines).unwrap();
    assert_eq!(routines[0]["on"], false);
}

#[test]
fn events_of_plugins_start_it() {
    let mut stage = stage(&["plugin:radio"]);
    let event = json!({
        "when": "event", "topic": "plugin:radio", "name": "change", "of": "song.title",
    });
    stage.add(script("r", event, "", &[]));
    stage.waits_for("radio", &ToProvider::Listened { is_on: true });
    let emit = |stage: &Stage, name: &str, title: &str| {
        let with = json!({"song": {"title": title}});
        stage.send(
            "radio",
            FromProvider::Emit {
                name: name.into(),
                with,
            },
        );
    };
    // The first one only says how it is.
    emit(&stage, "change", "one");
    emit(&stage, "change", "one");
    emit(&stage, "other", "two");
    assert!(stage.runs().is_empty());
    emit(&stage, "change", "two");
    let runs = stage.runs();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].2["data"]["with"]["song"]["title"], "two");
    let id = "r".to_owned();
    stage.call(Call::DeleteRoutine { id }).unwrap();
    stage.waits_for("radio", &ToProvider::Listened { is_on: false });
}

#[test]
fn a_run_ends_when_somebody_stops_it() {
    let mut stage = stage(&["deck"]);
    let run = stage.begin();
    stage.call(Call::StopRoutine { id: "r".into() }).unwrap();
    let stop = ToProvider::StopRun {
        id: "r".into(),
        run,
    };
    assert!(stage.hear("web").contains(&stop));
    assert!(!stage.state_of("r").is_running);
    assert!(stage.does("items", Value::Null).is_err());
}
