// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Places that show something else when something is so.

use usrdeck_core::block::{Block, Branch, Condition, ConditionInfo, Test};
use usrdeck_core::model::{Extra, Gesture};

use super::*;

fn test(id: &str, kind: &str, settings: serde_json::Value) -> Condition {
    Condition::Test(Test {
        id: id.into(),
        kind: kind.into(),
        settings,
    })
}

fn is_open(id: &str, program: &str) -> Condition {
    test(id, "fake/program", json!({ "program": program }))
}

fn blue(id: &str) -> Item {
    let mut item = item(id, "fake/key");
    item.look.background = Some("blue".into());
    item
}

fn branch(id: &str, when: Option<Condition>, key: Option<Item>) -> Branch {
    Branch {
        id: id.into(),
        when,
        keys: key.map(|item| (3, item)).into_iter().collect(),
        ..Branch::default()
    }
}

/// Red on key 3 when the program is open, else blue.
fn block(id: &str, program: &str) -> Block {
    let name = |part: &str| format!("{id}-{part}");
    Block {
        id: id.into(),
        keys: vec![3],
        change: Change {
            kind: ChangeKind::Fade,
            ms: 50,
        },
        branches: vec![
            branch(
                "yes",
                Some(is_open(&name("test"), program)),
                Some(item(&name("yes"), "fake/key")),
            ),
            branch("else", None, Some(blue(&name("else")))),
        ],
        ..Block::default()
    }
}

/// The first page has the block, and the second something else.
fn pages() -> Profile {
    let mut first = on_keys(&[(0, "plain")]);
    first.blocks = vec![block("block", "game")];
    profile(vec![first, on_keys(&[(0, "b")])])
}

/// Has the conditions, and has seen the page.
fn start(profile: &Profile) -> Running {
    let running = Running::start(profile);
    running.offer();
    running
}

impl Running {
    fn offer(&self) {
        let info = |id: &str| ConditionInfo {
            id: id.into(),
            name: id.into(),
            category: String::new(),
            note: String::new(),
            icon: String::new(),
            sentence: String::new(),
            fields: vec![],
            help: None,
        };
        let conditions = vec![info("fake/program"), info("other/stolen")];
        let message = FromProvider::Conditions { conditions };
        self.outbox.send(("fake".into(), message)).unwrap();
    }

    fn state(&self, id: &str, value: Option<bool>) {
        let (id, message) = (id.into(), None);
        let message = FromProvider::State { id, value, message };
        self.outbox.send(("fake".into(), message)).unwrap();
    }

    /// The next `Watch` or `Unwatch`, with its id.
    #[track_caller]
    fn watches(&self) -> (bool, String) {
        loop {
            match self.hear() {
                ToProvider::Watch { id, .. } => return (true, id),
                ToProvider::Unwatch { id } => return (false, id),
                _ => {}
            }
        }
    }

    #[track_caller]
    fn watches_nothing_else(&self) {
        while let Ok(message) = self.heard.recv_timeout(Duration::from_millis(80)) {
            let is_watch = matches!(
                message,
                ToProvider::Watch { .. } | ToProvider::Unwatch { .. }
            );
            assert!(!is_watch, "{message:?}");
        }
    }

    #[track_caller]
    fn stays(&self, key: u8, color: Rgba<u8>, ms: u64) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(ms) {
            assert_eq!(*self.deck.key(key).unwrap().get_pixel(60, 60), color);
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[test]
fn a_condition_opens_another_branch() {
    let running = start(&pages());
    assert_eq!(running.watches(), (true, "block-test".into()));
    running.key_becomes(3, BLUE);
    running.state("block-test", Some(true));
    running.key_becomes(3, RED);
    // It flickers for a moment, and nobody sees that.
    running.state("block-test", Some(false));
    running.stays(3, RED, 150);
    running.state("block-test", Some(true));
    running.stays(3, RED, 400);
    // What is unknown counts as false.
    let start = Instant::now();
    running.state("block-test", None);
    running.key_becomes(3, BLUE);
    assert!(start.elapsed() >= Duration::from_millis(300));

    // Nothing is watched on another page, and the block comes back as it was.
    running.command(Command::NextPage);
    assert_eq!(running.watches(), (false, "block-test".into()));
    running.key_becomes(3, BLACK);
    running.state("block-test", Some(true));
    // This has to be there before the page, or it would be an answer to the next question.
    std::thread::sleep(Duration::from_millis(100));
    running.command(Command::PreviousPage);
    assert_eq!(running.watches(), (true, "block-test".into()));
    running.key_becomes(3, BLUE);
}

#[test]
fn a_press_ends_before_the_branch_changes() {
    let running = start(&pages());
    running.key_becomes(3, BLUE);
    assert_eq!(running.watches(), (true, "block-test".into()));
    // There is no answer yet, and the first one must not take the key away either.
    let press = |is_down| {
        running.deck.input(match is_down {
            true => Input::KeyDown { key: 3 },
            false => Input::KeyUp { key: 3 },
        });
    };
    let gets = |wanted: &str| loop {
        match running.hear() {
            ToProvider::KeyDown { item } => break assert_eq!(item, wanted),
            ToProvider::KeyUp { item } => break assert_eq!(item, wanted),
            _ => {}
        }
    };
    press(true);
    gets("block-else");
    running.state("block-test", Some(true));
    running.stays(3, BLUE, 450);
    press(false);
    gets("block-else");
    running.key_becomes(3, RED);
    press(true);
    gets("block-yes");
}

#[test]
fn the_same_test_is_watched_once_and_only_while_a_block_needs_it() {
    let mut profile = pages();
    let mut second = block("second", "game");
    second.keys = vec![4];
    for branch in &mut second.branches {
        let item = branch.keys.remove(&3).unwrap();
        branch.keys.insert(4, item);
    }
    profile.pages[0].blocks.push(second);
    let running = start(&profile);
    assert_eq!(running.watches(), (true, "block-test".into()));
    running.watches_nothing_else();
    // An answer from somebody else, or to another question, changes nothing.
    running.state("second-test", Some(true));
    running.state("block-test", Some(true));
    running.key_becomes(3, RED);
    running.key_becomes(4, RED);

    // Another program is another test.
    profile.pages[0].blocks[0].branches[0].when = Some(is_open("block-test", "browser"));
    running.call(Call::SaveProfile(profile.clone()));
    let mut heard = vec![running.watches(), running.watches(), running.watches()];
    heard.sort();
    let on = |id: &str| (true, id.to_owned());
    assert_eq!(
        heard,
        [
            (false, "block-test".into()),
            on("block-test"),
            on("second-test")
        ]
    );
    profile.pages[0].blocks.clear();
    running.call(Call::SaveProfile(profile));
    let mut heard = [running.watches(), running.watches()];
    heard.sort();
    assert_eq!(
        heard,
        [(false, "block-test".into()), (false, "second-test".into())]
    );
}

#[test]
fn what_is_pinned_shows_through_when_nothing_fits() {
    let mut profile = pages();
    profile.pages[0].blocks[0].branches.pop();
    profile.pinned.keys = [(3, blue("pinned"))].into();
    let running = start(&profile);
    running.key_becomes(3, BLUE);
    running.state("block-test", Some(true));
    running.key_becomes(3, RED);
    running.state("block-test", Some(false));
    running.key_becomes(3, BLUE);
}

#[test]
fn a_dial_and_the_strip_can_have_a_block() {
    let mut profile = pages();
    let page = &mut profile.pages[0];
    page.blocks = vec![Block {
        id: "block".into(),
        strip: Some(Stretch { x: 200, width: 200 }),
        dial: Some(3),
        background: true,
        change: Change {
            kind: ChangeKind::None,
            ms: 0,
        },
        branches: vec![
            Branch {
                id: "yes".into(),
                when: Some(is_open("t", "game")),
                strip: vec![widget("wide", 200, 200, &[1])],
                dial: Some(Item {
                    extras: vec![Extra {
                        when: Gesture::Press,
                        item: item("extra", "fake/extra"),
                    }],
                    ..item("dial-yes", "fake/dial")
                }),
                ..Branch::default()
            },
            Branch {
                id: "else".into(),
                dial: Some(item("dial-else", "fake/dial")),
                background: Some(blue("behind")),
                ..Branch::default()
            },
        ],
        ..Block::default()
    }];
    let running = start(&profile);
    running.strip_becomes(300, BLUE);
    let turned = |wanted: &str| {
        running.deck.input(Input::DialTurn { dial: 3, steps: 1 });
        loop {
            if let ToProvider::DialTurn { item, .. } = running.hear() {
                break assert_eq!(item, wanted);
            }
        }
    };
    turned("dial-else");
    running.state("t", Some(true));
    running.strip_becomes(300, RED);
    running.strip_becomes(600, BLACK);
    turned("dial-yes");
}

#[test]
fn a_branch_can_be_held() {
    let running = start(&pages());
    running.key_becomes(3, BLUE);
    running.state("block-test", Some(false));
    let hold = |branch| Call::HoldBranch {
        block: "block".into(),
        branch,
    };
    running.call(hold(Some(0)));
    running.key_becomes(3, RED);
    running.stays(3, RED, 400);
    // Nothing fits.
    running.call(hold(Some(2)));
    running.key_becomes(3, BLACK);
    running.call(hold(None));
    running.key_becomes(3, BLUE);
    running.call(hold(Some(0)));
    running.key_becomes(3, RED);
    // The editor went away without a word.
    running.events.send(Event::Closed(0)).unwrap();
    running.key_becomes(3, BLUE);
}

#[test]
fn the_daemon_knows_its_pages_and_decks_itself() {
    let mut profile = pages();
    let mut pinned = profile.pages[0].blocks.remove(0);
    let page = |id: &str| test("on-page", "when/page", json!({ "page": id }));
    pinned.branches[0].when = Some(Condition::All {
        all: vec![
            page("page-2"),
            test("plugged", "when/deck", json!({"deck": "simulated"})),
        ],
    });
    profile.pages[1].id = "page-2".into();
    profile.pinned.blocks = vec![pinned];
    let running = Running::start(&profile);
    running.key_becomes(3, BLUE);
    running.command(Command::NextPage);
    running.key_becomes(3, RED);
    running.command(Command::PreviousPage);
    running.key_becomes(3, BLUE);
}

#[test]
fn a_provider_that_goes_away_leaves_the_last_branch() {
    let running = start(&pages());
    running.key_becomes(3, BLUE);
    running.state("block-test", Some(true));
    running.key_becomes(3, RED);
    let mut crash = pages();
    crash.pages[0].keys.insert(5, item("bad", "fake/crash"));
    running.call(Call::SaveProfile(crash));
    // Both show that their action is gone, so only the background tells.
    running.key_becomes(0, SHAPES);
    running.key_becomes(3, SHAPES);
}

#[test]
fn conditions_of_routines_are_watched_without_a_page() {
    let running = start(&profile(vec![on_keys(&[(0, "plain")])]));
    let routine = json!({
        "id": "r", "name": "R", "on": true, "does": {"do": "actions", "steps": []},
        "triggers": [{
            "id": "t", "when": "becomes",
            "condition": {"id": "game", "kind": "fake/program", "settings": {"program": "game"}},
        }],
    });
    let mut routine: usrdeck_core::routine::Routine = serde_json::from_value(routine).unwrap();
    running.call(Call::SaveRoutine(routine.clone()));
    assert_eq!(running.watches(), (true, "game".into()));
    routine.on = false;
    running.call(Call::SaveRoutine(routine));
    assert_eq!(running.watches(), (false, "game".into()));
}
