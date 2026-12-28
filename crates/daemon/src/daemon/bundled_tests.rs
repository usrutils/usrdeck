// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A bundled plugin with settings and a button of its own.

use std::sync::mpsc::sync_channel;
use std::sync::{LazyLock, Mutex};

use serde_json::json;
use usrdeck_core::provider::{Options, Outbox};

use super::code_tests::{Four, Plain};
use super::*;
use crate::testing::Folder;

/// What the plugin hears.
static HEARD: LazyLock<Mutex<Vec<ToProvider>>> = LazyLock::new(Mutex::default);

struct Radio;

impl Provider for Radio {
    fn name(&self) -> &str {
        "radio"
    }

    fn handle(&mut self, message: ToProvider) {
        if !matches!(message, ToProvider::Units(_)) {
            HEARD.lock().unwrap().push(message);
        }
    }
}

fn start(folder: &Folder) -> Daemon {
    let (events, _) = sync_channel(256);
    let (mailbox, _): (Mailbox, Outbox) = Mailbox::start(|| {}).unwrap();
    let file = |name: &str| folder.0.join(name);
    let paths = Paths {
        profiles: file("profiles"),
        state: file("state.json"),
        settings: file("settings.json"),
        stats: file("stats"),
        grants: file("grants.json"),
        pictures: None,
    };
    let decks = Decks::start(Vec::<usrdeck_device::Simulated>::new(), |_| {});
    let kept = file("plugins.json");
    let is_removed = removed_plugins(&kept).contains("radio");
    let plugins = Box::new(Four::new(is_removed, || Box::new(Radio)));
    let mut daemon = Daemon::new(
        paths,
        events,
        mailbox,
        decks,
        Box::new(Plain),
        plugins,
        None,
    )
    .unwrap();
    daemon.keep_options(kept);
    daemon.add_plugins();
    daemon
}

/// All that the plugin was told since the last time.
#[track_caller]
fn heard(count: usize) -> Vec<ToProvider> {
    let start = Instant::now();
    while HEARD.lock().unwrap().len() < count {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    std::mem::take(&mut HEARD.lock().unwrap())
}

fn values(values: Value) -> ToProvider {
    let Value::Object(values) = values else {
        panic!("no object");
    };
    ToProvider::Options { values }
}

fn map(value: Value) -> serde_json::Map<String, Value> {
    value.as_object().unwrap().clone()
}

fn options(is_on: bool) -> Options {
    serde_json::from_value(json!({
        "status": "Off",
        "fields": [
            {"key": "station", "label": "Station", "type": "text", "default": "One"},
            {"key": "loud", "label": "Loud", "type": "switch", "default": false},
        ],
        "buttons": [{"id": "connect", "label": "Connect", "is_on": is_on}],
        "values": {"station": "made up"},
    }))
    .unwrap()
}

/// Not a test of its own, because all plugins here share one list of what they heard.
fn a_switch_can_need_another_setting() {
    let folder = Folder::new();
    let mut daemon = start(&folder);
    let mut options = options(false);
    options.fields[0].default = "".into();
    options.fields[1].needs = Some("station".into());
    daemon.options_from("radio", options);
    let mut set = |values| daemon.set_options("radio", map(values));
    let problem = set(json!({"loud": true})).unwrap_err();
    assert_eq!(problem, "Loud needs a value for Station first");
    assert!(set(json!({"loud": true, "station": ""})).is_err());
    set(json!({"loud": false})).unwrap();
    set(json!({"loud": true, "station": "One"})).unwrap();
    set(json!({"loud": true})).unwrap();
}

#[test]
fn settings_of_a_bundled_plugin_are_checked_and_kept() {
    let folder = Folder::new();
    let mut daemon = start(&folder);
    assert_eq!(heard(1), [values(json!({}))]);
    assert!(
        daemon
            .set_options("radio", map(json!({"station": "Two"})))
            .is_err()
    );

    // The daemon knows the values, not the plugin.
    daemon.options_from("radio", options(false));
    assert_eq!(heard(1), [values(json!({"station": "One", "loud": false}))]);
    let info = daemon.plugin_list().remove(0);
    assert_eq!((info.id.as_str(), info.running), ("radio", true));
    assert_eq!(info.options.unwrap().values["station"], "One");

    for wrong in [
        json!({"station": 5}),
        json!({"loud": "yes"}),
        json!({"other": 1}),
        // Nothing of it is taken when one part is wrong.
        json!({"station": "Three", "loud": 1}),
    ] {
        assert!(daemon.set_options("radio", map(wrong)).is_err());
    }
    daemon
        .set_options("radio", map(json!({"station": "Two"})))
        .unwrap();
    assert_eq!(heard(1), [values(json!({"station": "Two", "loud": false}))]);

    assert!(daemon.press_option("radio", "connect".into()).is_err());
    daemon.options_from("radio", options(true));
    daemon.press_option("radio", "connect".into()).unwrap();
    assert_eq!(
        heard(1),
        [ToProvider::Button {
            id: "connect".into()
        }]
    );
    assert!(daemon.press_option("radio", "other".into()).is_err());

    // Removing it forgets nothing, also over a new start.
    daemon.remove_plugin("radio").unwrap();
    let info = daemon.plugin_list().remove(0);
    assert!(info.removed && !info.running && info.options.is_none() && info.problem.is_none());
    daemon.options_from("radio", options(true));
    assert!(
        daemon
            .set_options("radio", map(json!({"loud": true})))
            .is_err()
    );
    drop(daemon);
    let mut daemon = start(&folder);
    assert!(daemon.plugin_list()[0].removed);
    daemon.add_plugin("radio").unwrap();
    assert_eq!(heard(1), [values(json!({"station": "Two"}))]);
    drop(daemon);
    a_switch_can_need_another_setting();
}
