// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Routines with a list of actions, with a clock that only moves when a test says so.

use usrdeck_core::routine::{Routine, RoutineState};

use super::super::routines::Routines;
use super::signal::Still;
use super::*;

/// With actions that a routine can start. Two pages, and the key 0 has something.
fn stage(models: &str) -> Still {
    let mut still = Still::new(models);
    let action =
        |id: &str| json!({"id": id, "name": id, "category": "Test", "icon": "", "places": ["key"]});
    let actions = serde_json::from_value(json!([action("fake/one"), action("fake/two")]));
    let actions = actions.unwrap();
    still.send_action(FromProvider::Actions { actions });
    let other = on_keys(&[(1, "other")]);
    let mut pages = profile(vec![on_keys(&[(0, "first")]), other]);
    pages.name = "Two pages".into();
    still.ask(Call::SaveProfile(pages)).unwrap();
    // What the daemon does by itself counts from the real time.
    still.start = Instant::now();
    still.until(0, |still| still.daemon.info("fake/one").is_some());
    still.heard.try_iter().for_each(drop);
    still
}

fn step(action: &str) -> Value {
    json!({"step": "action", "id": action, "action": action})
}

fn with(id: &str, when: Value, steps: Value) -> Routine {
    let mut trigger = when;
    trigger["id"] = json!("t");
    serde_json::from_value(json!({
        "id": id, "name": id.to_uppercase(), "on": true, "triggers": [trigger],
        "does": {"do": "actions", "steps": steps},
    }))
    .unwrap()
}

/// It starts one action.
fn simple(id: &str, when: Value) -> Routine {
    with(id, when, json!([step("fake/one")]))
}

fn page(id: &str) -> Value {
    json!({"id": format!("on {id}"), "kind": "when/page", "settings": {"page": id}})
}

impl Still {
    fn ask(&mut self, call: Call) -> Result<Value, String> {
        self.daemon.turn_to(0);
        self.daemon.answer(0, call)
    }

    fn add(&mut self, routine: Routine) {
        self.ask(Call::SaveRoutine(routine)).unwrap();
    }

    fn command(&mut self, command: Command) {
        self.ask(Call::Command(command)).unwrap();
    }

    fn send_action(&self, message: FromProvider) {
        self.outbox.send(("fake".into(), message)).unwrap();
    }

    fn state(&mut self, id: &str) -> RoutineState {
        let states = self.ask(Call::RoutineStates).unwrap();
        let states: Vec<RoutineState> = serde_json::from_value(states).unwrap();
        states.into_iter().find(|state| state.id == id).unwrap()
    }

    /// The actions that were started since the last time, a little after `ms`.
    fn started(&mut self, ms: u64) -> Vec<String> {
        // The provider has a thread of its own.
        for _ in 0..15 {
            self.until(ms, |_| true);
            std::thread::sleep(Duration::from_millis(2));
        }
        let shown = self.heard.try_iter().filter_map(|message| match message {
            ToProvider::Show { item, action, .. } if item.starts_with("started ") => Some(action),
            _ => None,
        });
        shown.collect()
    }

    fn clock(&mut self, time: &str) {
        // As the clocks here show it, wherever the tests run.
        let time: jiff::civil::DateTime = time.parse().unwrap();
        let clock = time
            .to_zoned_datetime(jiff::tz::TimeZone::system())
            .unwrap();
        self.daemon.routine_times(&clock, Instant::now());
    }
}

#[test]
fn the_actions_come_one_after_the_other() {
    let mut still = stage("plus");
    let steps = json!([step("fake/one"), {"step": "wait", "time": 500}, step("fake/two")]);
    still.add(with("r", json!({"when": "page-changed"}), steps));
    assert_eq!(still.started(0), [""; 0]);
    still.command(Command::NextPage);
    assert_eq!(still.started(100), ["fake/one"]);
    let state = still.state("r");
    assert!(state.is_running);
    assert_eq!(state.last.unwrap().trigger.as_deref(), Some("t"));
    assert_eq!(still.started(400), [""; 0]);
    assert_eq!(still.started(700), ["fake/two"]);
    let state = still.state("r");
    assert!(!state.is_running && state.last.unwrap().error.is_none());

    // Off: only by hand.
    let mut routine = still.daemon.routines()[0].clone();
    routine.on = false;
    still.add(routine);
    still.command(Command::PreviousPage);
    assert_eq!(still.started(4000), [""; 0]);
    let run = |routine: &str| Call::RunRoutine {
        routine: routine.into(),
    };
    still.ask(run("R")).unwrap();
    assert_eq!(still.started(4001), ["fake/one"]);
    assert_eq!(still.state("r").last.unwrap().trigger, None);
    assert_eq!(still.ask(run("x")).unwrap_err(), "there is no routine x");

    let stop = Call::StopRoutine { id: "r".into() };
    still.ask(stop).unwrap();
    let error = still.state("r").last.unwrap().error;
    assert_eq!(error.as_deref(), Some("somebody stopped it"));
    assert_eq!(still.started(9000), [""; 0]);
}

#[test]
fn a_routine_does_not_start_itself() {
    let mut still = stage("plus");
    still.add(simple("r", json!({"when": "page-changed"})));
    still.command(Command::NextPage);
    assert_eq!(still.started(10), ["fake/one"]);
    // The action opens another page, a moment later.
    still.send_action(FromProvider::Command {
        command: Command::NextPage,
    });
    assert_eq!(still.started(300), [""; 0]);
    assert_eq!(still.daemon.first().state.profile, "test");
    still.command(Command::NextPage);
    assert_eq!(still.started(3000), ["fake/one"]);
}

#[test]
fn conditions_start_it_when_they_become_true() {
    let mut still = stage("plus");
    still.add(simple(
        "a",
        json!({"when": "becomes", "condition": page("page-1")}),
    ));
    let mut guarded = simple("b", json!({"when": "page-changed"}));
    guarded.does = with("b", json!({"when": "start"}), json!([step("fake/two")])).does;
    let mut only = page("page-0");
    only["id"] = json!("only");
    guarded.only_if = serde_json::from_value(only).unwrap();
    still.add(guarded);
    // It is not true now, and that starts nothing.
    assert_eq!(still.started(0), [""; 0]);
    still.command(Command::NextPage);
    assert_eq!(still.started(10), ["fake/one"]);
    let state = still.state("a");
    assert_eq!(state.tests[0].value, Some(true));
    still.command(Command::NextPage);
    assert_eq!(still.started(3000), ["fake/two"]);
}

#[test]
fn hands_on_the_deck_start_it() {
    let mut still = stage("plus");
    still.add(simple("key", json!({"when": "key", "key": 2})));
    let turn = json!({"when": "dial", "dial": 1, "turn": true});
    still.add(with("dial", turn, json!([step("fake/two")])));
    let press = |key| [Input::KeyDown { key }, Input::KeyUp { key }];
    for input in press(3).into_iter().chain(press(2)) {
        still.decks[0].input(input);
    }
    assert_eq!(still.started(0), ["fake/one"]);
    still.decks[0].input(Input::DialDown { dial: 1 });
    still.decks[0].input(Input::DialUp { dial: 1 });
    assert_eq!(still.started(10), [""; 0]);
    still.decks[0].input(Input::DialTurn { dial: 1, steps: 2 });
    assert_eq!(still.started(20), ["fake/two"]);
}

#[test]
fn times_come_by_the_clock() {
    let mut still = stage("plus");
    let at = json!({"when": "time", "at": "07:30", "days": [1]});
    still.add(simple("time", at));
    let every = json!({"when": "every", "minutes": 20});
    still.add(with("every", every, json!([step("fake/two")])));
    assert!(still.state("time").next.is_some());
    // A Monday.
    still.clock("2026-05-04T07:29:59");
    assert_eq!(still.started(0), [""; 0]);
    still.clock("2026-05-04T07:30:00");
    assert_eq!(still.started(0), ["fake/one"]);
    still.clock("2026-05-04T07:30:01");
    assert_eq!(still.started(0), [""; 0]);
    still.clock("2026-05-04T07:40:00.1");
    assert_eq!(still.started(0), ["fake/two"]);
    // It slept until the next Monday.
    still.clock("2026-05-11T08:05:00");
    assert_eq!(still.started(0), [""; 0]);
}

#[test]
fn decks_come_and_go() {
    let mut still = stage("plus,mini");
    still.add(simple("gone", json!({"when": "deck-gone"})));
    let connected = json!({"when": "deck-connected"});
    still.add(with("there", connected, json!([step("fake/two")])));
    assert_eq!(still.started(0), [""; 0]);
    still.decks[1].unplug();
    still.until(10, |still| {
        still.daemon.others.iter().all(|desk| desk.deck.is_none())
    });
    assert_eq!(still.started(10), ["fake/one"]);
    still.decks[1].plug_in();
    still.until(3000, |still| {
        still
            .daemon
            .in_order()
            .iter()
            .filter(|desk| desk.deck.is_some())
            .count()
            == 2
    });
    assert_eq!(still.started(3000), ["fake/two"]);
}

#[test]
fn a_routine_for_one_deck_ignores_the_other() {
    let mut still = stage("plus,mini");
    let id = still.decks[1].deck_info().id;
    let mut routine = simple("r", json!({"when": "page-changed"}));
    routine.deck = Some(id);
    still.add(routine);
    still.command(Command::NextPage);
    assert_eq!(still.started(0), [""; 0]);
    still.decks[1].unplug();
    still.until(10, |still| {
        still.daemon.others.iter().all(|desk| desk.deck.is_none())
    });
    let problem = still.state("r").problem;
    assert_eq!(problem.as_deref(), Some("its deck is not connected"));
    let run = Call::RunRoutine {
        routine: "r".into(),
    };
    assert_eq!(still.ask(run).unwrap_err(), "its deck is not connected");
}

#[test]
fn a_routine_starts_only_so_often() {
    let mut still = stage("plus");
    still.add(simple("r", json!({"when": "key", "key": 0})));
    let mut count = 0;
    for _ in 0..35 {
        still.decks[0].input(Input::KeyDown { key: 0 });
        still.decks[0].input(Input::KeyUp { key: 0 });
        count += still.started(0).len();
    }
    assert_eq!(count, 30);
    let problem = still.state("r").problem.unwrap();
    assert!(problem.starts_with("it was started more than 30 times"));
}

#[test]
fn one_run_at_a_time_and_one_that_waits() {
    let mut still = stage("plus");
    let steps = json!([step("fake/one"), {"step": "wait", "time": 1000}]);
    still.add(with("r", json!({"when": "key", "key": 0}), steps));
    for ms in [0, 10, 20] {
        still.decks[0].input(Input::KeyDown { key: 0 });
        still.decks[0].input(Input::KeyUp { key: 0 });
        assert_eq!(still.started(ms).len(), usize::from(ms == 0));
    }
    assert_eq!(still.started(1100), ["fake/one"]);
    assert_eq!(still.started(2200), [""; 0]);
    assert!(!still.state("r").is_running);
}

#[test]
fn what_fails_three_times_is_turned_off() {
    let mut still = stage("plus");
    let wait = json!({"step": "wait", "time": 30_000});
    let slow = json!([wait, wait, wait]);
    still.add(with("slow", json!({"when": "start"}), slow));
    still.add(with(
        "bad",
        json!({"when": "start"}),
        json!([step("fake/gone")]),
    ));
    let run = |id: &str| Call::RunRoutine { routine: id.into() };
    still.ask(run("slow")).unwrap();
    still.until(0, |_| true);
    still.until(30_001, |_| true);
    still.until(60_001, |_| true);
    let error = still.state("slow").last.unwrap().error.unwrap();
    assert_eq!(error, "it took longer than 60 seconds");
    for round in 0..3 {
        assert!(still.daemon.routines()[1].on);
        still.ask(run("bad")).unwrap();
        still.until(61_000 + round, |_| true);
    }
    assert!(!still.daemon.routines()[1].on && still.daemon.routines()[0].on);
    let problem = still.state("bad").problem.unwrap();
    assert!(problem.starts_with("it failed 3 times in a row and is off now"));
    assert!(problem.ends_with("there is no action fake/gone"));
    // By hand it can still be tried.
    still.ask(run("bad")).unwrap();
}

#[test]
fn routines_are_saved_and_start_with_the_daemon() {
    let mut still = stage("plus");
    still.add(simple("r", json!({"when": "start"})));
    // It is not the start now.
    assert_eq!(still.started(0), [""; 0]);
    let settings = still.daemon.settings_path.clone();
    let path = settings.with_file_name("routines.json");
    let text: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        (&text["format"], &text["routines"][0]["id"]),
        (&json!(1), &json!("r"))
    );
    still.daemon.routines = Routines::load(&settings);
    assert_eq!(still.started(0), ["fake/one"]);
    assert_eq!(still.started(9000), [""; 0]);

    // Nobody can take the id of something else.
    let error = still.ask(Call::SaveRoutine(simple("first", json!({"when": "start"}))));
    assert_eq!(error.unwrap_err(), "an id of the routine is in use already");
    still.ask(Call::DeleteRoutine { id: "r".into() }).unwrap();
    let text: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(text["routines"], json!([]));

    // Somebody wrote nonsense into it by hand.
    let mut wrong = json!(simple("w", json!({"when": "every", "minutes": 0})));
    wrong["on"] = json!(true);
    fs::write(&path, json!({"format": 1, "routines": [wrong]}).to_string()).unwrap();
    still.daemon.routines = Routines::load(&settings);
    assert!(!still.daemon.routines()[0].on);
    let problem = still.state("w").problem;
    assert_eq!(problem.as_deref(), Some("the minutes go from 1 to 1440"));
}

#[test]
fn scripts_say_that_they_do_not_work_yet() {
    let mut still = stage("plus");
    still.daemon.routines.has_scripts = false;
    let mut routine = simple("r", json!({"when": "page-changed"}));
    let does = json!({"do": "script", "js": "1"});
    routine.does = serde_json::from_value(does).unwrap();
    still.add(routine);
    let sentence = "Scripts do not work in this version yet";
    // Nobody needs to allow it first.
    let run = Call::RunRoutine {
        routine: "r".into(),
    };
    assert_eq!(still.ask(run).unwrap_err(), sentence);
    assert_eq!(still.state("r").problem.as_deref(), Some(sentence));

    let codes = still.ask(Call::Code).unwrap();
    let grant = Call::Grant {
        kind: usrdeck_core::grant::SubjectKind::Routine,
        subject: "r".into(),
        hash: codes[0]["hash"].as_str().unwrap().into(),
        permissions: Vec::new(),
    };
    still.ask(grant).unwrap();
    for ms in 0..5 {
        still.command(Command::NextPage);
        still.until(ms, |_| true);
        let state = still.state("r");
        assert!(!state.is_running);
        assert_eq!(state.last.unwrap().error.as_deref(), Some(sentence));
        assert_eq!(state.problem.as_deref(), Some(sentence));
    }
    assert!(still.daemon.routines()[0].on);
}
