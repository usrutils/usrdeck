// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::sync::mpsc::channel;

use usrdeck_core::ipc::Outcome;
use usrdeck_core::provider::FromProvider;

use super::*;
use crate::openxlr::tests::Paper;

/// No item is on the deck, and OpenXLR has not said anything yet.
struct Stage {
    engine: Engine,
    paper: Paper,
    inbox: Receiver<(String, FromProvider)>,
    now: Instant,
}

impl Stage {
    fn new() -> Self {
        let (outbox, inbox) = channel();
        let (own, _) = channel();
        let mut engine = Engine::new(Out::new(NAME, outbox), own, Lists::empty());
        let paper = Paper::default();
        engine.link = Some(Link::over(Box::new(paper.clone())));
        Self {
            engine,
            paper,
            inbox,
            now: Instant::now(),
        }
    }

    fn ready() -> Self {
        let mut stage = Self::new();
        stage.hears(&state::tests::example());
        stage
    }

    fn hears(&mut self, message: &Value) {
        let state = Box::new(State::read(message));
        self.engine.hear(News::State(state), self.now);
    }

    fn ask(&mut self, id: u64, name: &str, with: Value) {
        let ask = ToProvider::Ask {
            id,
            from: "a".into(),
            from_name: "A".into(),
            name: name.into(),
            with,
        };
        self.engine.host(ask, self.now);
    }

    /// Lines to OpenXLR, without their numbers.
    fn sent(&self) -> Vec<Value> {
        let sent = std::mem::take(&mut *self.paper.0.lock().unwrap());
        let lines = sent.split(|byte| *byte == b'\n');
        let lines = lines.filter(|line| !line.is_empty()).map(|line| {
            let mut command: Value = serde_json::from_slice(line).unwrap();
            command.as_object_mut().unwrap().remove("requestId");
            command
        });
        lines.collect()
    }

    fn answers(&self) -> Vec<(u64, Result<Value, String>)> {
        let answer = |(_, message)| match message {
            FromProvider::Answer { id, result } => Some(match result {
                Outcome::Ok(value) => (id, Ok(value)),
                Outcome::Error(error) => (id, Err(error)),
            }),
            _ => None,
        };
        self.inbox.try_iter().filter_map(answer).collect()
    }

    fn events(&self) -> Vec<Value> {
        let event = |(_, message)| match message {
            FromProvider::Emit { name, with } if name == "change" => Some(with),
            _ => None,
        };
        self.inbox.try_iter().filter_map(event).collect()
    }
}

#[test]
fn the_state_is_told_once_it_is_known() {
    let mut stage = Stage::new();
    stage.ask(1, "state", Value::Null);
    assert!(stage.answers().is_empty());
    stage.hears(&state::tests::example());
    let (id, state) = stage.answers().remove(0);
    let state = state.unwrap();
    assert_eq!(id, 1);
    let music = json!({
        "id": "music", "name": "Music", "volume": 0.6,
        "mixes": {"monitor": 0.7, "stream": 1.0}, "muted_in": ["stream"],
    });
    assert_eq!(state["channels"][0], music);
    assert_eq!(state["mixes"][0]["is_heard"], true);
    assert_eq!(state["mixes"][1]["muted"], true);
    assert_eq!(
        state["output"]["devices"][0],
        json!({"id": "sink.a", "name": "Interface", "is_on": true})
    );
    assert_eq!(state["clips"][0]["is_ready"], true);
}

#[test]
fn a_change_is_answered_when_openxlr_has_done_all_of_it() {
    let mut stage = Stage::ready();
    let with = json!({"id": "music", "volume": 0.5, "muted": true});
    stage.ask(1, "set_channel", with);
    let mute =
        json!({"cmd": "setChannelMuted", "channel": "music", "mix": "monitor", "value": true});
    let volume = json!({"cmd": "setChannelVolume", "channel": "music", "value": 0.5});
    assert_eq!(stage.sent(), [volume, mute]);
    stage.engine.hear(News::Result(1, None), stage.now);
    assert!(stage.answers().is_empty());
    stage.engine.hear(News::Result(2, None), stage.now);
    assert_eq!(stage.answers(), [(1, Ok(Value::Null))]);

    stage.ask(2, "set_mix", json!({"id": "stream", "muted": false}));
    let refused = News::Result(3, Some("It is locked.".into()));
    stage.engine.hear(refused, stage.now);
    assert_eq!(stage.answers(), [(2, Err("It is locked.".into()))]);
}

#[test]
fn each_change_becomes_its_command() {
    let mut stage = Stage::ready();
    for (name, with, expected) in [
        (
            "set_channel",
            json!({"id": "music", "mix": "stream", "volume": 1}),
            json!({"cmd": "setLevel", "channel": "music", "mix": "stream", "value": 1.0}),
        ),
        (
            "set_mix",
            json!({"id": "stream", "volume": 0.2}),
            json!({"cmd": "setMixVolume", "mix": "stream", "value": 0.2}),
        ),
        (
            "set_output",
            json!({"devices": ["sink.b"]}),
            json!({"cmd": "setMonitorOutput", "device": "sink.b"}),
        ),
        (
            "set_output",
            json!({"devices": ["sink.b", "sink.a", "sink.b"]}),
            json!({"cmd": "setMonitorOutputs", "devices": ["sink.b", "sink.a"]}),
        ),
        (
            "set_output",
            json!({"volume": 0.3}),
            json!({"cmd": "setOutputVolume", "value": 0.3}),
        ),
        (
            "play_clip",
            json!("horn"),
            json!({"cmd": "playClip", "clip": "horn"}),
        ),
        (
            "release_clip",
            json!("horn"),
            json!({"cmd": "releaseClip", "clip": "horn"}),
        ),
        ("stop_clips", Value::Null, json!({"cmd": "stopClips"})),
    ] {
        stage.ask(1, name, with);
        assert_eq!(stage.sent(), [expected]);
    }
    // Twice the same is not back again, although OpenXLR has only a switch for it.
    stage.ask(1, "set_output", json!({"muted": true}));
    stage.ask(2, "set_output", json!({"muted": true}));
    assert_eq!(stage.sent(), [json!({"cmd": "toggleMonitorMuted"})]);
}

#[test]
fn nothing_wrong_gets_to_openxlr() {
    let mut stage = Stage::ready();
    let wrong = [
        ("set_channel", json!({"id": "nobody", "volume": 0.5})),
        ("set_channel", json!({"id": "music"})),
        ("set_channel", json!({"id": "music", "volume": 2})),
        (
            "set_channel",
            json!({"id": "music", "volume": 0.5, "muted": "x"}),
        ),
        (
            "set_channel",
            json!({"id": "music", "mix": "x", "muted": true}),
        ),
        ("set_mix", json!("stream")),
        ("set_output", json!({"devices": []})),
        ("set_output", json!({"devices": ["mic"]})),
        ("set_output", Value::Null),
        ("play_clip", json!({"id": "horn"})),
        ("quit", Value::Null),
    ];
    let count = wrong.len();
    for (name, with) in wrong {
        stage.ask(1, name, with);
    }
    let answers = stage.answers();
    assert!(answers.len() == count && answers.iter().all(|(_, answer)| answer.is_err()));
    assert!(stage.sent().is_empty());
}

#[test]
fn levels_come_only_while_somebody_asks() {
    let mut stage = Stage::ready();
    stage.ask(1, "levels", Value::Null);
    assert!(stage.answers().is_empty());
    let levels: Levels = [("ch:music".into(), (0.5, 0.25))].into();
    stage.engine.hear(News::Levels(levels), stage.now);
    let expected = json!({"channels": {"music": [0.5, 0.25]}, "mixes": {}});
    assert_eq!(stage.answers(), [(1, Ok(expected))]);
    assert_eq!(stage.engine.next(), Some(stage.now + LISTENS));

    stage.ask(2, "levels", Value::Null);
    stage.engine.wake(stage.now + LISTENS);
    assert!(stage.answers()[0].1.is_err());
    assert!(stage.engine.levels.is_empty());
    assert_eq!(stage.engine.next(), Some(stage.now + LINGER));
}

#[test]
fn a_question_does_not_keep_the_program() {
    let mut stage = Stage::ready();
    stage.ask(1, "state", Value::Null);
    stage.engine.wake(stage.now + LINGER);
    assert!(stage.engine.link.is_none());
    assert_eq!(stage.engine.next(), None);
}

#[test]
fn everybody_gets_an_answer_when_openxlr_ends() {
    let mut stage = Stage::new();
    stage.ask(1, "state", Value::Null);
    stage.ask(2, "stop_clips", Value::Null);
    stage.engine.hear(News::Closed(None), stage.now);
    let away = || Err(AWAY.to_owned());
    assert_eq!(stage.answers(), [(1, Ok(Value::Null)), (2, away())]);
    // It is not started again for every question.
    stage.ask(3, "levels", Value::Null);
    assert_eq!(stage.answers(), [(3, away())]);
    assert_eq!(stage.engine.next(), None);

    let mut stage = Stage::ready();
    stage.ask(1, "stop_clips", Value::Null);
    stage.ask(2, "levels", Value::Null);
    stage.engine.hear(News::Closed(None), stage.now);
    assert_eq!(stage.answers(), [(1, away()), (2, away())]);
}

#[test]
fn listeners_hear_each_change_once() {
    let mut stage = Stage::ready();
    assert!(stage.events().is_empty());
    let listened = |is_on| ToProvider::Listened { is_on };
    stage.engine.host(listened(true), stage.now);
    assert_eq!(stage.events().len(), 1);
    assert_eq!(stage.engine.next(), None, "it stays connected");
    let mut example = state::tests::example();
    stage.hears(&example);
    assert!(stage.events().is_empty());
    example["mixer"]["mixes"][0]["volume"] = json!(0.1);
    stage.hears(&example);
    assert_eq!(stage.events()[0]["mixes"][0]["volume"], 0.1);
    stage.engine.hear(News::Closed(None), stage.now);
    assert_eq!(stage.events(), [Value::Null]);
    assert_eq!(stage.engine.next(), Some(stage.now + AGAIN[0]));
    stage.engine.host(listened(false), stage.now);
    assert_eq!(stage.engine.next(), None);
}

#[test]
fn everything_that_is_offered_is_known() {
    let state = State::read(&state::tests::example());
    for (name, note) in APIS {
        assert!(!note.is_empty());
        let error = commands(&state, name, &Value::Null)
            .err()
            .unwrap_or_default();
        let is_own = matches!(*name, "state" | "levels" | "change" | "sounds");
        assert_eq!(error.contains("does not offer"), is_own, "{name}");
    }
}

#[test]
fn clips_are_sounds_of_a_soundboard() {
    let mut stage = Stage::ready();
    stage.ask(1, "sounds", Value::Null);
    let (_, sounds) = stage.answers().remove(0);
    let sounds: Vec<usrdeck_core::soundboard::SoundInfo> =
        serde_json::from_value(sounds.unwrap()).unwrap();
    assert_eq!(sounds[0].id, "horn");
    stage.ask(2, "play_sound", json!({"id": "horn", "volume": 1.0}));
    stage.ask(3, "release_sound", json!({"id": "horn"}));
    let sent = stage.sent();
    assert_eq!(sent[0], json!({"cmd": "playClip", "clip": "horn"}));
    assert_eq!(sent[1], json!({"cmd": "releaseClip", "clip": "horn"}));

    stage.engine.listened(true, stage.now);
    let told = |stage: &Stage| -> Vec<(String, Value)> {
        let event = |(_, message)| match message {
            FromProvider::Emit { name, with } if name != "change" => Some((name, with)),
            _ => None,
        };
        stage.inbox.try_iter().filter_map(event).collect()
    };
    assert_eq!(told(&stage), [("sounds_changed".into(), Value::Null)]);
    let mut state = state::tests::example();
    let plays = &mut state["mixer"]["soundboard"]["clips"][0]["playing"];
    let is_playing = plays != &json!(true);
    *plays = json!(is_playing);
    stage.hears(&state);
    let event = json!({"id": "horn", "is_playing": is_playing});
    assert_eq!(told(&stage), [("sound_state".into(), event)]);
}
