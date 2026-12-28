// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Soundboards of plugins. The daemon passes on the questions and the events.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use usrdeck_core::action::Found;
use usrdeck_core::api::Topic;
use usrdeck_core::ipc::Outcome;
use usrdeck_core::provider::FromProvider;
use usrdeck_core::soundboard::{Board, CHANGED, STATE, SoundInfo, SoundState};

use super::actions::{Lists, option};
use crate::known::Known;
use crate::worker::Out;

/// Until the next question, when a plugin gave no answer.
const AGAIN: Duration = Duration::from_secs(10);
/// So many options are enough. Whoever wants another one types more.
const MOST_FOUND: usize = 100;

enum For {
    List(String),
    Volume(String),
    Item(String),
    /// Nobody waits for it.
    Nobody,
    LookUp {
        id: u64,
        text: String,
    },
}

pub struct State {
    pub info: SoundInfo,
    /// How much is over, and since when.
    part: Option<(f32, Instant)>,
}

impl State {
    /// Between the news of the plugin it goes on by itself, if the length is known.
    pub fn part_now(&self, now: Instant) -> Option<f32> {
        let (part, since) = self.part.filter(|_| self.info.is_playing)?;
        let Some(seconds) = self.info.seconds.filter(|seconds| *seconds > 0.0) else {
            return Some(part);
        };
        let passed = now.saturating_duration_since(since).as_secs_f64() / seconds;
        Some((part + passed as f32).min(1.0))
    }

    pub fn left_now(&self, now: Instant) -> Option<Duration> {
        let seconds = self.info.seconds?;
        let left = f64::from(1.0 - self.part_now(now)?) * seconds;
        Duration::try_from_secs_f64(left).ok()
    }
}

#[derive(Default)]
struct Other {
    /// None: it has not said it yet.
    sounds: Option<Vec<State>>,
    volume: Option<f64>,
    problem: Option<String>,
}

/// What an answer or an event changed.
#[derive(Default)]
pub struct News {
    /// A board and the ids and names of its sounds.
    pub names: Option<(String, Vec<(String, String)>)>,
    /// Pictures can be different.
    pub is_seen: bool,
}

pub struct Others {
    /// Those that something on the deck uses.
    used: HashMap<String, Other>,
    asked: HashMap<u64, For>,
    next: u64,
    pub retry: Option<Instant>,
    /// All that were there once.
    names: Known,
    load: fn(&str) -> Known,
}

impl Others {
    pub fn new(load: fn(&str) -> Known) -> Self {
        Self {
            used: HashMap::new(),
            asked: HashMap::new(),
            next: 0,
            retry: None,
            names: load("soundboards"),
            load,
        }
    }

    /// The names of its sounds from before.
    pub fn known(&self, board: &str) -> Known {
        (self.load)(&format!("soundboard-of-{board}"))
    }

    pub fn name(&self, board: &str) -> String {
        self.names.label(board).unwrap_or(board).into()
    }

    fn call(&mut self, out: &Out, call: Value, who: For) {
        self.next += 1;
        self.asked.insert(self.next, who);
        out.send(FromProvider::Call {
            id: self.next,
            item: None,
            call,
        });
    }

    fn ask(&mut self, out: &Out, board: &str, name: &str, with: Value, who: For) {
        let with = json!({"plugin": board, "name": name, "with": with});
        self.call(out, json!({"call": "ask", "with": with}), who);
    }

    fn ask_all(&mut self, out: &Out, board: &str) {
        self.ask(out, board, "sounds", Value::Null, For::List(board.into()));
        let who = For::Volume(board.into());
        self.ask(out, board, "sound_volume", Value::Null, who);
    }

    pub fn use_these(&mut self, out: &Out, wanted: Vec<String>, all: &[Board], now: Instant) {
        for board in all {
            self.names.add(&board.id, &board.name);
        }
        let topics =
            |list: &[String]| -> Vec<Topic> { list.iter().cloned().map(Topic::Plugin).collect() };
        let gone: Vec<String> = self.used.keys().cloned().collect();
        let gone: Vec<String> = gone.into_iter().filter(|id| !wanted.contains(id)).collect();
        if !gone.is_empty() {
            self.used.retain(|id, _| !gone.contains(id));
            let call = json!({"call": "unsubscribe", "with": {"topics": topics(&gone)}});
            self.call(out, call, For::Nobody);
        }
        let is_new = |id: &String| !self.used.contains_key(id);
        let new: Vec<String> = wanted.into_iter().filter(is_new).collect();
        if !new.is_empty() {
            let call = json!({"call": "subscribe", "with": {"topics": topics(&new)}});
            self.call(out, call, For::Nobody);
        }
        for board in new {
            self.ask_all(out, &board);
            self.used.insert(board, Other::default());
        }
        if self.used.is_empty() {
            self.retry = None;
        } else if self.used.values().any(|other| other.problem.is_some()) {
            self.retry.get_or_insert(now + AGAIN);
        }
    }

    pub fn ask_again(&mut self, out: &Out, _now: Instant) {
        self.retry = None;
        let wanting = self.used.iter();
        let wanting = wanting.filter(|(_, other)| other.problem.is_some());
        let wanting: Vec<String> = wanting.map(|(id, _)| id.clone()).collect();
        for board in wanting {
            self.ask_all(out, &board);
        }
    }

    pub fn problem(&self, board: &str, lists: &Lists) -> Option<String> {
        if board.is_empty() {
            return None;
        }
        if !lists.boards.iter().any(|one| one.id == board) {
            return Some(format!("{} is not there", lists.name(board)));
        }
        let problem = self.used.get(board)?.problem.as_ref()?;
        // Long sentences do not fit on a key.
        let is_short = problem.chars().count() <= 32;
        Some(match is_short {
            true => problem.clone(),
            false => format!("{} does not answer", lists.name(board)),
        })
    }

    pub fn is_told(&self, board: &str) -> bool {
        self.used
            .get(board)
            .is_some_and(|other| other.sounds.is_some())
    }

    pub fn sound(&self, board: &str, id: &str) -> Option<&State> {
        let sounds = self.used.get(board)?.sounds.as_ref()?;
        sounds.iter().find(|state| state.info.id == id)
    }

    pub fn volume(&self, board: &str) -> Option<f64> {
        self.used.get(board)?.volume
    }

    fn is_there(&self, board: &str) -> Result<(), String> {
        let name = self.name(board);
        match self.used.get(board) {
            None => Err(format!("{name} is not there")),
            Some(Other {
                problem: Some(problem),
                ..
            }) => Err(problem.clone()),
            Some(_) => Ok(()),
        }
    }

    pub fn play(
        &mut self,
        out: &Out,
        item: &str,
        board: &str,
        sound: &str,
        volume: f64,
    ) -> Result<(), String> {
        self.is_there(board)?;
        if sound.is_empty() {
            return Err("No sound is set".into());
        }
        let with = json!({"id": sound, "volume": volume});
        self.ask(out, board, "play_sound", with, For::Item(item.into()));
        Ok(())
    }

    pub fn release(&mut self, out: &Out, item: &str, board: &str, sound: &str) {
        if self.is_there(board).is_ok() && !sound.is_empty() {
            let who = For::Item(item.into());
            self.ask(out, board, "release_sound", json!({"id": sound}), who);
        }
    }

    pub fn stop_all(&mut self, out: &Out, item: &str, board: &str) -> Result<(), String> {
        self.is_there(board)?;
        let who = For::Item(item.into());
        self.ask(out, board, "stop_sounds", Value::Null, who);
        Ok(())
    }

    pub fn change_volume(
        &mut self,
        out: &Out,
        item: &str,
        board: &str,
        by: f64,
    ) -> Result<(), String> {
        self.is_there(board)?;
        let other = self.used.get_mut(board);
        let volume = other.and_then(|other| other.volume.as_mut());
        let volume = volume.ok_or("Its volume cannot be changed")?;
        *volume = (*volume + by).clamp(0.0, 1.0);
        let volume = json!(*volume);
        self.ask(out, board, "sound_volume", volume, For::Item(item.into()));
        Ok(())
    }

    pub fn look_up(&mut self, out: &Out, id: u64, board: &str, text: String) {
        self.ask(out, board, "sounds", Value::Null, For::LookUp { id, text });
    }

    pub fn reply(&mut self, out: &Out, id: u64, result: Outcome, now: Instant) -> News {
        let mut news = News::default();
        let result = match result {
            Outcome::Ok(value) => Ok(value),
            Outcome::Error(problem) => Err(problem),
        };
        let sounds = |value: Value| -> Result<Vec<SoundInfo>, String> {
            serde_json::from_value(value).map_err(|_| "This list of sounds is broken".into())
        };
        match self.asked.remove(&id) {
            None | Some(For::Nobody) => {}
            Some(For::Item(item)) => {
                if let Err(problem) = result {
                    out.failed(&item, problem);
                }
            }
            Some(For::Volume(board)) => {
                if let (Some(other), Ok(value)) = (self.used.get_mut(&board), result) {
                    other.volume = value.as_f64().map(|volume| volume.clamp(0.0, 1.0));
                    news.is_seen = true;
                }
            }
            Some(For::LookUp { id, text }) => {
                let found = match result.and_then(sounds) {
                    Ok(list) => found(&list, &text),
                    Err(problem) => Found {
                        problem: Some(problem),
                        ..Found::default()
                    },
                };
                out.send(FromProvider::Found { id, found });
            }
            Some(For::List(board)) => {
                let Some(other) = self.used.get_mut(&board) else {
                    return news;
                };
                news.is_seen = true;
                match result.and_then(sounds) {
                    Ok(list) => {
                        let names = list.iter().map(|one| (one.id.clone(), one.name.clone()));
                        news.names = Some((board, names.collect()));
                        let old = other.sounds.take().unwrap_or_default();
                        let state = |info: SoundInfo| {
                            let mut old = old.iter().filter(|old| old.info.id == info.id);
                            let part = old.next().and_then(|old| old.part);
                            let part = part.filter(|_| info.is_playing);
                            State { info, part }
                        };
                        other.sounds = Some(list.into_iter().map(state).collect());
                        other.problem = None;
                    }
                    Err(problem) => {
                        other.problem = Some(problem);
                        self.retry.get_or_insert(now + AGAIN);
                    }
                }
            }
        }
        news
    }

    pub fn event(&mut self, out: &Out, topic: &Topic, event: &Value) -> News {
        let mut news = News::default();
        let Topic::Plugin(board) = topic else {
            return news;
        };
        match event["name"].as_str() {
            Some(CHANGED) => self.ask_all(out, board),
            Some(STATE) => {
                let state = serde_json::from_value::<SoundState>(event["with"].clone());
                let sounds = self.used.get_mut(board);
                let sounds = sounds.and_then(|other| other.sounds.as_mut());
                if let (Ok(new), Some(sounds)) = (state, sounds)
                    && let Some(state) = sounds.iter_mut().find(|state| state.info.id == new.id)
                {
                    let is_start = new.is_playing && !state.info.is_playing;
                    state.info.is_playing = new.is_playing;
                    let now = Instant::now();
                    let part = new.part.filter(|part| part.is_finite());
                    state.part = match part {
                        Some(part) => Some((part.clamp(0.0, 1.0), now)),
                        None if is_start => state.info.seconds.map(|_| (0.0, now)),
                        None => state.part.filter(|_| new.is_playing),
                    };
                    news.is_seen = true;
                }
            }
            _ => {}
        }
        news
    }
}

/// Those with all words in the name or the group.
fn found(list: &[SoundInfo], text: &str) -> Found {
    let text = text.to_lowercase();
    let fits = |sound: &&SoundInfo| {
        let name = format!("{} {}", sound.name, sound.group).to_lowercase();
        text.split_whitespace().all(|word| name.contains(word))
    };
    let options = list.iter().filter(fits).take(MOST_FOUND);
    let options = options.map(|sound| option(&sound.id, &sound.name, &sound.group));
    let options: Vec<_> = options.collect();
    let note = match (list.is_empty(), options.is_empty()) {
        (true, _) => "This soundboard has no sounds yet",
        (false, true) => "No sound has this name",
        _ => "",
    };
    Found {
        note: note.into(),
        options,
        ..Found::default()
    }
}
