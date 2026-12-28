// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The example that people copy has to work.

// The scripts in here start only there. `programs.rs` tests all systems.
#![cfg(target_os = "linux")]

mod support;

use std::path::Path;
use std::process::Command;

use serde_json::json;
use support::{Bench, home};
use usrdeck_core::action::Place;
use usrdeck_core::ipc::Outcome;
use usrdeck_core::provider::{FromProvider, ToProvider};

#[test]
fn the_examples_work() {
    let home = home("examples");
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins");
    let mut copy = Command::new("cp");
    copy.arg("-r").arg(examples.join("counter.usrdeck"));
    copy.arg(examples.join("dice.usrdeck"));
    assert!(
        copy.arg(home.join("data/plugins"))
            .status()
            .unwrap()
            .success()
    );

    let mut bench = Bench::start(home);
    let item = || String::from("a");
    bench.tell("counter", ToProvider::Units(Default::default()));
    bench.show("a", "counter/count", json!({"step": 3}), Place::Key);
    bench.drawing("a", |text| text.contains(r#""text":"0""#));
    bench.tell("counter", ToProvider::KeyDown { item: item() });
    assert_eq!(bench.settings("a"), json!({"step": 3, "count": 3}));
    bench.drawing("a", |text| text.contains(r#""text":"3""#));
    let turn = ToProvider::DialTurn {
        item: item(),
        dial: 0,
        steps: -2,
        pressed: false,
    };
    bench.tell("counter", turn);
    assert_eq!(bench.settings("a")["count"], -3);

    // The dice answer pages, also when no key of theirs is on the deck.
    for (id, sides) in [(1, json!(2)), (2, json!("many"))] {
        let ask = json!({
            "type": "ask", "id": id, "from": "b", "from_name": "B", "name": "roll", "with": sides,
        });
        bench.tell("dice", serde_json::from_value(ask).unwrap());
        let result = bench.wait("answer", |_, message| match message {
            FromProvider::Answer { id: of, result } if of == id => Some(result),
            _ => None,
        });
        match result {
            Outcome::Ok(number) => assert!(id == 1 && [json!(1), json!(2)].contains(&number)),
            Outcome::Error(_) => assert_eq!(id, 2),
        }
    }
}
