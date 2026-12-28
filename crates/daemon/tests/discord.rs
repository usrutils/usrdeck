// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The Discord plugin as its own process, with a made-up Discord in a temporary folder. The real
//! one is never reached, because the made-up one is found first. On Windows all programs share the
//! name, so this could meet the real one there.

#![cfg(target_os = "linux")]

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

const APP: &str = "123456789012345678";
const PATIENCE: Duration = Duration::from_secs(30);

fn hear(stream: &mut UnixStream) -> Option<Value> {
    let mut head = [0; 8];
    stream.read_exact(&mut head).ok()?;
    let length = u32::from_le_bytes(head[4..].try_into().unwrap());
    let mut body = vec![0; length as usize];
    stream.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

fn say(stream: &mut UnixStream, body: &Value) {
    let body = body.to_string();
    let mut bytes = 1u32.to_le_bytes().to_vec();
    bytes.extend((body.len() as u32).to_le_bytes());
    bytes.extend(body.as_bytes());
    let _ = stream.write_all(&bytes);
}

/// Sends every command, and GONE when a connection ends.
fn discord(folder: &Path) -> Receiver<Value> {
    let listener = UnixListener::bind(folder.join("discord-ipc-0")).unwrap();
    let (sender, heard) = channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            serve(stream.unwrap(), &sender);
            let _ = sender.send(json!({"cmd": "GONE"}));
        }
    });
    heard
}

fn serve(mut stream: UnixStream, heard: &Sender<Value>) {
    hear(&mut stream);
    say(
        &mut stream,
        &json!({"cmd": "DISPATCH", "evt": "READY", "data": {"v": 1}}),
    );
    let mut voice = json!({
        "mute": false, "deaf": false,
        "input": {"volume": 100}, "output": {"volume": 100},
        "mode": {"type": "VOICE_ACTIVITY"},
    });
    while let Some(request) = hear(&mut stream) {
        let data = match request["cmd"].as_str().unwrap_or_default() {
            "AUTHENTICATE" => json!({"user": {"id": "1"}}),
            "SET_VOICE_SETTINGS" => {
                for (key, value) in request["args"].as_object().unwrap() {
                    voice[key] = value.clone();
                }
                voice.clone()
            }
            "GET_VOICE_SETTINGS" => voice.clone(),
            _ => Value::Null,
        };
        let answer = json!({
            "cmd": request["cmd"], "nonce": request["nonce"], "evt": null, "data": data,
        });
        let _ = heard.send(request);
        say(&mut stream, &answer);
    }
}

struct Daemon {
    child: Child,
    home: PathBuf,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.home);
    }
}

struct Client(BufReader<UnixStream>);

impl Client {
    fn call(&mut self, call: Value) -> Value {
        let mut call = call;
        call["id"] = json!(1);
        let line = call.to_string() + "\n";
        self.0.get_mut().write_all(line.as_bytes()).unwrap();
        let mut line = String::new();
        self.0.read_line(&mut line).unwrap();
        let answer: Value = serde_json::from_str(&line).unwrap();
        assert!(answer.to_string().contains("\"ok\""), "{answer}");
        answer
    }

    fn press(&mut self) {
        for kind in ["key-down", "key-up"] {
            self.call(json!({"call": "input", "with": {"input": kind, "key": 0}}));
        }
    }
}

fn wait_for(heard: &Receiver<Value>, command: &str) -> Value {
    loop {
        let request = heard.recv_timeout(PATIENCE).expect(command);
        if request["cmd"] == command {
            return request["args"].clone();
        }
    }
}

/// Discord turns the microphone on again when the connection ends, so neither the connection nor
/// the process may end with the page. `USRDECK_WAIT` is for how many seconds the other page stays
/// open. A plugin that nothing needs ends after five minutes, so 330 shows that this one does not.
#[test]
fn a_mute_survives_another_page() {
    let home = std::env::temp_dir().join(format!("usrdeck-discord-{}", std::process::id()));
    let run = home.join("made-up");
    for folder in ["made-up", "state", "config/profiles"] {
        fs::create_dir_all(home.join(folder)).unwrap();
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let write = |name: &str, content: Value| {
        fs::write(home.join(name), content.to_string()).unwrap();
    };
    write(
        "state/discord.json",
        json!({
            "application": APP, "access": "made-up", "refresh": "made-up",
            "expires": now.as_secs() + 604_800,
        }),
    );
    write(
        "config/plugins.json",
        json!({"format": 1, "options": {"discord": {"application_id": APP}}}),
    );
    write(
        "config/profiles/default.json",
        json!({
            "format": usrdeck_core::model::FORMAT, "id": "default", "name": "Default",
            "pages": [
                {"id": "one", "name": "One", "keys": {"0": {"id": "mute", "action": "discord/mute"}}},
                {"id": "two", "name": "Two"},
            ],
        }),
    );
    let heard = discord(&run);
    let child = Command::new(env!("CARGO_BIN_EXE_usrdeckd"))
        .arg("--simulate=plus")
        .env("USRDECK_HOME", &home)
        .env("XDG_RUNTIME_DIR", &run)
        .envs(["TMPDIR", "TMP", "TEMP"].map(|name| (name, &run)))
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nowhere")
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let mut daemon = Daemon { child, home };
    let start = Instant::now();
    let stream = loop {
        match UnixStream::connect(daemon.home.join("run/usrdeckd.sock")) {
            Ok(stream) => break stream,
            Err(_) => assert!(start.elapsed() < PATIENCE),
        }
        thread::sleep(Duration::from_millis(20));
    };
    let mut client = Client(BufReader::new(stream));

    wait_for(&heard, "GET_SELECTED_VOICE_CHANNEL");
    thread::sleep(Duration::from_millis(300));
    client.press();
    assert_eq!(wait_for(&heard, "SET_VOICE_SETTINGS")["mute"], true);

    client.call(json!({"call": "command", "with": {"name": "page", "id": "two"}}));
    let wait = std::env::var("USRDECK_WAIT").ok();
    let wait = wait.and_then(|wait| wait.parse().ok()).unwrap_or(2);
    let until = Instant::now() + Duration::from_secs(wait);
    loop {
        match heard.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(request) => assert_ne!(request["cmd"], "GONE", "the microphone is on again"),
            Err(RecvTimeoutError::Timeout) => break,
            Err(error) => panic!("{error}"),
        }
    }
    // Back on the page, the same connection unmutes.
    client.call(json!({"call": "command", "with": {"name": "page", "id": "one"}}));
    thread::sleep(Duration::from_millis(500));
    client.press();
    assert_eq!(wait_for(&heard, "SET_VOICE_SETTINGS")["mute"], false);

    client.call(json!({"call": "quit"}));
    assert!(daemon.child.wait().unwrap().success());
    wait_for(&heard, "GONE");
}
