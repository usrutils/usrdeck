// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The provider `soundboard`. It plays files itself, and asks plugins that offer a soundboard to
//! play theirs. A sound goes on when its page is not open any more.

mod actions;
mod draw;
mod others;
mod settings;
mod sound;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use usrdeck_core::action::Place;
use usrdeck_core::model::Look;
use usrdeck_core::provider::{FromProvider, Outbox, Provider, ToProvider};
use usrdeck_core::soundboard::{Board, PROVIDER};

use crate::audio::{self, Link, Sound};
use crate::dress::Dress;
use crate::known::Known;
use crate::pen::Pen;
use crate::worker::{Event, Number, Out, Worker, number, spawn, switch, text};
use actions::{Kind, Lists};
use draw::Picture;
use others::Others;
use settings::{Play, Press, Silences, board, gain, group, press, silences};
use sound::Playing;

/// How often a sound that plays gets a new picture.
const STEP: Duration = Duration::from_millis(200);
/// More at once are only noise. The oldest one ends.
const MOST: usize = 32;
const SAVE: Duration = Duration::from_secs(2);

enum Own {
    /// The sound with this number is over.
    Over(u64, Result<(), String>),
    /// Whether the file of an item is there.
    Checked(String, PathBuf, bool),
    Sound(Number, Option<Sound>),
}

struct Item {
    kind: Kind,
    settings: Value,
    look: Look,
    place: Place,
    width: u32,
    height: u32,
    is_missing: bool,
    /// Shown, or changed by the user.
    since: Instant,
    /// When something in it has moved.
    due: Option<Instant>,
}

/// A sound of usrdeck itself that can be heard.
struct Heard {
    number: u64,
    item: String,
    settings: Value,
    playing: Playing,
}

struct Engine {
    out: Out,
    own: Sender<Event<Own>>,
    items: HashMap<String, Item>,
    /// Oldest first.
    heard: Vec<Heard>,
    next: u64,
    lists: Lists,
    others: Others,
    /// From 0 to 1, of the soundboard of usrdeck.
    volume: f64,
    kept: Known,
    save: Option<Instant>,
    link: Option<Link>,
    checks: Sender<(String, PathBuf)>,
    start: Player,
}

type Done = Box<dyn FnOnce(Result<(), String>) + Send>;
/// Tests put something without sound here.
type Player = fn(Play, f32, Done) -> Playing;

pub fn start(outbox: Outbox) -> Box<dyn Provider> {
    Box::new(Worker::start(PROVIDER, move |inbox, own| {
        let engine = Engine::new(Out::new(PROVIDER, outbox), own, Known::load, sound::start);
        engine.run(inbox);
    }))
}

impl Engine {
    fn new(out: Out, own: Sender<Event<Own>>, load: fn(&str) -> Known, start: Player) -> Self {
        // A disk that sleeps or is far away must not hold up the rest.
        let (checks, files) = channel::<(String, PathBuf)>();
        let answers = own.clone();
        spawn("sound files", move || {
            for (item, file) in files {
                let is_there = file.is_file();
                if answers
                    .send(Event::Own(Own::Checked(item, file, is_there)))
                    .is_err()
                {
                    return;
                }
            }
        });
        let kept = load("soundboard");
        let volume = kept.label("volume").and_then(|volume| volume.parse().ok());
        Self {
            out,
            own,
            items: HashMap::new(),
            heard: Vec::new(),
            next: 0,
            lists: Lists {
                boards: Vec::new(),
                missing: Vec::new(),
                sounds: Vec::new(),
                outputs: load("soundboard-outputs"),
            },
            others: Others::new(load),
            volume: volume.unwrap_or(1.0f64).clamp(0.0, 1.0),
            kept,
            save: None,
            link: None,
            checks,
            start,
        }
    }

    fn run(mut self, inbox: Receiver<Event<Own>>) {
        self.tell_actions();
        loop {
            let event = match self.due() {
                Some(due) => inbox.recv_timeout(due.saturating_duration_since(Instant::now())),
                None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            let now = Instant::now();
            match event {
                Ok(Event::Host(message)) => self.host(*message, now),
                Ok(Event::Own(event)) => self.told(event),
                Err(RecvTimeoutError::Timeout) => {}
                Ok(Event::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            }
            self.wake(now);
        }
        self.keep();
    }

    fn tell_actions(&self) {
        self.out.actions(actions::infos(&self.lists));
    }

    fn due(&self) -> Option<Instant> {
        let items = self.items.values().filter_map(|item| item.due);
        items.chain(self.save).chain(self.others.retry).min()
    }

    fn wake(&mut self, now: Instant) {
        if self.save.is_some_and(|save| save <= now) {
            self.keep();
        }
        if self.others.retry.is_some_and(|retry| retry <= now) {
            self.others.ask_again(&self.out, now);
        }
        let due = self.items.iter();
        let due = due.filter(|(_, item)| item.due.is_some_and(|due| due <= now));
        let due: Vec<String> = due.map(|(id, _)| id.clone()).collect();
        for item in due {
            self.draw(&item);
        }
    }

    fn keep(&mut self) {
        if self.save.take().is_some() {
            self.kept.add("volume", &self.volume.to_string());
        }
    }

    fn told(&mut self, event: Own) {
        match event {
            Own::Over(number, result) => {
                let Some(at) = self.heard.iter().position(|heard| heard.number == number) else {
                    return;
                };
                let heard = self.heard.remove(at);
                if let Err(problem) = result {
                    self.out.failed(&heard.item, problem);
                }
                self.draw(&heard.item);
            }
            Own::Checked(id, file, is_there) => {
                let item = self.items.get_mut(&id);
                let own =
                    |item: &Item| Play::read(&item.settings).is_some_and(|it| it.file == file);
                if let Some(item) = item.filter(|item| own(item))
                    && item.is_missing == is_there
                {
                    item.is_missing = !is_there;
                    self.draw(&id);
                }
            }
            Own::Sound(number, sound) => {
                if self.link.as_ref().is_none_or(|link| link.number != number) {
                    return;
                }
                let mut is_new = false;
                for device in sound.into_iter().flat_map(|sound| sound.outputs) {
                    let name = device.what.shown_name().to_owned();
                    is_new |= self.lists.outputs.add(&device.id, &name);
                }
                if is_new {
                    self.tell_actions();
                }
            }
        }
    }

    fn host(&mut self, message: ToProvider, now: Instant) {
        match message {
            ToProvider::Show {
                item,
                action,
                settings,
                place,
                width,
                height,
                look,
                ..
            } => {
                let Some(kind) = Kind::from_id(&action) else {
                    self.out
                        .failed(&item, format!("There is no action {action}"));
                    return;
                };
                let shown = Item {
                    kind,
                    settings,
                    look,
                    place,
                    width,
                    height,
                    is_missing: false,
                    since: now,
                    due: None,
                };
                self.items.insert(item.clone(), shown);
                self.out.forget(&item);
                self.changed(&item, now);
            }
            ToProvider::Settings { item, settings } => {
                for heard in self.heard.iter_mut().filter(|heard| heard.item == item) {
                    heard.settings = settings.clone();
                }
                self.set_gains();
                if let Some(shown) = self.items.get_mut(&item) {
                    shown.settings = settings;
                    shown.is_missing = false;
                    shown.since = now;
                    self.changed(&item, now);
                }
            }
            ToProvider::Hide { item } => {
                self.release(&item);
                self.items.remove(&item);
                self.out.forget(&item);
                self.connect(now);
            }
            ToProvider::Away {
                item,
                is_deleted: true,
            } => self.heard.retain(|heard| heard.item != item),
            ToProvider::KeyDown { item } | ToProvider::DialDown { item, .. } => self.press(&item),
            ToProvider::KeyUp { item } | ToProvider::DialUp { item, .. } => self.release(&item),
            ToProvider::Tap { item, .. } => {
                self.press(&item);
                self.release(&item);
            }
            ToProvider::DialTurn { item, steps, .. } => self.turn(&item, steps, now),
            ToProvider::Soundboards { boards } => self.boards(boards, now),
            ToProvider::LookUp { id, key, text, .. } => {
                let board = key.strip_prefix("sound_").unwrap_or_default();
                self.others.look_up(&self.out, id, board, text);
            }
            ToProvider::Reply { id, result, .. } => {
                let news = self.others.reply(&self.out, id, result, now);
                self.heard_from_others(news);
            }
            ToProvider::Event { topic, event, .. } => {
                let news = self.others.event(&self.out, &topic, &event);
                self.heard_from_others(news);
            }
            _ => {}
        }
    }

    fn heard_from_others(&mut self, news: others::News) {
        if let Some((board, sounds)) = news.names {
            let known = self.lists.sounds.iter_mut();
            if let Some((_, known)) = known.into_iter().find(|(id, _)| *id == board)
                && known.replace(sounds)
            {
                self.tell_actions();
            }
        }
        if news.is_seen {
            self.draw_all();
        }
    }

    fn boards(&mut self, boards: Vec<Board>, now: Instant) {
        self.lists.boards = boards;
        for board in &self.lists.boards {
            if self.lists.known(&board.id).is_none() {
                let known = self.others.known(&board.id);
                self.lists.sounds.push((board.id.clone(), known));
            }
        }
        self.connect(now);
        self.tell_actions();
        self.draw_all();
    }

    /// The item is new or has other settings.
    fn changed(&mut self, id: &str, now: Instant) {
        self.connect(now);
        if let Some(item) = self.items.get(id)
            && item.kind == Kind::Play
            && board(&item.settings).is_empty()
            && let Some(play) = Play::read(&item.settings)
        {
            let _ = self.checks.send((id.into(), play.file));
        }
        self.draw(id);
    }

    /// Listens only to what something on the deck needs.
    fn connect(&mut self, now: Instant) {
        let boards = self.items.values().map(|item| board(&item.settings));
        let mut used: Vec<String> = boards.map(String::from).collect();
        used.sort();
        used.dedup();
        let has_own = used.iter().any(String::is_empty);
        used.retain(|board| !board.is_empty());
        if !has_own {
            self.link = None;
        } else if self.link.is_none() && cfg!(not(test)) {
            let own = self.own.clone();
            self.link = Some(audio::connect(move |number, sound| {
                own.send(Event::Own(Own::Sound(number, sound))).is_ok()
            }));
        }
        let is_there = |id: &String| self.lists.boards.iter().any(|one| one.id == *id);
        let (there, gone): (Vec<_>, Vec<_>) = used.into_iter().partition(is_there);
        let missing: Vec<Board> = gone
            .into_iter()
            .map(|id| Board {
                name: self.others.name(&id),
                id,
            })
            .collect();
        if missing != self.lists.missing && !missing.is_empty() {
            self.lists.missing = missing;
            self.tell_actions();
        }
        self.others
            .use_these(&self.out, there, &self.lists.boards, now);
    }

    fn press(&mut self, id: &str) {
        let Some(item) = self.items.get(id) else {
            return;
        };
        let settings = item.settings.clone();
        let board = board(&settings).to_owned();
        match item.kind {
            Kind::Play if board.is_empty() => self.play(id, settings),
            Kind::Play => {
                let sound = text(&settings, &settings::sound_key(&board), "");
                let volume = settings::volume(&settings) / 100.0;
                let result = self.others.play(&self.out, id, &board, sound, volume);
                self.out.result(id, result);
            }
            Kind::Stop => self.stop_all(id, &board, group(&settings)),
            Kind::Volume => match text(&settings, "press", "stop") {
                "up" => self.turn(id, 1, Instant::now()),
                "down" => self.turn(id, -1, Instant::now()),
                "nothing" => {}
                _ => self.stop_all(id, &board, ""),
            },
        }
    }

    fn stop_all(&mut self, id: &str, board: &str, wanted: &str) {
        if !board.is_empty() {
            let result = self.others.stop_all(&self.out, id, board);
            self.out.result(id, result);
            return;
        }
        let is_meant = |heard: &&Heard| wanted.is_empty() || group(&heard.settings) == wanted;
        let meant = self.heard.iter().filter(is_meant);
        meant.for_each(|heard| heard.playing.0.stop());
    }

    fn play(&mut self, id: &str, settings: Value) {
        let Some(play) = Play::read(&settings) else {
            self.out.failed(id, "No file is set");
            return;
        };
        let own = self.heard.iter().filter(|heard| heard.item == id);
        let is_heard = own.clone().count() > 0;
        match press(&settings) {
            Press::Stop if is_heard => {
                own.for_each(|heard| heard.playing.0.stop());
                return;
            }
            Press::OnTop => {}
            _ => own.for_each(|heard| heard.playing.0.stop()),
        }
        let others = self.heard.iter().filter(|heard| heard.item != id);
        for heard in others {
            let is_meant = match silences(&settings) {
                Silences::Nothing => false,
                Silences::All => true,
                Silences::Group(name) => !name.is_empty() && group(&heard.settings) == name,
            };
            if is_meant {
                heard.playing.0.stop();
            }
        }
        if self.heard.len() >= MOST {
            self.heard.remove(0);
        }
        self.next += 1;
        let (number, own) = (self.next, self.own.clone());
        let done = move |result| {
            let _ = own.send(Event::Own(Own::Over(number, result)));
        };
        let playing = (self.start)(play, gain(&settings, self.volume), Box::new(done));
        self.heard.push(Heard {
            number,
            item: id.into(),
            settings,
            playing,
        });
        self.draw(id);
    }

    fn release(&mut self, id: &str) {
        let Some(item) = self.items.get(id).filter(|item| item.kind == Kind::Play) else {
            return;
        };
        let board = board(&item.settings);
        if !board.is_empty() {
            let sound = text(&item.settings, &settings::sound_key(board), "");
            self.others.release(&self.out, id, board, sound);
        } else if press(&item.settings) == Press::Hold {
            let own = self.heard.iter().filter(|heard| heard.item == id);
            own.for_each(|heard| heard.playing.0.stop());
        }
    }

    fn turn(&mut self, id: &str, steps: i32, now: Instant) {
        let Some(item) = self.items.get_mut(id) else {
            return;
        };
        let step = number(&item.settings, "step", 5.0).clamp(1.0, 25.0) * f64::from(steps);
        let board = board(&item.settings).to_owned();
        match item.kind {
            Kind::Stop => {}
            Kind::Play => {
                let volume = (settings::volume(&item.settings) + step).clamp(0.0, 100.0);
                if !item.settings.is_object() {
                    item.settings = json!({});
                }
                item.settings["volume"] = json!(volume);
                let settings = item.settings.clone();
                for heard in self.heard.iter_mut().filter(|heard| heard.item == id) {
                    heard.settings = settings.clone();
                }
                self.set_gains();
                self.out.send(FromProvider::Settings {
                    item: id.into(),
                    settings,
                });
            }
            Kind::Volume if board.is_empty() => {
                self.volume = (self.volume + step / 100.0).clamp(0.0, 1.0);
                self.save.get_or_insert(now + SAVE);
                self.set_gains();
                self.draw_all();
            }
            Kind::Volume => {
                let result = self
                    .others
                    .change_volume(&self.out, id, &board, step / 100.0);
                self.out.result(id, result);
                self.draw_all();
            }
        }
    }

    fn set_gains(&self) {
        for heard in &self.heard {
            heard.playing.0.set_gain(gain(&heard.settings, self.volume));
        }
    }

    fn draw_all(&mut self) {
        let items: Vec<String> = self.items.keys().cloned().collect();
        for item in items {
            self.draw(&item);
        }
    }

    fn draw(&mut self, id: &str) {
        let Some(item) = self.items.get_mut(id) else {
            return;
        };
        item.due = None;
        if !actions::has_picture(item.place) || item.width == 0 || item.height == 0 {
            return;
        }
        let now = Instant::now();
        let mut look = item.look.clone();
        let settings = &item.settings;
        let board = board(settings);
        let problem = self.others.problem(board, &self.lists);
        let mut is_moving = false;
        let dress = |look: &Look| Dress::new(settings, look);
        let mut pen = Pen::at(item.place, item.width, item.height);
        pen.passed = now.saturating_duration_since(item.since);
        match item.kind {
            Kind::Play => {
                let mut picture = Picture {
                    name: "",
                    hides_name: item.look.hide_title,
                    problem: problem.as_deref(),
                    is_playing: false,
                    part: None,
                    left: None,
                    is_cover: switch(settings, "cover", false),
                };
                let mut name = String::new();
                if board.is_empty() {
                    let play = Play::read(settings);
                    match &play {
                        None => picture.problem = Some("No file"),
                        Some(_) if item.is_missing => picture.problem = Some("File is gone"),
                        Some(_) => {}
                    }
                    if let Some(play) = play {
                        name = usrdeck_soundboard::name_of(&play.file);
                    }
                    let heard = self.heard.iter().rev().find(|heard| heard.item == id);
                    if let Some(Heard { playing, .. }) = heard {
                        picture.is_playing = true;
                        picture.problem = None;
                        if let Some(whole) = playing.0.whole() {
                            let passed = playing.0.passed();
                            picture.part = Some(passed.as_secs_f32() / whole.as_secs_f32());
                            picture.left = Some(whole.saturating_sub(passed));
                        }
                        is_moving = true;
                    }
                } else {
                    let sound = text(settings, &settings::sound_key(board), "");
                    let known = self.lists.known(board);
                    let known = known.and_then(|known| known.label(sound));
                    name = known.unwrap_or_default().into();
                    if sound.is_empty() {
                        picture.problem = Some("No sound");
                    } else if problem.is_none() {
                        match self.others.sound(board, sound) {
                            Some(state) => {
                                picture.is_playing = state.info.is_playing;
                                picture.part = state.part_now(now);
                                picture.left = state.left_now(now);
                                is_moving = picture.is_playing && picture.part.is_some();
                                if look.icon.is_none() {
                                    look.icon.clone_from(&state.info.picture);
                                }
                            }
                            None if self.others.is_told(board) => {
                                picture.problem = Some("Sound is gone");
                            }
                            None => {}
                        }
                    }
                }
                if let Some(title) = look.title.as_deref().filter(|title| !title.is_empty()) {
                    name = title.into();
                }
                picture.name = &name;
                if !switch(settings, "time", false) {
                    picture.left = None;
                }
                pen = pen.dressed(dress(&look));
                draw::sound(&mut pen, &picture);
            }
            Kind::Stop => match &problem {
                Some(problem) => {
                    pen = pen.dressed(dress(&look));
                    draw::volume(&mut pen, "", 0.0, Some(problem));
                }
                None => pen.button("stop", crate::pen::TEXT, "Stop"),
            },
            Kind::Volume => {
                let level = match board {
                    "" => self.volume,
                    other => self.others.volume(other).unwrap_or(1.0),
                };
                pen = pen.dressed(dress(&look));
                let name = if board.is_empty() {
                    "Sounds"
                } else {
                    self.lists.name(board)
                };
                draw::volume(&mut pen, name, level * 100.0, problem.as_deref());
            }
        }
        let moves = pen.next.map(|after| now + after);
        let steps = is_moving.then(|| now + STEP);
        item.due = moves.into_iter().chain(steps).min();
        self.out.draw(id, pen.finish());
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
