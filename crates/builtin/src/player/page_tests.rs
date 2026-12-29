// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::sync::mpsc::channel;

use usrdeck_core::ipc::Outcome;
use usrdeck_core::provider::FromProvider;

use super::*;
use crate::player::bus::{Change, Track};
use crate::player::state::Status;

/// No item is on the deck.
struct Stage {
    engine: Engine,
    orders: async_channel::Receiver<(String, Order)>,
    inbox: Receiver<(String, FromProvider)>,
    now: Instant,
}

fn song(title: &str, art: &str) -> News {
    let track = Track {
        id: "/t".into(),
        title: title.into(),
        length: 200_000_000,
        art: art.into(),
        ..Track::default()
    };
    let change = Change {
        status: Some(Status::Plays),
        volume: Some(0.4),
        track: Some(track),
        ..Change::default()
    };
    News::Changed("spotify".into(), change)
}

impl Stage {
    fn new() -> Self {
        let (outbox, inbox) = channel();
        let (own, _) = channel();
        let mut engine = Engine::new(&SPOTIFY, Out::new("spotify", outbox), own, Known::default());
        let (bus, orders) = Bus::fake();
        engine.bus = Some(bus);
        Self {
            engine,
            orders,
            inbox,
            now: Instant::now(),
        }
    }

    fn playing() -> Self {
        let mut stage = Self::new();
        stage.engine.hear(song("One", ""), stage.now);
        stage.engine.hear(News::Ready, stage.now);
        stage
    }

    fn ask(&mut self, name: &str, with: Value) -> Option<Result<Value, String>> {
        let ask = ToProvider::Ask {
            id: 7,
            from: "a".into(),
            from_name: "A".into(),
            name: name.into(),
            with,
        };
        self.engine.host(ask, self.now);
        self.answer()
    }

    fn answer(&self) -> Option<Result<Value, String>> {
        self.inbox
            .try_iter()
            .find_map(|(_, message)| match message {
                FromProvider::Answer { id: 7, result } => Some(match result {
                    Outcome::Ok(value) => Ok(value),
                    Outcome::Error(error) => Err(error),
                }),
                _ => None,
            })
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
fn an_early_question_waits_for_the_players() {
    let mut stage = Stage::new();
    assert_eq!(stage.ask("state", Value::Null), None);
    stage.engine.hear(song("One", ""), stage.now);
    assert_eq!(stage.answer(), None);
    stage.engine.hear(News::Ready, stage.now);
    let state = stage.answer().unwrap().unwrap();
    assert_eq!(
        (&state["title"], &state["is_playing"]),
        (&json!("One"), &json!(true))
    );
    assert_eq!(
        (&state["length"], &state["repeat"]),
        (&json!(200.0), &json!("off"))
    );

    let mut stage = Stage::new();
    assert_eq!(stage.ask("state", Value::Null), None);
    stage.engine.hear(News::Ready, stage.now);
    assert_eq!(stage.answer(), Some(Ok(Value::Null)));
    let refused = Err("Spotify is not running".into());
    assert_eq!(stage.ask("toggle", Value::Null), Some(refused));
    assert!(stage.orders.is_empty(), "a page does not start it");
}

#[test]
fn a_question_does_not_keep_the_connection() {
    let mut stage = Stage::playing();
    stage.ask("state", Value::Null);
    let end = stage.now + LINGER;
    assert!(stage.engine.next().unwrap() <= end);
    stage.engine.wake(end);
    assert!(stage.engine.bus.is_none());
    assert_eq!(stage.engine.next(), None);
}

#[test]
fn pages_give_orders() {
    let mut stage = Stage::playing();
    for (name, with, expected) in [
        ("play", Value::Null, Order::Play),
        ("pause", Value::Null, Order::Pause),
        ("toggle", Value::Null, Order::PlayPause),
        ("next", Value::Null, Order::Next),
        ("previous", Value::Null, Order::Previous),
        ("shuffle", json!(true), Order::Shuffle(true)),
        ("repeat", json!("one"), Order::Repeat(Repeat::One)),
        ("volume", json!(0.5), Order::Volume(0.5)),
        (
            "seek",
            json!(999),
            Order::Seek {
                track: "/t".into(),
                to: 200_000_000,
                by: 200_000_000,
            },
        ),
    ] {
        assert_eq!(stage.ask(name, with), Some(Ok(Value::Null)), "{name}");
        assert_eq!(
            stage.orders.try_recv().unwrap(),
            ("spotify".into(), expected)
        );
    }
    for (name, with) in [
        ("volume", json!(1.1)),
        ("volume", json!("loud")),
        ("repeat", json!("twice")),
        ("shuffle", Value::Null),
        ("seek", json!([1])),
        ("quit", Value::Null),
    ] {
        assert!(stage.ask(name, with).unwrap().is_err(), "{name}");
    }
    assert!(stage.orders.is_empty());
}

#[test]
fn everything_that_is_offered_is_answered() {
    for (name, note) in SPOTIFY_APIS.iter().chain(TIDAL_APIS) {
        assert!(!note.is_empty());
        let mut stage = Stage::playing();
        let with = match *name {
            "seek" | "volume" => json!(1),
            "shuffle" => json!(true),
            "repeat" => json!("all"),
            _ => Value::Null,
        };
        let answer = stage.ask(name, with).unwrap();
        assert_eq!(answer.is_ok(), !note.starts_with("Event"), "{name}");
    }
}

#[test]
fn other_players_are_not_told_about() {
    let mut stage = Stage::new();
    let News::Changed(_, change) = song("Secret", "") else {
        panic!("no change");
    };
    stage
        .engine
        .hear(News::Changed("vlc".into(), change), stage.now);
    stage.engine.hear(News::Ready, stage.now);
    assert_eq!(stage.ask("state", Value::Null), Some(Ok(Value::Null)));
    assert!(stage.ask("next", Value::Null).unwrap().is_err());
}

#[test]
fn a_cover_is_waited_for() {
    let mut stage = Stage::playing();
    let art = "https://example.com/one";
    stage.engine.covers.insert(art.into(), Cover::Loading);
    stage.engine.hear(song("One", art), stage.now);
    assert_eq!(stage.ask("cover", Value::Null), None);
    let file = std::env::temp_dir().join(format!("usrdeck-cover-{}", std::process::id()));
    std::fs::write(&file, b"\x89PNG\r\n\x1a\n").unwrap();
    let path = file.to_string_lossy().into_owned();
    stage
        .engine
        .covers
        .insert(art.into(), Cover::Ready(path, None));
    stage.engine.send_covers();
    std::fs::remove_file(&file).unwrap();
    let cover = stage.answer().unwrap().unwrap();
    assert_eq!(cover, "data:image/png;base64,iVBORw0KGgo=");
}

#[test]
fn listeners_hear_changes_but_not_the_time() {
    let mut stage = Stage::playing();
    stage.engine.hear(song("Two", ""), stage.now);
    assert!(stage.events().is_empty(), "nobody listens");
    stage
        .engine
        .host(ToProvider::Listened { is_on: true }, stage.now);
    stage.engine.hear(song("Two", ""), stage.now);
    assert_eq!(stage.events().len(), 1);
    let later = stage.now + Duration::from_secs(5);
    stage.engine.hear(song("Two", ""), later);
    assert!(stage.events().is_empty());
    let jump = News::Position("spotify".into(), 90_000_000);
    stage.engine.hear(jump, later);
    assert_eq!(stage.events()[0]["position"], 90.0);
    stage.engine.hear(News::Gone("spotify".into()), later);
    assert_eq!(stage.events(), [Value::Null]);

    stage
        .engine
        .host(ToProvider::Listened { is_on: false }, later);
    assert!(stage.engine.bus.is_none());
}

#[test]
fn a_page_talks_to_the_service_it_named() {
    let (outbox, inbox) = channel();
    let (own, _) = channel();
    let mut engine = Engine::new(&TIDAL, Out::new("tidal", outbox), own, Known::default());
    let (bus, orders) = Bus::fake();
    engine.bus = Some(bus);
    let now = Instant::now();
    engine.hear(song("One", ""), now);
    engine.hear(News::Ready, now);
    engine.asked(1, "next".into(), Value::Null, now);
    assert!(orders.try_recv().is_err());
    let told = |inbox: &Receiver<(String, FromProvider)>| format!("{:?}", inbox.try_iter().last());
    assert!(told(&inbox).contains("Tidal is not running"));
    let News::Changed(_, change) = song("Two", "") else {
        unreachable!();
    };
    engine.hear(News::Changed("tidal-hifi".into(), change), now);
    engine.asked(2, "next".into(), Value::Null, now);
    assert_eq!(orders.try_recv(), Ok(("tidal-hifi".into(), Order::Next)));
}
