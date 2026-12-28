// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Everything here talks to a made-up Discord in a temporary folder, never to the real one.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;

use usrdeck_core::draw::{Drawing, Shape};
use usrdeck_core::ipc::Outcome;
use usrdeck_core::local::{Listener, Stream};
use usrdeck_core::provider::Provider;

use super::*;
use crate::link::tests::{hear, say};
use crate::state::tests::{channel as call, person, voice};

const APP: &str = "123456789012345678";
const SOON: Duration = Duration::from_secs(20);

/// What the made-up token server got, and what it answers.
type Forms = Arc<Mutex<Vec<String>>>;

fn token_server(answers: Vec<(u16, Value)>) -> (String, Forms) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let forms = Forms::default();
    let kept = forms.clone();
    thread::spawn(move || {
        for (status, answer) in answers {
            let (mut stream, _) = listener.accept().unwrap();
            let mut got = Vec::new();
            let mut part = [0; 1024];
            loop {
                let count = stream.read(&mut part).unwrap();
                got.extend_from_slice(&part[..count]);
                let text = String::from_utf8_lossy(&got).to_lowercase();
                let Some((head, body)) = text.split_once("\r\n\r\n") else {
                    continue;
                };
                let length = head
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "));
                if body.len() >= length.unwrap().trim().parse().unwrap() {
                    break;
                }
            }
            let text = String::from_utf8(got).unwrap();
            let (head, body) = text.split_once("\r\n\r\n").unwrap();
            let path = head.split(' ').nth(1).unwrap();
            kept.lock().unwrap().push(format!("{path} {body}"));
            let answer = answer.to_string();
            let length = answer.len();
            let head = format!("HTTP/1.1 {status} X\r\nContent-Length: {length}\r\n");
            write!(stream, "{head}Connection: close\r\n\r\n{answer}").unwrap();
        }
    });
    (address, forms)
}

fn fresh(name: &str) -> Value {
    json!({
        "access_token": format!("access-{name}"),
        "refresh_token": format!("refresh-{name}"),
        "expires_in": 604_800,
    })
}

/// Where the made-up Discord is. On Windows, pipes are not in folders of the disk.
fn place(folder: &std::path::Path) -> std::path::PathBuf {
    if cfg!(windows) {
        std::path::Path::new(r"\\.\pipe").join(folder.file_name().unwrap())
    } else {
        folder.into()
    }
}

/// A Discord for one connection at a time. It answers like the real one and keeps the requests.
struct Fake {
    requests: Receiver<Value>,
    /// The end of the last connection, for events.
    stream: Arc<Mutex<Option<Stream>>>,
    /// The error codes for some commands.
    errors: Errors,
}

type Errors = Arc<Mutex<HashMap<&'static str, i64>>>;

impl Fake {
    fn start(folder: &std::path::Path) -> Self {
        let listener = Listener::bind(&place(folder).join("discord-ipc-0")).unwrap();
        let (sender, requests) = channel();
        let stream = Arc::new(Mutex::new(None));
        let shared = stream.clone();
        let errors = Errors::default();
        let failing = errors.clone();
        thread::spawn(move || {
            loop {
                let mut one = listener.accept().unwrap();
                let (_, hello) = hear(&mut one).unwrap();
                if hello["client_id"] != APP {
                    say(
                        &mut one,
                        2,
                        &json!({"code": 4000, "message": "Invalid Client ID"}),
                    );
                    continue;
                }
                say(
                    &mut one,
                    1,
                    &json!({"cmd": "DISPATCH", "evt": "READY", "data": {"v": 1}}),
                );
                *shared.lock().unwrap() = Some(one.try_clone().unwrap());
                Self::serve(&mut one, &sender, &failing);
                if sender.send(json!({"cmd": "GONE"})).is_err() {
                    return;
                }
            }
        });
        Self {
            requests,
            stream,
            errors,
        }
    }

    /// More than the old scopes, or their events.
    fn is_more(request: &Value) -> bool {
        let text = request.to_string();
        ["rpc.video", "SCREENSHARE", "VIDEO"]
            .iter()
            .any(|one| text.contains(one))
    }

    fn fail(&self, command: &'static str, code: i64) {
        self.errors.lock().unwrap().insert(command, code);
    }

    fn serve(stream: &mut Stream, requests: &Sender<Value>, errors: &Errors) {
        let mut settings = voice(false, false);
        while let Some((_, request)) = hear(stream) {
            let args = &request["args"];
            let mut evt = Value::Null;
            let command = request["cmd"].as_str().unwrap();
            let error = errors.lock().unwrap().get(command).copied();
            let data = match command {
                "AUTHORIZE" | "SUBSCRIBE" | "TOGGLE_SCREENSHARE" | "TOGGLE_VIDEO"
                    if error.is_some() && Self::is_more(&request) =>
                {
                    evt = json!("ERROR");
                    json!({"code": error, "message": "x"})
                }
                "AUTHORIZE" => json!({"code": "code-1"}),
                "AUTHENTICATE" if args["access_token"] == "access-bad" => {
                    evt = json!("ERROR");
                    json!({"code": 4009, "message": "x"})
                }
                "AUTHENTICATE" => json!({"user": {"id": "1"}}),
                "GET_VOICE_SETTINGS" => settings.clone(),
                "SET_VOICE_SETTINGS" => {
                    for (key, value) in args.as_object().unwrap() {
                        match value.as_object() {
                            Some(inner) => inner.iter().for_each(|(inner, value)| {
                                settings[key][inner] = value.clone();
                            }),
                            None => settings[key] = value.clone(),
                        }
                    }
                    settings.clone()
                }
                // The new settings of this person, like the real one.
                "SET_USER_VOICE_SETTINGS" => args.clone(),
                "GET_SELECTED_VOICE_CHANNEL" => call(),
                "GET_GUILDS" => json!({"guilds": [{"id": "5", "name": "Home"}]}),
                "GET_CHANNELS" => json!({"channels": [
                    {"id": "70", "name": "Kitchen", "type": 2},
                    {"id": "72", "name": "notes", "type": 0},
                ]}),
                "SELECT_VOICE_CHANNEL" if args["force"] != true => {
                    evt = json!("ERROR");
                    json!({"code": 5003, "message": "x"})
                }
                _ => Value::Null,
            };
            let answer = json!({
                "cmd": request["cmd"], "nonce": request["nonce"], "evt": evt, "data": data,
            });
            let _ = requests.send(request);
            say(stream, 1, &answer);
        }
    }

    /// The next request with this command. Those before it are skipped.
    fn next(&self, command: &str) -> Value {
        loop {
            let request = self.requests.recv_timeout(SOON).expect(command);
            if request["cmd"] == command {
                return request["args"].clone();
            }
        }
    }

    fn event(&self, event: &str, data: Value) {
        let mut stream = self.stream.lock().unwrap();
        let message = json!({"cmd": "DISPATCH", "evt": event, "data": data});
        say(stream.as_mut().unwrap(), 1, &message);
    }

    fn end(&self) {
        let stream = self.stream.lock().unwrap().take();
        stream.unwrap().shutdown().unwrap();
    }
}

struct Stage {
    provider: Box<dyn Provider>,
    inbox: Receiver<(String, FromProvider)>,
    folder: tempfile::TempDir,
    /// Everything that the provider has said, for a search for secrets.
    said: String,
}

impl Stage {
    fn new(server: &str, token: Option<(&str, u64)>) -> Self {
        let folder = tempfile::tempdir().unwrap();
        if let Some((name, lasts)) = token {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
            let saved = json!({
                "application": APP,
                "access": format!("access-{name}"),
                "refresh": format!("refresh-{name}"),
                "expires": now.unwrap().as_secs() + lasts,
            });
            std::fs::write(folder.path().join("discord.json"), saved.to_string()).unwrap();
        }
        let (outbox, inbox) = channel();
        let places = Places {
            folders: vec![place(folder.path())],
            server: server.into(),
            state: folder.path().into(),
        };
        let mut provider = crate::start_with(outbox, places);
        let values = json!({"application_id": APP}).as_object().unwrap().clone();
        provider.handle(ToProvider::Options { values });
        Self {
            provider,
            inbox,
            folder,
            said: String::new(),
        }
    }

    fn sharing(&mut self, is_on: bool) {
        let values = json!({"application_id": APP, "sharing": is_on});
        let values = values.as_object().unwrap().clone();
        self.provider.handle(ToProvider::Options { values });
    }

    fn show(&mut self, item: &str, settings: Value) {
        self.provider.handle(ToProvider::Show {
            item: item.into(),
            action: format!("discord/{item}"),
            settings,
            place: Place::Strip,
            position: 0,
            width: 400,
            height: 100,
            look: Look::default(),
        });
    }

    fn press(&mut self, item: &str) {
        self.provider
            .handle(ToProvider::KeyDown { item: item.into() });
    }

    fn button(&mut self, id: &str) {
        self.provider.handle(ToProvider::Button { id: id.into() });
    }

    fn until<T>(&mut self, what: &str, mut find: impl FnMut(FromProvider) -> Option<T>) -> T {
        loop {
            let (_, message) = self.inbox.recv_timeout(SOON).expect(what);
            self.said += &serde_json::to_string(&message).unwrap();
            if let Some(found) = find(message) {
                return found;
            }
        }
    }

    fn status(&mut self, wanted: &str) {
        self.until(wanted, |message| match message {
            FromProvider::Options(options) => (options.status == wanted).then_some(()),
            _ => None,
        });
    }

    /// Until the item can be used. The status says "connected" a moment before Discord has sent how
    /// everything is, and the picture with it may have come already, so this asks for a new one.
    fn waits_for(&mut self, item: &str, wanted: &str) {
        self.show(item, Value::Null);
        self.says(item, wanted);
    }

    /// Until a picture of the item has this text.
    fn reads(&mut self, item: &str, wanted: &str) {
        self.until(wanted, |message| match message {
            FromProvider::Draw { item: id, drawing } if id == item => {
                texts(&drawing).contains(&wanted.to_string()).then_some(())
            }
            _ => None,
        });
    }

    fn fails(&mut self) -> String {
        self.until("a problem", |message| match message {
            FromProvider::Failed { message, .. } => Some(message),
            _ => None,
        })
    }

    fn ask(&mut self, name: &str, with: Value) {
        self.provider.handle(ToProvider::Ask {
            id: 7,
            from: "a".into(),
            from_name: "A".into(),
            name: name.into(),
            with,
        });
    }

    fn answer(&mut self) -> Result<Value, String> {
        self.until("an answer", |message| match message {
            FromProvider::Answer { id: 7, result } => Some(match result {
                Outcome::Ok(value) => Ok(value),
                Outcome::Error(error) => Err(error),
            }),
            _ => None,
        })
    }

    /// Until an event for pages is right.
    fn tells(&mut self, wanted: impl Fn(&Value) -> bool) {
        self.until("an event", |message| match message {
            FromProvider::Emit { name, with } => (name == "change" && wanted(&with)).then_some(()),
            _ => None,
        });
    }

    fn file(&self) -> Option<Value> {
        let read = std::fs::read(self.folder.path().join("discord.json")).ok()?;
        Some(serde_json::from_slice(&read).unwrap())
    }
}

fn texts(drawing: &Drawing) -> Vec<String> {
    let text = |shape: &Shape| match shape {
        Shape::Text { text, .. } => Some(text.clone()),
        _ => None,
    };
    drawing.shapes.iter().filter_map(text).collect()
}

#[test]
fn signing_in_and_out() {
    let wants_address = json!({"error": "invalid_request", "error_description": "redirect_uri"});
    let answers = vec![(400, wants_address), (200, fresh("one")), (200, json!({}))];
    let (server, forms) = token_server(answers);
    let mut stage = Stage::new(&server, None);
    let fake = Fake::start(stage.folder.path());
    stage.show("mute", Value::Null);
    stage.reads("mute", "Not connected");
    stage.press("mute");
    assert!(stage.fails().starts_with("Press Connect"));
    assert!(
        fake.requests.try_recv().is_err(),
        "nobody has pressed Connect"
    );

    stage.button("connect");
    let asked = fake.next("AUTHORIZE");
    assert_eq!(
        asked["scopes"],
        json!(["rpc", "rpc.voice.read", "rpc.voice.write"])
    );
    assert_eq!(asked["code_challenge_method"], "S256");
    assert_eq!(fake.next("AUTHENTICATE")["access_token"], "access-one");
    stage.reads("mute", "On");
    stage.press("mute");
    stage.reads("mute", "Muted");
    assert_eq!(stage.file().unwrap()["refresh"], "refresh-one");

    stage.button("sign-out");
    fake.next("GONE");
    stage.reads("mute", "Not connected");
    stage.status("Not signed in");
    assert!(stage.file().is_none());
    let until = Instant::now() + SOON;
    while forms.lock().unwrap().len() < 3 && Instant::now() < until {
        thread::sleep(Duration::from_millis(10));
    }
    stage.provider.stop();
    let forms = forms.lock().unwrap().clone();
    assert!(forms[0].starts_with("/token ") && !forms[0].contains("redirect"));
    assert!(forms[1].contains("redirect_uri=http") && forms[1].contains("code_verifier="));
    assert!(forms[2].starts_with("/token/revoke ") && forms[2].contains("refresh-one"));
    assert!(forms.iter().all(|form| !form.contains("secret")));
    for secret in ["access-one", "refresh-one", "code-1"] {
        assert!(!stage.said.contains(secret));
    }
}

#[test]
fn the_true_state_is_shown_and_the_connection_stays() {
    let mut stage = Stage::new("http://127.0.0.1:1", Some(("one", 604_800)));
    let fake = Fake::start(stage.folder.path());
    stage.show("mute", Value::Null);
    stage.reads("mute", "On");
    // Somebody mutes in Discord itself.
    fake.event("VOICE_SETTINGS_UPDATE", voice(true, false));
    stage.reads("mute", "Muted");
    stage.press("mute");
    assert_eq!(fake.next("SET_VOICE_SETTINGS"), json!({"mute": false}));
    stage.reads("mute", "On");

    // Another page without Discord, and back.
    stage.provider.handle(ToProvider::Hide {
        item: "mute".into(),
    });
    stage.show("deafen", Value::Null);
    stage.press("deafen");
    assert_eq!(fake.next("SET_VOICE_SETTINGS"), json!({"deaf": true}));
    stage.reads("deafen", "Deafened");

    fake.end();
    stage.reads("deafen", "Not connected");
    stage.status(AWAY);
    stage.press("deafen");
    assert_eq!(stage.fails(), AWAY);
    // It connects again by itself, and asks instead of remembering.
    fake.next("GET_VOICE_SETTINGS");
    stage.reads("deafen", "On");
    stage.provider.stop();
    fake.next("GONE");
}

#[test]
fn an_old_token_is_replaced_before_it_is_used() {
    let (server, forms) = token_server(vec![(200, fresh("two"))]);
    let mut stage = Stage::new(&server, Some(("one", 60)));
    let fake = Fake::start(stage.folder.path());
    stage.show("mute", Value::Null);
    assert_eq!(fake.next("AUTHENTICATE")["access_token"], "access-two");
    stage.reads("mute", "On");
    assert_eq!(stage.file().unwrap()["refresh"], "refresh-two");
    let forms = forms.lock().unwrap().clone();
    assert!(forms[0].contains("grant_type=refresh_token") && forms[0].contains("refresh-one"));
    stage.provider.stop();
}

#[test]
fn a_refused_token_ends_the_sign_in() {
    let over = json!({"error": "invalid_grant"});
    let (server, _) = token_server(vec![(400, over)]);
    let mut stage = Stage::new(&server, Some(("bad", 604_800)));
    let _fake = Fake::start(stage.folder.path());
    stage.show("mute", Value::Null);
    stage.status(OVER);
    assert!(stage.file().is_none());
    stage.provider.stop();
}

#[test]
fn a_secret_application_keeps_its_token() {
    let secret = json!({"error": "invalid_client"});
    let (server, _) = token_server(vec![(401, secret)]);
    let mut stage = Stage::new(&server, Some(("one", 60)));
    let _fake = Fake::start(stage.folder.path());
    stage.show("mute", Value::Null);
    stage.status(NOT_PUBLIC);
    assert!(stage.file().is_some());
    stage.provider.stop();
}

#[test]
fn people_channels_and_volumes() {
    let mut stage = Stage::new("http://127.0.0.1:1", Some(("one", 604_800)));
    let fake = Fake::start(stage.folder.path());
    stage.show("call", Value::Null);
    stage.reads("call", "Mia");
    let speaking = |request: &Value| request["evt"] == "SPEAKING_START";
    while !speaking(&fake.requests.recv_timeout(SOON).unwrap()) {}
    fake.event("VOICE_STATE_CREATE", person("3", "Ben", false));
    stage.reads("call", "Ben");

    stage.show("person", json!({"person": "2"}));
    stage.reads("person", "110%");
    for _ in 0..5 {
        stage.provider.handle(ToProvider::DialTurn {
            item: "person".into(),
            dial: 0,
            steps: 1,
            pressed: false,
        });
    }
    let mut volume = 0;
    while volume != 135 {
        volume = fake.next("SET_USER_VOICE_SETTINGS")["volume"]
            .as_u64()
            .unwrap();
        assert!(volume % 5 == 0 && volume <= 135);
    }

    stage.show("join", json!({"channel": "70"}));
    let options = stage.until("the channel", |message| {
        let FromProvider::Actions { actions } = message else {
            return None;
        };
        let text = serde_json::to_string(&actions).unwrap();
        text.contains("Home: Kitchen").then_some(text)
    });
    assert!(options.contains("Mia") && !options.contains("notes"));
    stage.show("join", json!({"channel": "71"}));
    stage.press("join");
    assert!(stage.fails().starts_with("You are in another channel"));
    stage.provider.stop();
    // Only the names that were chosen are saved. Ben was not.
    let names = std::fs::read_to_string(stage.folder.path().join("discord-names.json")).unwrap();
    assert!(names.contains("Mia") && names.contains("Kitchen") && !names.contains("Ben"));
}

#[test]
fn an_unknown_application_is_not_tried_again() {
    let mut stage = Stage::new("http://127.0.0.1:1", None);
    let _fake = Fake::start(stage.folder.path());
    let values = json!({"application_id": "999999999999999999"});
    let values = values.as_object().unwrap().clone();
    stage.provider.handle(ToProvider::Options { values });
    stage.button("connect");
    stage.status(UNKNOWN);
    let values = json!({"application_id": "no number"})
        .as_object()
        .unwrap()
        .clone();
    stage.provider.handle(ToProvider::Options { values });
    stage.status("Enter an Application ID first");
    stage.provider.stop();
}

#[test]
fn a_page_learns_who_is_there_but_no_ids_and_no_secrets() {
    let mut stage = Stage::new("http://127.0.0.1:1", Some(("one", 604_800)));
    let fake = Fake::start(stage.folder.path());
    // The first question connects, and waits until everything is known.
    stage.ask("state", Value::Null);
    let state = stage.answer().unwrap();
    let person = |name: &str, is_me: bool, muted: bool| json!({"name": name, "is_me": is_me, "muted": muted, "deafened": false, "speaks": null});
    let people = [person("Me", true, false), person("Mia", false, true)];
    let expected = json!({
        "connected": true, "problem": null, "muted": false, "deafened": false,
        "channel": {"id": "70", "name": "Kitchen", "people": people},
    });
    assert_eq!(state, expected);
    for (name, with, command, arguments) in [
        (
            "mute",
            json!(true),
            "SET_VOICE_SETTINGS",
            json!({"mute": true}),
        ),
        (
            "deafen",
            json!(false),
            "SET_VOICE_SETTINGS",
            json!({"deaf": false}),
        ),
        (
            "leave",
            Value::Null,
            "SELECT_VOICE_CHANNEL",
            json!({"channel_id": null}),
        ),
        (
            "join",
            json!({"id": "71", "move": true}),
            "SELECT_VOICE_CHANNEL",
            json!({"channel_id": "71", "timeout": 10, "force": true}),
        ),
    ] {
        stage.ask(name, with);
        assert_eq!(fake.next(command), arguments);
        let answer = stage.answer();
        // The made-up Discord refuses everything without `force`.
        assert_eq!(answer.is_ok(), name != "leave", "{name}");
    }
    stage.ask("join", json!("71"));
    assert!(stage.answer().unwrap_err().contains("move: true"));
    stage.ask("join", json!("70"));
    assert_eq!(stage.answer(), Ok(Value::Null), "already there");
    for (name, with) in [
        ("mute", Value::Null),
        ("deafen", json!("yes")),
        ("join", json!("../1")),
        ("join", json!(71)),
        ("connect", Value::Null),
        ("sign-out", Value::Null),
    ] {
        stage.ask(name, with);
        assert!(stage.answer().is_err(), "{name}");
    }
    stage.provider.stop();
    for secret in ["access-", "refresh-", APP] {
        assert!(!stage.said.contains(secret), "{secret}");
    }
}

#[test]
fn listeners_hear_who_speaks_and_when_it_ends() {
    let mut stage = Stage::new("http://127.0.0.1:1", Some(("one", 604_800)));
    let fake = Fake::start(stage.folder.path());
    stage.provider.handle(ToProvider::Listened { is_on: true });
    let speaks = |state: &Value| state["channel"]["people"][1]["speaks"].clone();
    stage.tells(|state| speaks(state) == false);
    fake.event("SPEAKING_START", json!({"user_id": "2"}));
    stage.tells(|state| speaks(state) == true);
    fake.event("VOICE_SETTINGS_UPDATE", voice(true, false));
    stage.tells(|state| state["muted"] == true);
    fake.end();
    stage.tells(|state| state["connected"] == false && state["problem"] == AWAY);
    // It connects again by itself while somebody listens.
    stage.tells(|state| state["connected"] == true);
    stage.provider.handle(ToProvider::Listened { is_on: false });
    let end = |request: &Value| request["cmd"] == "UNSUBSCRIBE";
    while !end(&fake.requests.recv_timeout(SOON).unwrap()) {}
    stage.provider.stop();
}

#[test]
fn a_page_is_told_what_is_missing() {
    let mut stage = Stage::new("http://127.0.0.1:1", None);
    let fake = Fake::start(stage.folder.path());
    stage.ask("state", Value::Null);
    let state = stage.answer().unwrap();
    assert_eq!(
        (&state["connected"], &state["channel"]),
        (&json!(false), &Value::Null)
    );
    assert!(
        state["problem"]
            .as_str()
            .unwrap()
            .starts_with("Press Connect")
    );
    stage.ask("mute", json!(true));
    assert!(stage.answer().is_err());
    stage.provider.stop();
    assert!(fake.requests.try_recv().is_err(), "a page cannot sign in");
}

#[test]
fn questions_end_with_the_connection() {
    // Discord does not run at all.
    let mut stage = Stage::new("http://127.0.0.1:1", Some(("one", 604_800)));
    stage.ask("mute", json!(true));
    assert_eq!(stage.answer(), Err(AWAY.into()));
    stage.ask("state", Value::Null);
    assert_eq!(stage.answer().unwrap()["problem"], AWAY);
    stage.provider.stop();
}

const OLD: [&str; 3] = ["rpc", "rpc.voice.read", "rpc.voice.write"];
const SCREEN: &str = "SCREENSHARE_STATE_UPDATE";
const VIDEO: &str = "VIDEO_STATE_UPDATE";
const OFF: &str = "Turn on in the settings of Discord";

fn granted(name: &str, more: &[&str]) -> Value {
    let mut answer = fresh(name);
    answer["scope"] = json!([&OLD, more].concat().join(" "));
    answer
}

impl Fake {
    /// Until this event was asked for, or no longer.
    fn subscribes(&self, command: &str, event: &str) {
        loop {
            let request = self.requests.recv_timeout(SOON).expect(event);
            if request["cmd"] == command && request["evt"] == event {
                return;
            }
        }
    }
}

impl Stage {
    /// Until the item reads so, on one line or on two.
    fn says(&mut self, item: &str, wanted: &str) {
        self.until(wanted, |message| match message {
            FromProvider::Draw { item: id, drawing } if id == item => {
                texts(&drawing).join(" ").contains(wanted).then_some(())
            }
            _ => None,
        });
    }
}

#[test]
fn an_old_sign_in_gets_the_screen_share_only_after_the_switch_and_connect() {
    let (server, forms) = token_server(vec![(200, granted("two", &MORE_SCOPES))]);
    let mut stage = Stage::new(&server, Some(("one", 604_800)));
    let fake = Fake::start(stage.folder.path());
    stage.show("screen", Value::Null);
    stage.show("camera", Value::Null);
    stage.says("camera", OFF);
    stage.press("screen");
    assert!(stage.fails().starts_with("Turn on"));

    stage.sharing(true);
    stage.status("Connected. Press Connect for screen share and camera.");
    stage.press("screen");
    assert!(stage.fails().starts_with("Turn on"));
    // Nothing has been asked for by itself.
    let is_new = |request: &Value| request["cmd"] == "AUTHORIZE" || Fake::is_more(request);
    assert!(!fake.requests.try_iter().any(|request| is_new(&request)));

    stage.button("connect");
    let asked = fake.next("AUTHORIZE");
    assert_eq!(asked["scopes"], json!([&OLD[..], &MORE_SCOPES].concat()));
    assert_eq!(fake.next("AUTHENTICATE")["access_token"], "access-two");
    fake.subscribes("SUBSCRIBE", SCREEN);
    fake.subscribes("SUBSCRIBE", VIDEO);
    stage.status("Connected");
    stage.says("screen", "State unknown");
    assert!(
        stage.file().unwrap()["scopes"]
            .to_string()
            .contains("rpc.video.write")
    );
    // The old one was not ended, because that could end the new one too.
    assert_eq!(forms.lock().unwrap().len(), 1);

    // A press works without a known state, and changes nothing on the picture by itself.
    stage.press("screen");
    assert_eq!(fake.next("TOGGLE_SCREENSHARE"), json!({}));
    fake.event(VIDEO, json!({"active": false}));
    stage.says("camera", "Off");
    let window = json!({"active": true, "pid": 5, "application": {"name": "Private notes"}});
    fake.event(SCREEN, window);
    stage.says("screen", "On");
    fake.event(
        SCREEN,
        json!({"active": false, "pid": null, "application": null}),
    );
    stage.says("screen", "Off");
    fake.event(SCREEN, json!({}));
    stage.says("screen", "State unknown");
    stage.press("camera");
    assert_eq!(fake.next("TOGGLE_VIDEO"), json!({}));

    // The call ends.
    fake.event(VIDEO, json!({"active": true}));
    stage.says("camera", "On");
    fake.event("VOICE_CHANNEL_SELECT", json!({"channel_id": null}));
    stage.says("camera", "No call");
    stage.press("camera");
    assert_eq!(stage.fails(), "You are in no voice channel");

    stage.sharing(false);
    fake.subscribes("UNSUBSCRIBE", VIDEO);
    stage.says("screen", OFF);
    stage.provider.stop();
    assert!(!stage.said.contains("Private notes"));
}

#[test]
fn a_refused_screen_share_keeps_the_old_sign_in() {
    let refused = json!({"error": "invalid_scope"});
    let old_is_missing = json!({
        "access_token": "access-less", "refresh_token": "r", "scope": "rpc.video.write",
    });
    // At first in Discord itself, then at its server, then with a token that is worth less.
    for answer in [None, Some((400, refused)), Some((200, old_is_missing))] {
        let is_in_window = answer.is_none();
        let (server, _) = token_server(answer.into_iter().collect());
        let mut stage = Stage::new(&server, Some(("one", 604_800)));
        let fake = Fake::start(stage.folder.path());
        if is_in_window {
            fake.fail("AUTHORIZE", 5000);
        }
        stage.show("mute", Value::Null);
        stage.reads("mute", "On");
        stage.sharing(true);
        stage.button("connect");
        fake.next("AUTHORIZE");
        assert_eq!(fake.next("AUTHENTICATE")["access_token"], "access-one");
        stage.status(LESS);
        stage.waits_for("mute", "On");
        stage.press("mute");
        stage.reads("mute", "Muted");
        assert_eq!(stage.file().unwrap()["refresh"], "refresh-one");
        stage.provider.stop();
    }
}

#[test]
fn a_part_of_the_permissions_is_enough_for_that_part() {
    let camera = granted("one", &["rpc.video.write"]);
    let (server, _) = token_server(vec![(200, camera)]);
    let mut stage = Stage::new(&server, None);
    let fake = Fake::start(stage.folder.path());
    stage.sharing(true);
    stage.show("camera", Value::Null);
    stage.button("connect");
    stage.status(LESS);
    stage.show("screen", Value::Null);
    stage.says("screen", OFF);
    stage.waits_for("camera", "State unknown");
    stage.press("camera");
    fake.next("TOGGLE_VIDEO");
    stage.provider.stop();
}

#[test]
fn errors_of_the_screen_share_do_not_disturb_the_rest() {
    let (server, _) = token_server(vec![(200, fresh("one"))]);
    let mut stage = Stage::new(&server, None);
    let fake = Fake::start(stage.folder.path());
    fake.fail("SUBSCRIBE", 4004);
    stage.sharing(true);
    stage.show("screen", Value::Null);
    stage.button("connect");
    stage.says("screen", "State unknown");
    stage.show("mute", Value::Null);
    stage.reads("mute", "On");
    stage.show("camera", Value::Null);
    for (code, wanted) in [
        (4002, "This version of Discord"),
        (4006, "Discord does not allow"),
        (1000, "Discord refused this (1000)"),
    ] {
        fake.fail("TOGGLE_VIDEO", code);
        fake.fail("TOGGLE_SCREENSHARE", code);
        for item in ["camera", "screen"] {
            stage.press(item);
            assert!(stage.fails().starts_with(wanted));
        }
    }
    stage.press("mute");
    stage.reads("mute", "Muted");
    stage.provider.stop();
}

#[test]
fn a_new_token_of_a_refresh_keeps_its_scopes() {
    let (server, _) = token_server(vec![(200, fresh("two"))]);
    let mut stage = Stage::new(&server, Some(("one", 60)));
    let file = stage.folder.path().join("discord.json");
    let mut saved = stage.file().unwrap();
    saved["scopes"] = json!([&OLD[..], &MORE_SCOPES].concat());
    std::fs::write(&file, saved.to_string()).unwrap();
    // The first one has read the file already.
    stage.provider.stop();
    let (outbox, inbox) = channel();
    let places = Places {
        folders: vec![place(stage.folder.path())],
        server,
        state: stage.folder.path().into(),
    };
    stage.provider = crate::start_with(outbox, places);
    stage.inbox = inbox;
    let fake = Fake::start(stage.folder.path());
    stage.sharing(true);
    stage.show("screen", Value::Null);
    assert_eq!(fake.next("AUTHENTICATE")["access_token"], "access-two");
    fake.subscribes("SUBSCRIBE", SCREEN);
    stage.says("screen", "State unknown");
    stage.provider.stop();
}
