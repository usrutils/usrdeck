// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! usrdeck-web ends well while its pages are open.
//! `USRDECK_WEB=target/debug/usrdeck-web cargo test -p usrdeck-plugins --test leave -- --ignored`

mod support;

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::thread;

use serde_json::{Value, json};
use support::{SOON, home, until, write};

/// Starts it with these lines, and also hands over what it says.
fn start(home: &Path, lines: &[Value]) -> (Child, Receiver<Value>) {
    let mut child = Command::new(std::env::var_os("USRDECK_WEB").expect("USRDECK_WEB"))
        .env("USRDECK_HOME", home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    for line in lines {
        writeln!(input, "{line}").unwrap();
    }
    child.stdin = Some(input);
    let (sender, receiver) = channel();
    let output = BufReader::new(child.stdout.take().unwrap());
    thread::spawn(move || {
        for line in output.lines().map_while(Result::ok) {
            let _ = sender.send(serde_json::from_str(&line).unwrap());
        }
    });
    (child, receiver)
}

#[track_caller]
fn hear(receiver: &Receiver<Value>, kind: &str) {
    while receiver.recv_timeout(SOON).expect(kind)["type"] != kind {}
}

/// The end of its input is how usrdeckd ends it.
#[track_caller]
fn end(home: &Path, mut child: Child) {
    drop(child.stdin.take());
    let mut status = None;
    until("the end", || {
        status = child.try_wait().unwrap();
        status.is_some()
    });
    assert_eq!(status.unwrap().code(), Some(0));
    let reports = home.join("state/crashes");
    let count = std::fs::read_dir(reports).map_or(0, Iterator::count);
    assert_eq!(count, 0);
}

#[test]
#[ignore = "needs a desktop session and usrdeck-web"]
fn it_ends_well_with_open_pages() {
    let home = home("leave");
    let folder = home.join("data/plugins/a.usrdeckweb");
    write(
        folder.join("index.html"),
        "<script>setInterval(() => { document.body.append('a'); }, 20)</script>",
    );
    let widget = json!({
        "mode": "widget", "folder": folder, "frames_per_second": 30, "defaults": {},
    });
    let show = |item: &str, action: &str, settings: Value| {
        json!({
            "type": "show", "item": item, "action": action, "settings": settings, "place": "key",
            "position": 0, "width": 72, "height": 72, "look": {},
        })
    };
    let one = show("one", "a/widget", json!({}));

    let (child, said) = start(&home, &[widget.clone(), one.clone()]);
    hear(&said, "draw");
    end(&home, child);
    // Also when the engine is still starting.
    let (child, _said) = start(&home, &[widget, one]);
    end(&home, child);

    let custom = json!({
        "mode": "custom", "html": "a", "css": "", "js": "", "condition": "",
    });
    let granted =
        |item: &str| json!({"type": "granted", "item": item, "hash": "1", "permissions": []});
    let watch = json!({
        "type": "watch", "id": "test", "condition": "web/code",
        "settings": {"js": "setInterval(() => usrdeck.answer(Date.now() % 2 === 0), 5)"},
    });
    let two = show("two", "web/custom", json!({}));
    let lines = [custom, granted("two"), two, granted("test"), watch];
    let (child, said) = start(&home, &lines);
    hear(&said, "draw");
    hear(&said, "state");
    end(&home, child);
    // On Windows the browser processes end a little later and have files open until then.
    until("the browser to end", || {
        std::fs::remove_dir_all(&home).is_ok()
    });
}
