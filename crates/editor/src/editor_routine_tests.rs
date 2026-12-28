// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The page with the routines.

use usrdeck_core::api::Topic;
use usrdeck_core::block::Condition;
use usrdeck_core::grant::{CodeState, SubjectKind};
use usrdeck_core::routine::{Does, LastRun, Routine, RoutineState, Step, TopicInfo, When};

use super::*;

fn open_page(cx: &mut TestAppContext) -> Test<'_> {
    let mut test = open(cx);
    test.click("settings");
    assert!(!test.is_drawn("settings Routines"));
    test.keys("escape");
    test.cx.simulate_resize(size(px(1180.), px(1500.)));
    test.tell(News::Conditions(block_tests::conditions()));
    test.tell(News::Topics(vec![TopicInfo {
        topic: Topic::Player,
        name: "Music".into(),
        names: Vec::new(),
        parts: vec![("title".into(), "The title".into())],
    }]));
    test.tell(News::Routines(Vec::new()));
    test.click("settings");
    test.click("settings Routines");
    test.calls();
    test
}

impl Test<'_> {
    fn routines(&mut self) -> Vec<Routine> {
        self.editor.read_with(self.cx, |this, _| {
            let routines = this.document.routines().iter();
            routines.map(|routine| (**routine).clone()).collect()
        })
    }

    fn routine(&mut self) -> Routine {
        let mut all = self.routines();
        assert_eq!(all.len(), 1);
        all.remove(0)
    }

    /// The routine that was saved, which the daemon has now.
    fn saved(&mut self) -> Routine {
        let mut calls = self.calls().into_iter().filter_map(|call| match call {
            Call::SaveRoutine(routine) => Some(routine),
            _ => None,
        });
        let last = calls.next_back().expect("it was saved");
        assert_eq!(last.check(), Ok(()));
        self.tell(News::Routines(vec![last.clone()]));
        last
    }

    fn trigger(&mut self, menu: &str) {
        self.click("button Add a trigger…");
        self.click(&format!("menu {menu}"));
    }
}

#[gpui::test]
fn a_routine_is_made_from_triggers_and_actions(cx: &mut TestAppContext) {
    let mut test = open_page(cx);
    test.click("button New routine");
    let made = test.saved();
    assert_eq!((made.name.as_str(), made.on), ("Routine 1", true));

    test.trigger("At a time");
    test.click("choice Sat");
    test.click("choice Sun");
    let time = When::Time {
        at: "08:00".into(),
        days: vec![1, 2, 3, 4, 5],
    };
    assert_eq!(test.routine().triggers[0].when, time);
    test.trigger("A key is pressed");
    test.click("Key of 1");
    test.click("menu Key 3");
    assert_eq!(test.routine().triggers[1].when, When::Key { key: 2 });

    test.click("button Add a pause");
    test.click("wait 0 1");
    test.click("button Add an action…");
    test.cx.simulate_input("volume");
    test.keys("enter");
    let saved = test.saved();
    let Does::Actions { steps } = &saved.does else {
        panic!("{saved:?}");
    };
    assert_eq!(steps[0], Step::Wait { time: 1500 });
    assert!(matches!(&steps[1], Step::Action { item } if item.action == "builtin/volume"));
    test.click("Move up 1");
    let Does::Actions { steps } = test.routine().does else {
        panic!("no actions");
    };
    assert!(matches!(steps[1], Step::Wait { .. }));
    test.click("remove step 1");
    test.click("remove trigger 0");
    assert_eq!(test.saved().triggers.len(), 1);
    // The deck behind the page is as it was.
    assert_eq!(test.on_keys(), [key(0, "clock"), key(1, "keys")]);

    test.click("all routines");
    test.click("routine Routine 1");
    assert!(test.is_drawn("field routine name"));
}

#[gpui::test]
fn conditions_of_a_routine_have_their_own_settings(cx: &mut TestAppContext) {
    let mut test = open_page(cx);
    test.click("button New routine");
    test.trigger("A condition becomes true");
    test.click("menu Program");
    let test_of = |routine: &Routine| match &routine.triggers[0].when {
        When::Becomes { condition } => condition.tests()[0].clone(),
        when => panic!("{when:?}"),
    };
    let id = test_of(&test.routine()).id;
    test.click(&format!("field setting {id} name"));
    test.cx.simulate_input("Firefox");
    assert_eq!(test_of(&test.saved()).settings["name"], "Firefox");

    test.click("button Add a condition…");
    test.click("menu Muted");
    let routine = test.saved();
    assert!(matches!(&routine.only_if, Some(Condition::Test(one)) if one.kind == "when/mute"));
    assert_eq!(test_of(&routine).settings["name"], "Firefox");
    test.click("remove only if");
    assert_eq!(test.saved().only_if, None);
}

#[gpui::test]
fn events_can_wait_for_a_value(cx: &mut TestAppContext) {
    let mut test = open_page(cx);
    test.click("button New routine");
    test.trigger("Something else happens");
    test.click("menu Music");
    test.click("part 0");
    test.click("menu The title");
    let id = test.routine().triggers[0].id.clone();
    test.click(&format!("field value {id}"));
    test.cx.simulate_input("7");
    let expected = When::Event {
        topic: Topic::Player,
        name: None,
        of: Some("title".into()),
        to: Some(json!(7)),
    };
    assert_eq!(test.saved().triggers[0].when, expected);
}

#[gpui::test]
fn scripts_are_saved_with_a_call_of_their_own(cx: &mut TestAppContext) {
    let mut test = open_page(cx);
    test.click("button New routine");
    test.click("choice Script");
    // The first script comes with the routine.
    let saved = test.saved();
    let id = saved.id.clone();
    test.editor.update(test.cx, |this, cx| {
        let texts = [("js".to_string(), "usrdeck.deck".to_string())];
        this.set_code(&id, &texts, cx);
    });
    let calls = test.calls();
    let [
        Call::SaveCode { item, settings },
        Call::SaveRoutine(routine),
    ] = calls.as_slice()
    else {
        panic!("{calls:?}");
    };
    assert_eq!((item, &settings["js"]), (&id, &json!("usrdeck.deck")));
    test.tell(News::Routines(vec![routine.clone()]));

    let mut state = CodeState {
        subject: id.clone(),
        kind: SubjectKind::Routine,
        name: "Routine 1".into(),
        profile: None,
        hash: "1".into(),
        wants: Vec::new(),
        granted: None,
    };
    test.tell(News::Code(vec![state.clone()]));
    test.click("button Allow");
    let calls = test.calls();
    assert!(matches!(
        calls.as_slice(),
        [Call::Grant { kind: SubjectKind::Routine, subject, .. }] if *subject == id
    ));
    state.granted = Some(Vec::new());
    test.tell(News::Code(vec![state]));
    assert!(!test.is_drawn("button Allow"));
}

#[gpui::test]
fn runs_stops_and_brings_back(cx: &mut TestAppContext) {
    let mut test = open_page(cx);
    test.click("button New routine");
    let id = test.saved().id;
    let run = format!("run {id}");
    test.click(&run);
    let calls = test.calls();
    assert_eq!(
        calls,
        [Call::RunRoutine {
            routine: id.clone()
        }]
    );
    let mut state = RoutineState {
        id: id.clone(),
        is_running: true,
        ..RoutineState::default()
    };
    test.tell(News::RoutineStates(vec![state.clone()]));
    test.click(&run);
    assert_eq!(test.calls(), [Call::StopRoutine { id: id.clone() }]);
    state.is_running = false;
    state.last = Some(LastRun {
        at: 0,
        trigger: None,
        error: Some("It did not work".into()),
    });
    test.tell(News::RoutineStates(vec![state]));
    assert!(test.is_drawn("routine news"));

    test.click("menu of routine");
    test.click("menu Delete");
    assert_eq!(test.calls(), [Call::DeleteRoutine { id: id.clone() }]);
    test.tell(News::Routines(Vec::new()));
    test.keys("ctrl-z");
    assert_eq!(test.saved().id, id);

    // A daemon that is too old does not get anything.
    test.tell(News::Connected);
    test.click("back to the deck");
    test.editor.update(test.cx, |this, cx| {
        this.open_settings(Category::Routines, cx);
    });
    test.cx.run_until_parked();
    assert!(!test.is_drawn("button New routine"));
}

/// Through the window to a real daemon with a simulated deck, see shots.rs. `USRDECKCTL` names the
/// program that is asked whether the daemon really did it.
#[gpui::test]
#[ignore = "needs a simulated deck, see shots.rs"]
fn routines_work_with_the_daemon(cx: &mut TestAppContext) {
    // Without it, this could be the daemon that has the real deck.
    assert!(std::env::var_os("USRDECK_HOME").is_some());
    let ctl = std::env::var_os("USRDECKCTL").expect("the program is given");
    let ask = |words: &[&str]| {
        let output = std::process::Command::new(&ctl)
            .args(words)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        format!("{text}{}", String::from_utf8_lossy(&output.stderr))
    };
    cx.executor().allow_parking();
    cx.update(|cx| crate::keymap::apply(&Default::default(), cx));
    let file = std::env::temp_dir()
        .join(format!("usrdeck-editor-{}", spot::new_id()))
        .join("editor.toml");
    let link = crate::link::Link::open(usrdeck_core::paths::socket());
    let settings = file.clone();
    let (editor, cx) = cx.add_window_view(|window, cx| Editor::new(link, settings, window, cx));
    cx.simulate_resize(size(px(1180.), px(1500.)));
    let mut test = Test {
        editor,
        news: async_channel::unbounded().0,
        calls: Box::new(Vec::new),
        file,
        cx,
    };
    let settle = |test: &mut Test<'_>| {
        for _ in 0..60 {
            std::thread::sleep(Duration::from_millis(25));
            test.cx.run_until_parked();
            test.cx.executor().advance_clock(Duration::from_millis(25));
        }
    };
    let news = |test: &mut Test<'_>| {
        test.editor.read_with(test.cx, |this, _| {
            let id = this.routines.open.clone().unwrap();
            let notice = this.notice.as_ref().map(|notice| notice.text.to_string());
            format!("{:?} notice {notice:?}", this.routines.state(&id))
        })
    };
    settle(&mut test);
    println!("first list: {}", ask(&["routine", "list"]));
    test.click("settings");
    test.click("settings Routines");
    test.click("button New routine");
    settle(&mut test);
    println!("made: {}", ask(&["routine", "list"]));
    let run = format!("run {}", test.routines().last().unwrap().id);
    let name = test.routines().last().unwrap().name.clone();

    test.click("button Add an action…");
    test.cx.simulate_input("brightness");
    test.keys("enter");
    test.trigger("Every few minutes");
    settle(&mut test);
    println!("filled: {}", ask(&["routine", "show", &name]));
    println!("before: {}", news(&mut test));
    test.click(&run);
    settle(&mut test);
    println!("ran: {}", news(&mut test));
    println!("ran, as ctl says: {}", ask(&["routine", "list"]));

    test.click("routine on");
    settle(&mut test);
    println!("off: {}", ask(&["routine", "list"]));
    test.click("choice Script");
    settle(&mut test);
    println!("script: {}", news(&mut test));
    test.click(&run);
    settle(&mut test);
    println!("script ran: {}", news(&mut test));
    test.click("button Allow");
    settle(&mut test);
    println!("allowed: {}", news(&mut test));
    test.click(&run);
    settle(&mut test);
    settle(&mut test);
    println!("allowed script ran: {}", news(&mut test));
    test.editor.update(test.cx, |this, cx| {
        let id = this.routines.open.clone().unwrap();
        this.document.change_item(None, &id, |item| {
            item.settings["js"] = "await usrdeck.deck.brightness(35);".into();
            item.settings["wants"] = json!(["deck"]);
        });
        this.changed(cx);
    });
    settle(&mut test);
    println!("new code: {}", news(&mut test));
    // What new code asks for in addition is off at first.
    test.click("allow deck");
    test.click("button Save");
    settle(&mut test);
    test.click(&run);
    settle(&mut test);
    settle(&mut test);
    println!("new code ran: {}", news(&mut test));
    println!("35 is expected: {}", ask(&["status"]));
    test.keys("ctrl-z ctrl-z");
    settle(&mut test);
    println!("undone: {}", ask(&["routine", "show", &name]));
    println!("undone state: {}", news(&mut test));

    test.click("menu of routine");
    test.click("menu Delete");
    settle(&mut test);
    println!("deleted: {}", ask(&["routine", "list"]));
    test.keys("ctrl-z");
    settle(&mut test);
    println!("back: {}", ask(&["routine", "list"]));
}
