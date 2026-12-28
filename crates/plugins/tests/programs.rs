// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Plugins that are programs, on every system. This program is all of it: the test, both plugins,
//! what they start, and a host that crashes. Python is not on every computer with Windows.

mod support;

use std::io::{BufRead, Read, Write, stdin};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;
use std::{env, fs, thread};

use serde_json::{Value, json};
use support::{Bench, SOON, home, write};
use tungstenite::Message;
use usrdeck_core::action::Place;

const NATIVE: &str = "name = 'Family'\ncommand = ['./run', 'plugin']\n\
    [[actions]]\nid = 'a'\nname = 'A'\nplaces = ['key']\n";
const ELGATO: &str = r#"{"Name": "Fake", "Version": "1", "CodePath": "nothing",
    "CodePathLin": "run", "CodePathWin": "run.exe",
    "Actions": [{"UUID": "com.example.fake.key", "Name": "Key", "States": [{"Title": "Off"}]}]}"#;
const KEY: &str = "com.example.fake/com.example.fake.key";

fn main() {
    let words: Vec<String> = env::args().skip(1).collect();
    match words.first().map(String::as_str) {
        Some("plugin") => native_plugin(),
        Some("child") => stay(),
        Some("-port") => elgato_plugin(&words),
        Some("host") => crashing_host(&words[1]),
        // From other tools for tests.
        Some("--list") => {}
        _ => {
            programs_run_and_end_with_their_children();
            a_plugin_with_a_connection();
            println!("test result: ok. 2 passed; 0 failed");
        }
    }
}

/// The connection to the test closes when this process is gone, however it ends.
fn stay() -> ! {
    let port = fs::read_to_string("port").unwrap();
    let mut test = TcpStream::connect(("127.0.0.1", port.parse().unwrap())).unwrap();
    test.write_all(b"!").unwrap();
    loop {
        thread::sleep(Duration::from_secs(60));
    }
}

/// It ignores the end of its input.
fn native_plugin() {
    let mut child = Command::new(env::current_exe().unwrap());
    // Without its pipes, or they stay open with it.
    child.arg("child").stdin(Stdio::null());
    child.stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = child.spawn().unwrap();
    thread::spawn(move || child.wait());
    thread::spawn(|| {
        for line in stdin().lock().lines() {
            let message: Value = serde_json::from_str(&line.unwrap()).unwrap();
            if message["type"] == "show" {
                let area = json!({"x": 0, "y": 0, "width": 10, "height": 10});
                let shape = json!({"type": "text", "area": area, "text": "ready", "size": 10,
                    "color": "#ffffff"});
                let drawing = json!({ "shapes": [shape] });
                let draw = json!({"type": "draw", "item": message["item"], "drawing": drawing});
                println!("{draw}");
            }
        }
    });
    stay()
}

fn elgato_plugin(words: &[String]) {
    let given = |name: &str| {
        let place = words.iter().position(|word| word == name).unwrap();
        words[place + 1].as_str()
    };
    let info: Value = serde_json::from_str(given("-info")).unwrap();
    let system = info["application"]["platform"].as_str().unwrap();
    let address = format!("ws://127.0.0.1:{}", given("-port"));
    let (mut socket, _) = tungstenite::connect(address).unwrap();
    let hello = json!({"event": given("-registerEvent"), "uuid": given("-pluginUUID")});
    socket.send(Message::text(hello.to_string())).unwrap();
    while let Ok(message) = socket.read() {
        let Message::Text(text) = message else {
            continue;
        };
        let message: Value = serde_json::from_str(&text).unwrap();
        if message["event"] == "willAppear" {
            let title = json!({"event": "setTitle", "context": message["context"],
                "payload": {"title": format!("On {system}")}});
            socket.send(Message::text(title.to_string())).unwrap();
        }
    }
}

fn install(folder: &Path, about: &str, text: &str) {
    write(folder.join(about), text);
    let name = format!("run{}", env::consts::EXE_SUFFIX);
    fs::copy(env::current_exe().unwrap(), folder.join(name)).unwrap();
}

fn show(home: std::path::PathBuf) -> Bench {
    let mut bench = Bench::start(home);
    let list = bench.host.list();
    let family = list.iter().find(|plugin| plugin.id == "family").unwrap();
    assert_eq!(family.problem, None);
    bench.show("a", "family/a", json!({}), Place::Key);
    bench
}

/// The second process of the test. The first one kills it.
fn crashing_host(home: &str) {
    // SAFETY: nothing else runs in this process yet.
    unsafe { env::set_var("USRDECK_HOME", home) };
    let _bench = show(home.into());
    loop {
        thread::park();
    }
}

fn programs_run_and_end_with_their_children() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    // Each host removes its folder at the end.
    let new_home = |name: &str| {
        let home = home(name);
        let folder = home.join("data/plugins/family.usrdeck");
        install(&folder, "plugin.toml", NATIVE);
        write(folder.join("port"), &port.to_string());
        home
    };
    // The plugin and its child, in any order.
    let family = || {
        [(); 2].map(|()| {
            let (mut one, _) = listener.accept().unwrap();
            one.set_read_timeout(Some(SOON)).unwrap();
            one.read_exact(&mut [0]).unwrap();
            one
        })
    };
    let is_gone = |mut one: TcpStream| match one.read(&mut [0]) {
        Ok(count) => count == 0,
        // Windows says it like this when a process is ended from outside.
        Err(error) => error.kind() == std::io::ErrorKind::ConnectionReset,
    };

    let mut bench = show(new_home("programs"));
    bench.drawing("a", |text| text.contains("ready"));
    let both = family();
    bench.host.stop();
    assert!(both.into_iter().all(is_gone));
    drop(bench);

    let home = new_home("crash");
    let mut host = Command::new(env::current_exe().unwrap());
    let mut host = host.arg("host").arg(&home).spawn().unwrap();
    let both = family();
    host.kill().unwrap();
    host.wait().unwrap();
    assert!(both.into_iter().all(is_gone));
    let _ = fs::remove_dir_all(home);
}

fn a_plugin_with_a_connection() {
    let home = home("connection");
    let folder = home.join("data/plugins/com.example.fake.sdPlugin");
    install(&folder, "manifest.json", ELGATO);
    let mut bench = Bench::start(home);
    bench.show("key", KEY, json!({}), Place::Key);
    let title = format!("On {}", env::consts::OS);
    bench.drawing("key", |text| text.contains(&title));
    bench.host.stop();
}
