// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::sync::Arc;

use super::*;
use usrdeck_core::api::Topic;
use usrdeck_core::draw::Drawing;
use usrdeck_core::ipc::Outcome;

struct Stage {
    engine: Engine,
    out: Receiver<(String, FromProvider)>,
    inbox: Receiver<Event<Own>>,
}

fn nothing(_: &str) -> Known {
    Known::default()
}

/// Plays without a sound, and never ends by itself.
fn silent(_: Play, gain: f32, _: Done) -> Playing {
    let control = Arc::new(sound::Control::default());
    control.set_gain(gain);
    Playing(control)
}

impl Stage {
    fn new() -> Self {
        let (outbox, out) = channel();
        let (own, inbox) = channel();
        let engine = Engine::new(Out::new(PROVIDER, outbox), own, nothing, silent);
        Self { engine, out, inbox }
    }

    fn does(&mut self, message: ToProvider) -> Vec<FromProvider> {
        self.engine.host(message, Instant::now());
        self.out.try_iter().map(|(_, message)| message).collect()
    }

    fn show(&mut self, id: &str, action: &str, settings: Value) -> Vec<FromProvider> {
        self.does(ToProvider::Show {
            item: id.into(),
            action: format!("soundboard/{action}"),
            settings,
            place: Place::Key,
            position: 0,
            width: 120,
            height: 120,
            look: Look::default(),
        })
    }

    fn press(&mut self, id: &str) -> Vec<FromProvider> {
        self.does(ToProvider::KeyDown { item: id.into() })
    }

    /// Those that nobody has stopped.
    fn plays(&self) -> Vec<&str> {
        let heard = self.engine.heard.iter();
        let heard = heard.filter(|heard| !heard.playing.0.is_stopped());
        heard.map(|heard| heard.item.as_str()).collect()
    }
}

fn texts(messages: &[FromProvider]) -> String {
    let mut drawn = messages.iter().filter_map(|message| match message {
        FromProvider::Draw { drawing, .. } => Some(words(drawing)),
        _ => None,
    });
    drawn.next_back().unwrap_or_default()
}

fn words(drawing: &Drawing) -> String {
    let shapes = drawing.shapes.iter().filter_map(|shape| match shape {
        usrdeck_core::draw::Shape::Text { text, .. } => Some(text.as_str()),
        _ => None,
    });
    shapes.collect::<Vec<_>>().join(" ")
}

fn asks(messages: &[FromProvider]) -> Vec<(u64, String, Value)> {
    let calls = messages.iter().filter_map(|message| match message {
        FromProvider::Call { id, call, .. } => Some((*id, call)),
        _ => None,
    });
    let asks = calls.filter(|(_, call)| call["call"] == "ask");
    let ask = |(id, call): (u64, &Value)| {
        let name = call["with"]["name"].as_str().unwrap().to_owned();
        (id, name, call["with"]["with"].clone())
    };
    asks.map(ask).collect()
}

#[test]
fn a_press_does_what_is_set() {
    let mut stage = Stage::new();
    for (id, press) in [
        ("a", "again"),
        ("b", "stop"),
        ("c", "on-top"),
        ("d", "hold"),
    ] {
        stage.show(id, "play", json!({"file": "/x/y.ogg", "press": press}));
        stage.press(id);
        stage.does(ToProvider::KeyUp { item: id.into() });
    }
    assert_eq!(stage.plays(), ["a", "b", "c"]);
    for id in ["a", "b", "c"] {
        stage.press(id);
    }
    assert_eq!(stage.plays(), ["c", "a", "c"]);
    stage.show("stop", "stop", Value::Null);
    stage.press("stop");
    assert!(stage.plays().is_empty());
}

#[test]
fn a_group_is_silenced_and_can_be_stopped() {
    let mut stage = Stage::new();
    let settings = |group: &str| json!({"file": "/a.ogg", "group": group, "silences": "group"});
    for (id, group) in [("a", "music"), ("b", "music"), ("c", "jokes"), ("d", "")] {
        stage.show(id, "play", settings(group));
        stage.press(id);
    }
    assert_eq!(stage.plays(), ["b", "c", "d"]);
    stage.show("stop", "stop", json!({"group": "jokes"}));
    stage.press("stop");
    assert_eq!(stage.plays(), ["b", "d"]);
}

#[test]
fn a_sound_goes_on_on_another_page_until_its_item_is_deleted() {
    let mut stage = Stage::new();
    stage.show("a", "play", json!({"file": "/a.ogg"}));
    stage.press("a");
    stage.does(ToProvider::Hide { item: "a".into() });
    assert_eq!(stage.plays(), ["a"]);
    stage.does(ToProvider::Away {
        item: "a".into(),
        is_deleted: true,
    });
    assert!(stage.engine.heard.is_empty());
}

#[test]
fn a_missing_file_says_so() {
    let mut stage = Stage::new();
    assert_eq!(texts(&stage.show("a", "play", json!({}))), "No file");
    let shown = stage.show("a", "play", json!({"file": "/no/such/air_horn.ogg"}));
    assert_eq!(texts(&shown), "air horn");
    let Ok(Event::Own(checked)) = stage.inbox.recv_timeout(Duration::from_secs(5)) else {
        panic!("it was not looked for");
    };
    stage.engine.told(checked);
    let drawn: Vec<_> = stage.out.try_iter().map(|(_, message)| message).collect();
    assert_eq!(texts(&drawn), "File is gone");
}

#[test]
fn turning_changes_the_volume() {
    let mut stage = Stage::new();
    stage.show("a", "play", json!({"file": "/a.ogg"}));
    let turn = |id: &str| ToProvider::DialTurn {
        item: id.into(),
        dial: 0,
        steps: -4,
        pressed: false,
    };
    let sent = stage.does(turn("a"));
    let saved = sent.iter().find_map(|message| match message {
        FromProvider::Settings { settings, .. } => Some(settings["volume"].clone()),
        _ => None,
    });
    assert_eq!(saved, Some(json!(80.0)));
    stage.show("v", "volume", Value::Null);
    assert!(texts(&stage.does(turn("v"))).contains("80"));
    assert!((stage.engine.volume - 0.8).abs() < 1e-9);
}

#[test]
fn a_plugin_plays_its_own_sounds() {
    let mut stage = Stage::new();
    let settings = json!({"board": "clips", "sound_clips": "horn"});
    let shown = stage.show("a", "play", settings);
    assert_eq!(texts(&shown), "clips is not there");
    let boards = vec![Board {
        id: "clips".into(),
        name: "Clips".into(),
    }];
    let sent = stage.does(ToProvider::Soundboards { boards });
    let asked = asks(&sent);
    assert_eq!(asked[0].1, "sounds");
    let sounds = json!([{"id": "horn", "name": "Air horn", "seconds": 4.0}]);
    let sent = stage.does(ToProvider::Reply {
        id: asked[0].0,
        item: None,
        result: Outcome::Ok(sounds),
    });
    assert_eq!(texts(&sent), "Air horn");
    let options = sent.iter().find_map(|message| match message {
        FromProvider::Actions { actions } => Some(serde_json::to_string(&actions[0]).unwrap()),
        _ => None,
    });
    assert!(options.unwrap().contains("Air horn"));

    let asked = asks(&stage.press("a"));
    assert_eq!(asked[0].1, "play_sound");
    assert_eq!(asked[0].2, json!({"id": "horn", "volume": 1.0}));
    stage.does(ToProvider::Event {
        item: None,
        topic: Topic::Plugin("clips".into()),
        event: json!({"name": "sound_state", "with": {"id": "horn", "is_playing": true}}),
    });
    let state = stage.engine.others.sound("clips", "horn").unwrap();
    let later = Instant::now() + Duration::from_secs(2);
    let part = state.part_now(later).unwrap();
    assert!((0.5..0.6).contains(&part), "{part}");
    let failed = stage.does(ToProvider::Reply {
        id: asked[0].0,
        item: None,
        result: Outcome::Error("no".into()),
    });
    assert!(matches!(&failed[0], FromProvider::Failed { message, .. } if message == "no"));

    // It is gone again, and the choice stays.
    let sent = stage.does(ToProvider::Soundboards { boards: vec![] });
    assert_eq!(texts(&sent), "Clips is not there");
    assert!(matches!(stage.press("a")[0], FromProvider::Failed { .. }));
}

#[test]
fn sounds_of_a_plugin_can_be_searched() {
    let mut stage = Stage::new();
    let sent = stage.does(ToProvider::LookUp {
        id: 7,
        action: "soundboard/play".into(),
        key: "sound_clips".into(),
        text: "HORN jokes".into(),
        known: vec![],
    });
    let sounds = json!([
        {"id": "1", "name": "Air horn", "group": "Jokes"},
        {"id": "2", "name": "Horn"},
    ]);
    let sent = stage.does(ToProvider::Reply {
        id: asks(&sent)[0].0,
        item: None,
        result: Outcome::Ok(sounds),
    });
    let FromProvider::Found { id: 7, found } = &sent[0] else {
        panic!("{sent:?}");
    };
    assert_eq!(found.only().unwrap().label, "Air horn");
}
