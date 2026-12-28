// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Scripts of routines with the real browser engine. This test plays the daemon.
//! `USRDECK_WEB=target/debug/usrdeck-web cargo test -p usrdeck-plugins --test routines -- --ignored`

mod support;

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use support::{Bench, home};
use usrdeck_core::ipc::Outcome;
use usrdeck_core::provider::{FromProvider, ToProvider};

struct Stage {
    bench: Bench,
    last: u64,
}

impl Stage {
    fn granted(&mut self, id: &str, permissions: &[&str]) {
        let message = json!({
            "type": "granted", "item": id, "hash": "1", "permissions": permissions,
        });
        let message = serde_json::from_value(message).unwrap();
        self.bench.tell("web", message);
    }

    fn begin(&mut self, id: &str, js: &str) -> u64 {
        self.last += 1;
        let event = json!({"when": "key", "trigger": "t", "deck": "TEST1", "data": {"a": 5}});
        let message = ToProvider::Run {
            id: id.into(),
            run: self.last,
            settings: json!({"js": js, "wants": []}),
            event,
        };
        self.bench.tell("web", message);
        self.last
    }

    #[track_caller]
    fn ended(&self) -> (String, u64, Option<String>) {
        self.bench.wait("end", |_, message| match message {
            FromProvider::Ended { id, run, error } => Some((id, run, error)),
            _ => None,
        })
    }

    /// Runs a script that nobody answers, and has its error.
    #[track_caller]
    fn run(&mut self, js: &str) -> Option<String> {
        self.granted("r", &[]);
        let run = self.begin("r", js);
        let (id, number, error) = self.ended();
        assert_eq!((id.as_str(), number), ("r", run));
        error
    }

    #[track_caller]
    fn call(&self) -> (u64, Value) {
        self.bench.wait("call", |_, message| match message {
            FromProvider::Call { id, item, call } => {
                assert_eq!(item.as_deref(), Some("r"));
                Some((id, call))
            }
            _ => None,
        })
    }

    fn reply(&mut self, id: u64, result: Outcome) {
        let item = Some("r".into());
        self.bench
            .tell("web", ToProvider::Reply { id, item, result });
    }

    /// Nothing more is told about a run.
    #[track_caller]
    fn is_quiet(&self) {
        let until = Instant::now() + Duration::from_millis(1500);
        while let Ok((_, message)) = self
            .bench
            .inbox
            .recv_timeout(until.saturating_duration_since(Instant::now()))
        {
            let is_about_it = matches!(
                message,
                FromProvider::Ended { .. } | FromProvider::Call { .. }
            );
            assert!(!is_about_it, "{message:?}");
        }
    }
}

#[test]
#[ignore = "needs a desktop session and usrdeck-web"]
fn scripts_of_routines() {
    let mut stage = Stage {
        bench: Bench::start(home("routines")),
        last: 0,
    };

    // Nobody allowed it.
    let run = stage.begin("stranger", "1");
    let (id, number, error) = stage.ended();
    assert_eq!((id.as_str(), number), ("stranger", run));
    assert!(error.unwrap().contains("allowed"));

    // It knows why it runs, can wait, and can end early.
    let code = "const { when, data } = usrdeck.event;\n\
                await new Promise((done) => setTimeout(done, 50));\n\
                if (usrdeck.place === 'routine' && when === 'key' && data.a === 5) return;\n\
                throw 'wrong' // without a line at the end";
    let start = Instant::now();
    assert_eq!(stage.run(code), None);
    println!("the first run took {:?}", start.elapsed());
    let start = Instant::now();
    assert_eq!(stage.run(""), None);
    println!("the next one took {:?}", start.elapsed());

    // The lines are those of the user.
    let error = stage.run("\n\nthrow new Error('no');").unwrap();
    assert_eq!(error, "Error: no, line 3");
    let error = stage.run("await 1;\nconst = 3;").unwrap();
    assert!(error.ends_with(", line 2"), "{error}");
    let error = stage.run("missing()").unwrap();
    assert!(error.ends_with(", line 1"), "{error}");
    stage.granted("r", &[]);
    stage.begin("r", "console.log('hi'); throw 1");
    let line = stage.bench.wait("line", |_, message| match message {
        FromProvider::Console(line) => Some(line),
        _ => None,
    });
    assert_eq!((line.text.as_str(), line.line), ("hi", Some(1)));
    assert!(line.column.unwrap() < 15, "{line:?}");
    assert_eq!(stage.ended().2.as_deref(), Some("1"));

    // Calls with their answers, and an error of one.
    let code = "await usrdeck.deck.look({ key: 1 }, { title: 'a' });\n\
                await usrdeck.deck.put({ key: 2 }, { action: 'builtin/clock' });\n\
                usrdeck.setSettings({ a: 1 }); usrdeck.done(); usrdeck.answer(true);\n\
                await usrdeck.deck.keep();";
    stage.granted("r", &["deck"]);
    let run = stage.begin("r", code);
    let calls = [
        json!({"call": "change-look", "with": {"spot": {"key": 1}, "look": {"title": "a"}}}),
        json!({"call": "put-item", "with": {
            "spot": {"key": 2}, "item": {"action": "builtin/clock"},
        }}),
        json!({"call": "keep"}),
    ];
    for (place, wanted) in calls.into_iter().enumerate() {
        let (id, call) = stage.call();
        assert_eq!(call, wanted);
        let result = match place {
            2 => Outcome::Error("not now".into()),
            _ => Outcome::Ok(Value::Null),
        };
        stage.reply(id, result);
    }
    let error = Some("Error: not now, line 4".into());
    assert_eq!(stage.ended(), ("r".into(), run, error));

    // What it did not wait for is cut off.
    assert_eq!(
        stage.run("setInterval(() => usrdeck.deck.items(), 5);"),
        None
    );
    stage.is_quiet();

    // Two of them at once. The one that never ends can be stopped, and only it.
    stage.granted("loop", &[]);
    let hanging = stage.begin("loop", "for (;;) {}");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(stage.run("await usrdeck.storage.set('a', 1)"), None);
    let id = "loop".to_owned();
    stage.bench.tell(
        "web",
        ToProvider::StopRun {
            id: id.clone(),
            run: hanging,
        },
    );
    let (ended, number, error) = stage.ended();
    assert_eq!((ended, number), (id, hanging));
    assert!(error.unwrap().contains("stopped"));
    stage.is_quiet();
    // A new run, with what the last one saved.
    let code = "if (await usrdeck.storage.get('a') !== 1) throw 'lost'";
    assert_eq!(stage.run(code), None);
    let error = stage.run("for (;;) {}").unwrap();
    assert!(error.contains("respond"), "{error}");
    assert_eq!(stage.run(""), None);
}
