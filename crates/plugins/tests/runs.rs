// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Every run of a script has one end, also when the program that runs it is gone. A small program
//! plays the browser engine.
#![cfg(target_os = "linux")]

mod support;

use std::time::Duration;

use serde_json::{Value, json};
use support::{Bench, home, write};
use usrdeck_core::provider::{FromProvider, ToProvider};

const HELPER: &str = r#"#!/usr/bin/env python3
import json, sys
sys.stdin.readline()
may = set()
for line in sys.stdin:
    message = json.loads(line)
    if message["type"] == "granted":
        may.add(message["item"])
    if message["type"] == "run":
        assert message["id"] in may
        js = message["settings"]["js"]
        if js == "crash":
            sys.exit(3)
        if js == "end":
            end = {"type": "ended", "id": message["id"], "run": message["run"]}
            other = {**end, "run": 99}
            for one in (other, end, end):
                print(json.dumps(one), flush=True)
"#;

fn begin(bench: &mut Bench, id: &str, run: u64, js: &str) {
    let granted = json!({"type": "granted", "item": id, "hash": "1", "permissions": []});
    bench.tell("web", serde_json::from_value(granted).unwrap());
    let message = ToProvider::Run {
        id: id.into(),
        run,
        settings: json!({"js": js}),
        event: Value::Null,
    };
    bench.tell("web", message);
}

#[track_caller]
fn ended(bench: &Bench) -> (String, u64, bool) {
    bench.wait("end", |_, message| match message {
        FromProvider::Ended { id, run, error } => Some((id, run, error.is_some())),
        _ => None,
    })
}

#[test]
fn every_run_has_one_end() {
    let home = home("runs");
    let helper = home.join("helper");
    write(helper.clone(), HELPER);
    // SAFETY: the only test of this file starts no thread before this.
    unsafe { std::env::set_var("USRDECK_WEB", &helper) };
    let mut bench = Bench::start(home);
    begin(&mut bench, "a", 1, "end");
    assert_eq!(ended(&bench), ("a".into(), 1, false));
    // Both end with the program, and it starts neither of them again.
    begin(&mut bench, "wait", 2, "");
    begin(&mut bench, "b", 3, "crash");
    assert_eq!(ended(&bench), ("b".into(), 3, true));
    assert_eq!(ended(&bench), ("wait".into(), 2, true));
    begin(&mut bench, "a", 4, "end");
    assert_eq!(ended(&bench), ("a".into(), 4, false));
    // An old number stops nothing.
    let stop = |run| ToProvider::StopRun {
        id: "a".into(),
        run,
    };
    bench.tell("web", stop(4));
    let mut more = bench
        .inbox
        .try_iter()
        .chain(bench.inbox.recv_timeout(Duration::from_millis(500)));
    let more = more.find(|(_, message)| matches!(message, FromProvider::Ended { .. }));
    assert!(more.is_none(), "{more:?}");
}
