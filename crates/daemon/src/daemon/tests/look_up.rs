// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Searches for the options of a setting.

use std::io::{BufRead, BufReader};

use usrdeck_core::ipc::{Message, Outcome};
use usrdeck_core::local::Stream;

use super::*;
use crate::server::Output;

fn look_up(action: &str, key: &str) -> Call {
    Call::LookUp {
        action: action.into(),
        key: key.into(),
        text: "Berlin".into(),
        known: vec![json!("a")],
    }
}

impl Running {
    /// Somebody who reads the replies.
    pub(super) fn reader(&self, number: u64) -> BufReader<Stream> {
        let (own, other) = Stream::pair().unwrap();
        own.set_read_timeout(Some(PATIENCE)).unwrap();
        let output = Output::start(other).unwrap();
        self.events.send(Event::Opened(number, output)).unwrap();
        BufReader::new(own)
    }

    pub(super) fn ask(&self, number: u64, id: u64, call: Call) {
        let request = Request { id, call };
        self.events.send(Event::Request(number, request)).unwrap();
    }

    fn found(&self, provider: &str, id: u64, note: &str) {
        let found = serde_json::from_value(json!({"note": note})).unwrap();
        let message = FromProvider::Found { id, found };
        self.outbox.send((provider.into(), message)).unwrap();
    }

    fn hear_look_up(&self) -> u64 {
        loop {
            if let ToProvider::LookUp { id, key, text, .. } = self.hear() {
                assert_eq!((&*key, &*text), ("town", "Berlin"));
                return id;
            }
        }
    }
}

#[track_caller]
pub(super) fn reply(reader: &mut BufReader<Stream>) -> (u64, Result<Value, String>) {
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if let Message::Reply { id, result } = serde_json::from_str(&line).unwrap() {
            let result = match result {
                Outcome::Ok(value) => Ok(value),
                Outcome::Error(problem) => Err(problem),
            };
            return (id, result);
        }
    }
}

#[test]
fn a_search_needs_no_item_and_ends_in_time() {
    // Nothing of the provider is on a page.
    let running = Running::start(&profile(vec![Page::default()]));
    let mut other = running.reader(2);
    let fields = json!([
        {"key": "town", "label": "Town", "type": "choice", "options": [], "default": "",
         "search": {}},
        {"key": "plain", "label": "Plain", "type": "choice", "options": [], "default": ""},
    ]);
    let action = json!({"id": "fake/weather", "name": "Weather", "category": "", "icon": "",
        "places": ["key"], "fields": fields});
    let actions = vec![serde_json::from_value(action).unwrap()];
    let message = FromProvider::Actions { actions };
    running.outbox.send(("fake".into(), message)).unwrap();
    // It takes another way than requests, so it could come after them.
    loop {
        running.ask(2, 1, Call::Actions);
        let all = reply(&mut other).1.unwrap().to_string();
        if all.contains("fake/weather") {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    running.ask(2, 7, look_up("fake/weather", "town"));
    let first = running.hear_look_up();
    // Another provider cannot answer for this one.
    running.found("other", first, "wrong");
    running.found("fake", first + 1, "wrong");
    running.found("fake", first, "right");
    running.found("fake", first, "again");
    let (id, found) = reply(&mut other);
    assert_eq!((id, &found.unwrap()["note"]), (7, &json!("right")));

    for (action, key) in [
        ("fake/weather", "plain"),
        ("fake/weather", "nothing"),
        ("fake/nothing", "town"),
        ("nobody", "town"),
    ] {
        running.ask(2, 8, look_up(action, key));
        assert!(reply(&mut other).1.is_err(), "{action} {key}");
    }
    let mut long = look_up("fake/weather", "town");
    if let Call::LookUp { text, .. } = &mut long {
        *text = "a".repeat(1000);
    }
    running.ask(2, 9, long);
    assert!(reply(&mut other).1.is_err());

    // Without an answer it ends by itself.
    running.ask(2, 10, look_up("fake/weather", "town"));
    let late = running.hear_look_up();
    let (id, problem) = reply(&mut other);
    assert_eq!((id, problem.unwrap_err().contains("in time")), (10, true));
    running.found("fake", late, "too late");
    running.ask(2, 11, look_up("fake/weather", "town"));
    let last = running.hear_look_up();
    running.found("fake", last, "last");
    assert_eq!(reply(&mut other).1.unwrap()["note"], "last");
}
