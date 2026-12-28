// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Nothing of a plugin is left when the host stops, and also not when its process is killed.
//! systemd does not clean up after usrdeckd.

// The scripts in here start only there. `programs.rs` tests all systems.
#![cfg(target_os = "linux")]

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::json;
use support::{Bench, home, until, write};
use usrdeck_core::action::Place;

const CRASH: &str = "USRDECK_TEST_CRASH";
const MANIFEST: &str = "name = 'Stubborn'\ncommand = ['./run']\n\
    [[actions]]\nid = 'a'\nname = 'A'\nplaces = ['key']\n";

/// It and its child close no input and ignore the friendly signal.
const STUBBORN: &str = r#"#!/bin/sh
trap '' TERM
sh -c 'trap "" TERM; echo $$ > "$1/child"; while :; do sleep 0.1; done' sh "$PWD" &
echo $$ > "$PWD/parent"
while :; do sleep 0.1; done
"#;

fn start(home: PathBuf) -> (Bench, PathBuf) {
    let folder = home.join("data/plugins/stubborn.usrdeck");
    write(folder.join("plugin.toml"), MANIFEST);
    write(folder.join("run"), STUBBORN);
    let mut bench = Bench::start(home);
    bench.show("a", "stubborn/a", json!({}), Place::Key);
    (bench, folder)
}

fn numbers(folder: &Path) -> Option<[u32; 2]> {
    let number = |name| {
        let text = fs::read_to_string(folder.join(name)).ok()?;
        text.trim().parse().ok()
    };
    Some([number("parent")?, number("child")?])
}

/// A zombie is over too. Somebody else has to collect it.
fn is_running(number: u32) -> bool {
    let status = fs::read_to_string(format!("/proc/{number}/stat")).unwrap_or_default();
    let state = status.rsplit_once(") ").map(|(_, rest)| rest);
    state.is_some_and(|state| !state.starts_with('Z'))
}

#[test]
fn nothing_is_left() {
    // The second process of this test: it hosts the plugin until somebody kills it.
    if let Some(home) = std::env::var_os(CRASH) {
        // SAFETY: nothing else runs in this process yet.
        unsafe { std::env::set_var("USRDECK_HOME", &home) };
        let _bench = start(home.into());
        loop {
            std::thread::park();
        }
    }

    let (mut bench, folder) = start(home("end"));
    until("the start", || numbers(&folder).is_some());
    let running = numbers(&folder).unwrap();
    assert!(running.into_iter().all(is_running));
    // The host alone, as when the daemon does not stop the providers.
    bench.host.stop();
    // The signal was sent, but a busy system may take a moment to end the child.
    until("the end", || !running.into_iter().any(is_running));
    drop(bench);

    let home = home("crash");
    let folder = home.join("data/plugins/stubborn.usrdeck");
    let mut host = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "nothing_is_left"])
        .env(CRASH, &home)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    until("the start", || numbers(&folder).is_some());
    let running = numbers(&folder).unwrap();
    assert!(running.into_iter().all(is_running));
    host.kill().unwrap();
    host.wait().unwrap();
    until("the end", || !running.into_iter().any(is_running));
    fs::remove_dir_all(home).unwrap();
}
