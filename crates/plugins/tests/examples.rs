// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The example that people copy has to work.

mod support;

use std::path::Path;
use std::process::Command;

use serde_json::json;
use support::{Bench, home};
use usrdeck_core::action::Place;
use usrdeck_core::provider::ToProvider;

#[test]
fn the_counter_counts() {
    let home = home("examples");
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins");
    let mut copy = Command::new("cp");
    copy.arg("-r").arg(examples.join("counter.usrdeck"));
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
}
