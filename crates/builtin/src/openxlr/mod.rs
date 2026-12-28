// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The provider `openxlr`, for the mixer OpenXLR. It runs `openxlr-control` as a program of its
//! own while one of its items is shown, and starts it again when OpenXLR was away.

mod actions;
mod link;
mod page;
mod state;

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use serde_json::Value;
use usrdeck_core::action::{ActionInfo, Place};
use usrdeck_core::model::Look;
use usrdeck_core::provider::{Outbox, Provider, ToProvider};

use crate::dress::Dress;
use crate::known::Known;
use crate::pen::Pen;
use crate::worker::{Event, Number, Out, Worker};
use actions::{Kind, Press};
use link::{Levels, Link, News};
use page::{For, Pages};
use state::State;

pub use page::APIS;

pub const NAME: &str = "openxlr";
/// The program stays this long after the last item went away, because the next page may need it.
const LINGER: Duration = Duration::from_secs(10);
/// Until the next try, from the first to all later ones.
const AGAIN: [Duration; 3] = [
    Duration::from_secs(3),
    Duration::from_secs(10),
    Duration::from_secs(30),
];
/// OpenXLR may still send a volume from before the last step for this long.
const SETTLE: Duration = Duration::from_millis(600);

struct Item {
    kind: Kind,
    settings: Value,
    place: Place,
    width: u32,
    height: u32,
    /// Set by us and not confirmed yet.
    wanted: Option<(f32, Instant)>,
    /// Pressed and not let go.
    down: bool,
    look: Look,
    /// Shown, or changed by the user.
    since: Instant,
    /// When something in it has moved.
    due: Option<Instant>,
}

/// The lists for the choices in the settings.
struct Lists {
    channels: Known,
    mixes: Known,
    inputs: Known,
    outputs: Known,
    clips: Known,
}

impl Lists {
    fn load() -> Self {
        let load = |name: &str| Known::load(&format!("openxlr-{name}"));
        Self {
            channels: load("channels"),
            mixes: load("mixes"),
            inputs: load("inputs"),
            outputs: load("outputs"),
            clips: load("clips"),
        }
    }

    #[cfg(test)]
    fn empty() -> Self {
        Self {
            channels: Known::default(),
            mixes: Known::default(),
            inputs: Known::default(),
            outputs: Known::default(),
            clips: Known::default(),
        }
    }

    /// True when something is new.
    fn update(&mut self, state: &State) -> bool {
        let pair = |id: &str, name: &str| (id.to_string(), name.to_string());
        let channels = state.channels.iter().map(|one| pair(&one.id, &one.name));
        let mixes = state.mixes.iter().map(|one| pair(&one.id, &one.name));
        let clips = state.clips.iter().map(|one| pair(&one.id, &one.name));
        let units = (1..=state.inputs.len()).map(|number| {
            let name = format!("Input {number} of the interface");
            (number.to_string(), name)
        });
        let sources = state
            .channels
            .iter()
            .filter(|channel| channel.gain.is_some());
        let sources = sources.map(|channel| pair(&channel.id, &channel.name));
        let mut news = self.channels.replace(channels.collect());
        news |= self.mixes.replace(mixes.collect());
        news |= self.inputs.replace(units.chain(sources).collect());
        news |= self.outputs.replace(state.outputs.clone());
        news | self.clips.replace(clips.collect())
    }
}

struct Engine {
    out: Out,
    own: Sender<Event<(Number, News)>>,
    items: HashMap<String, Item>,
    lists: Lists,
    link: Option<Link>,
    /// None until the first one came.
    state: Option<State>,
    levels: Levels,
    problem: Option<String>,
    tries: usize,
    retry: Option<Instant>,
    linger: Option<Instant>,
    /// Who waits for which answer.
    asked: HashMap<u64, For>,
    pages: Pages,
    /// Channels that were muted everywhere, with the mixes where they were heard before.
    silenced: HashMap<String, Vec<String>>,
}

pub fn start(outbox: Outbox) -> Box<dyn Provider> {
    Box::new(Worker::start(NAME, move |inbox, own| {
        let mut engine = Engine::new(Out::new(NAME, outbox), own, Lists::load());
        if engine.lists.channels.list.is_empty() {
            // Once, so the settings have names to choose from. Later they come from a file.
            engine.connect(Instant::now());
            engine.linger = Some(Instant::now() + LINGER);
        }
        engine.run(inbox);
    }))
}

impl Engine {
    fn new(out: Out, own: Sender<Event<(Number, News)>>, lists: Lists) -> Self {
        Self {
            out,
            own,
            items: HashMap::new(),
            lists,
            link: None,
            state: None,
            levels: Levels::new(),
            problem: None,
            tries: 0,
            retry: None,
            linger: None,
            asked: HashMap::new(),
            pages: Pages::default(),
            silenced: HashMap::new(),
        }
    }

    fn infos(&self) -> Vec<ActionInfo> {
        actions::infos(&self.lists)
    }

    fn run(mut self, inbox: Receiver<Event<(Number, News)>>) {
        self.out.actions(self.infos());
        loop {
            let event = match self.next() {
                Some(next) => inbox.recv_timeout(next.saturating_duration_since(Instant::now())),
                None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            let now = Instant::now();
            match event {
                Ok(Event::Host(message)) => self.host(*message, now),
                Ok(Event::Own((number, news))) => self.told(number, news, now),
                Err(RecvTimeoutError::Timeout) => self.wake(now),
                Ok(Event::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn next(&self) -> Option<Instant> {
        let wanted = self.items.values().filter_map(|item| Some(item.wanted?.1));
        let moves = self.items.values().filter_map(|item| item.due);
        let wanted = wanted.chain(moves);
        let wanted = wanted.chain(self.pages.levels_until);
        wanted.chain(self.retry).chain(self.linger).min()
    }

    fn wake(&mut self, now: Instant) {
        if self.linger.is_some_and(|linger| now >= linger) {
            self.linger = None;
            self.disconnect(now);
        }
        if self.pages.levels_until.is_some_and(|until| now >= until) {
            self.end_levels();
        }
        if self.retry.is_some_and(|retry| now >= retry) {
            self.retry = None;
            self.connect(now);
        }
        for item in self.items.values_mut() {
            if item.wanted.is_some_and(|(_, until)| now >= until) {
                item.wanted = None;
            }
        }
        self.draw_all();
    }

    fn connect(&mut self, now: Instant) {
        let own = self.own.clone();
        match Link::start(move |number, news| own.send(Event::Own((number, news))).is_ok()) {
            Ok(link) => self.link = Some(link),
            Err(problem) => self.lost(Some(problem), now),
        }
        self.listen();
    }

    fn disconnect(&mut self, now: Instant) {
        self.link = None;
        self.state = None;
        self.retry = None;
        self.levels.clear();
        self.asked.clear();
        self.tries = 0;
        self.let_pages_go(now);
    }

    fn lost(&mut self, problem: Option<String>, now: Instant) {
        self.link = None;
        self.state = None;
        self.levels.clear();
        self.asked.clear();
        self.problem = problem;
        self.pages.pause = Some(now + AGAIN[0]);
        if self.is_used() {
            self.retry = Some(now + AGAIN[self.tries.min(AGAIN.len() - 1)]);
            self.tries += 1;
        }
        self.let_pages_go(now);
    }

    /// Asks for the levels only while something shows them.
    fn listen(&mut self) {
        let mut shown = self.items.values();
        let on = shown.any(|item| item.place != Place::Dial && item.kind.has_meter(&item.settings));
        let on = on || self.pages.levels_until.is_some();
        if let Some(link) = &self.link {
            link.listen(on);
        }
        if !on {
            self.levels.clear();
        }
    }

    fn told(&mut self, number: Number, news: News, now: Instant) {
        // Otherwise these are the last words of a program that was given up. The answers of each
        // program are counted from 1, so they would be taken for others, too.
        let mut link = self.link.iter();
        if link.any(|link| link.connection == number) {
            self.hear(news, now);
        }
    }

    fn hear(&mut self, news: News, now: Instant) {
        match news {
            News::State(state) => {
                self.tries = 0;
                self.problem = None;
                if self.lists.update(&state) {
                    self.out.actions(self.infos());
                }
                self.state = Some(*state);
                self.serve_waiting(now);
                self.tell_pages();
            }
            News::Levels(levels) => {
                self.levels = levels;
                self.send_levels();
                let meters: Vec<String> = self
                    .items
                    .iter()
                    .filter(|(_, item)| item.kind.has_meter(&item.settings))
                    .map(|(id, _)| id.clone())
                    .collect();
                for id in meters {
                    self.draw(&id);
                }
                return;
            }
            News::Result(number, error) => {
                let item = match self.asked.remove(&number) {
                    Some(For::Item(item)) => item,
                    Some(For::Page(id)) => {
                        self.page_result(id, error);
                        return;
                    }
                    None => return,
                };
                if let Some(error) = error {
                    if let Some(shown) = self.items.get_mut(&item) {
                        shown.wanted = None;
                    }
                    self.out.failed(&item, error);
                    self.draw(&item);
                }
                return;
            }
            News::Closed(problem) => self.lost(problem, now),
        }
        self.draw_all();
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
                    self.out.failed(&item, "There is no such action");
                    return;
                };
                let shown = Item {
                    kind,
                    settings,
                    place,
                    width,
                    height,
                    wanted: None,
                    down: false,
                    look,
                    since: now,
                    due: None,
                };
                self.items.insert(item.clone(), shown);
                self.out.forget(&item);
                self.linger = None;
                if self.link.is_none() && self.retry.is_none() {
                    self.connect(now);
                }
                self.listen();
                self.draw(&item);
            }
            ToProvider::Hide { item } => {
                // A clip that is held would play on.
                if self.items.get(&item).is_some_and(|shown| shown.down) {
                    self.act(&item, Press::Up, now);
                }
                if self.items.remove(&item).is_none() {
                    return;
                }
                self.out.forget(&item);
                self.listen();
                self.rest(now);
            }
            ToProvider::Settings { item, settings } => {
                if let Some(shown) = self.items.get_mut(&item) {
                    shown.settings = settings;
                    shown.wanted = None;
                    shown.since = now;
                    self.listen();
                    self.draw(&item);
                }
            }
            ToProvider::KeyDown { item } | ToProvider::DialDown { item, .. } => {
                self.act(&item, Press::Down, now);
            }
            ToProvider::KeyUp { item } | ToProvider::DialUp { item, .. } => {
                self.act(&item, Press::Up, now);
            }
            ToProvider::Tap { item, .. } => {
                self.act(&item, Press::Down, now);
                self.act(&item, Press::Up, now);
            }
            ToProvider::DialTurn { item, steps, .. } => self.act(&item, Press::Turn(steps), now),
            ToProvider::Ask { id, name, with, .. } => self.asked(id, name, with, now),
            ToProvider::Listened { is_on } => self.listened(is_on, now),
            _ => {}
        }
    }

    fn act(&mut self, id: &str, press: Press, now: Instant) {
        let Some(item) = self.items.get_mut(id) else {
            return;
        };
        match press {
            Press::Down => item.down = true,
            Press::Up => item.down = false,
            Press::Turn(_) => {}
        }
        let item = &*item;
        let (Some(state), Some(link)) = (&self.state, &mut self.link) else {
            // One message for each press is enough.
            if press != Press::Up {
                let problem = self.problem.as_deref().unwrap_or("OpenXLR is not running");
                self.out.failed(id, problem);
            }
            return;
        };
        let wanted = item.wanted.map(|(value, _)| value);
        let todo = item
            .kind
            .act(&item.settings, press, state, wanted, &mut self.silenced);
        let todo = match todo {
            Ok(todo) => todo,
            Err(problem) => {
                self.out.failed(id, problem);
                return;
            }
        };
        for command in todo.commands {
            match link.send(command) {
                Ok(number) => {
                    self.asked.insert(number, For::Item(id.into()));
                }
                Err(problem) => self.out.failed(id, problem),
            }
        }
        if let (Some(value), Some(item)) = (todo.value, self.items.get_mut(id)) {
            item.wanted = Some((value, now + SETTLE));
        }
        self.draw(id);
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
        if item.place == Place::Dial || item.width == 0 || item.height == 0 {
            return;
        }
        let now = Instant::now();
        let dress = Dress::new(&item.settings, &item.look);
        let mut pen = Pen::at(item.place, item.width, item.height).dressed(dress);
        pen.passed = now.saturating_duration_since(item.since);
        let wanted = item.wanted.map(|(value, _)| value);
        let state = self.state.as_ref();
        item.kind.draw(
            &mut pen,
            &item.settings,
            state,
            wanted,
            &self.levels,
            &self.lists,
        );
        item.due = pen.next.map(|after| now + after);
        self.out.draw(id, pen.finish());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;
    use std::sync::mpsc::channel;
    use std::sync::{Arc, Mutex};
    use usrdeck_core::provider::FromProvider;

    /// Keeps what would go to OpenXLR.
    #[derive(Clone, Default)]
    pub(super) struct Paper(pub(super) Arc<Mutex<Vec<u8>>>);

    impl Write for Paper {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    struct Stage {
        engine: Engine,
        paper: Paper,
        inbox: Receiver<(String, FromProvider)>,
        now: Instant,
    }

    impl Stage {
        fn new(action: &str, settings: Value) -> Self {
            let (outbox, inbox) = channel();
            let (own, _) = channel();
            let mut engine = Engine::new(Out::new(NAME, outbox), own, Lists::empty());
            let paper = Paper::default();
            engine.link = Some(Link::over(Box::new(paper.clone())));
            let now = Instant::now();
            let show = ToProvider::Show {
                item: "a".into(),
                action: format!("openxlr/{action}"),
                settings,
                place: Place::Strip,
                position: 0,
                width: 200,
                height: 100,
                look: Look::default(),
            };
            engine.host(show, now);
            let state = State::read(&state::tests::example());
            engine.hear(News::State(Box::new(state)), now);
            Self {
                engine,
                paper,
                inbox,
                now,
            }
        }

        fn does(&mut self, message: ToProvider) -> Vec<Value> {
            self.engine.host(message, self.now);
            let sent = std::mem::take(&mut *self.paper.0.lock().unwrap());
            let lines = sent
                .split(|byte| *byte == b'\n')
                .filter(|line| !line.is_empty());
            let read = |line| {
                let mut command: Value = serde_json::from_slice(line).unwrap();
                command
                    .as_object_mut()
                    .unwrap()
                    .remove("requestId")
                    .unwrap();
                command
            };
            lines.map(read).collect()
        }

        fn pictures(&self) -> usize {
            let drawn =
                |message: &(String, FromProvider)| matches!(message.1, FromProvider::Draw { .. });
            self.inbox.try_iter().filter(drawn).count()
        }

        fn problems(&self) -> Vec<String> {
            let problem = |(_, message)| match message {
                FromProvider::Failed { message, .. } => Some(message),
                _ => None,
            };
            self.inbox.try_iter().filter_map(problem).collect()
        }
    }

    fn turn(steps: i32) -> ToProvider {
        ToProvider::DialTurn {
            item: "a".into(),
            dial: 0,
            steps,
            pressed: false,
        }
    }

    fn down() -> ToProvider {
        ToProvider::KeyDown { item: "a".into() }
    }

    fn up() -> ToProvider {
        ToProvider::KeyUp { item: "a".into() }
    }

    #[test]
    fn a_channel() {
        let mut stage = Stage::new("channel", json!({"channel": "music"}));
        let sent = stage.does(turn(2));
        let value = sent[0]["value"].as_f64().unwrap();
        assert_eq!(
            (&sent[0]["cmd"], &sent[0]["channel"]),
            (&json!("setChannelVolume"), &json!("music"))
        );
        assert!((value - 0.7).abs() < 0.001);
        // The next step goes on from there, before OpenXLR has answered.
        let value = stage.does(turn(1))[0]["value"].as_f64().unwrap();
        assert!((value - 0.75).abs() < 0.001);
        let mute =
            json!({"cmd": "setChannelMuted", "channel": "music", "mix": "monitor", "value": true});
        assert_eq!(stage.does(down()), [mute]);
    }

    #[test]
    fn one_send_of_a_channel() {
        let settings = json!({"channel": "music", "mix": "monitor", "mute": "stream", "step": 10});
        let mut stage = Stage::new("channel", settings);
        let sent = stage.does(turn(-1));
        assert_eq!(
            (&sent[0]["cmd"], &sent[0]["mix"]),
            (&json!("setLevel"), &json!("monitor"))
        );
        assert!((sent[0]["value"].as_f64().unwrap() - 0.6).abs() < 0.001);
        assert_eq!(stage.does(down())[0]["value"], json!(false));
    }

    #[test]
    fn muting_everywhere_remembers_what_was_heard() {
        let mut stage = Stage::new("channel", json!({"channel": "music", "mute": "all"}));
        let sent = stage.does(down());
        assert_eq!(sent.len(), 1);
        assert_eq!(
            (&sent[0]["mix"], &sent[0]["value"]),
            (&json!("monitor"), &json!(true))
        );
        let mut example = state::tests::example();
        example["mixer"]["channels"][0]["mutedIn"] = json!(["monitor", "stream"]);
        let muted = News::State(Box::new(State::read(&example)));
        stage.engine.hear(muted, stage.now);
        let sent = stage.does(down());
        assert_eq!(sent.len(), 1, "the stream was muted before");
        assert_eq!(
            (&sent[0]["mix"], &sent[0]["value"]),
            (&json!("monitor"), &json!(false))
        );
        stage.engine.silenced.clear();
        assert!(stage.does(down()).is_empty());
        assert_eq!(stage.problems().len(), 1);
    }

    #[test]
    fn mixes_inputs_and_outputs() {
        let mut stage = Stage::new("mix", json!({"mix": "stream"}));
        assert_eq!(
            stage.does(down()),
            [json!({"cmd": "setMixMuted", "mix": "stream", "value": false})]
        );
        assert_eq!(stage.does(turn(1))[0]["cmd"], "setMixVolume");

        let mut stage = Stage::new("gain", json!({"input": "1"}));
        assert_eq!(
            stage.does(turn(-3)),
            [json!({"cmd": "set", "control": "gain", "value": 52})]
        );
        assert_eq!(
            stage.does(down()),
            [json!({"cmd": "set", "control": "mute", "value": false})]
        );
        let mut stage = Stage::new("gain", json!({"input": "cam"}));
        assert_eq!(
            stage.does(turn(1)),
            [json!({"cmd": "setCaptureGain", "channel": "cam", "value": -5.5})]
        );
        assert_eq!(
            stage.does(down()),
            [json!({"cmd": "toggleCaptureMuted", "channel": "cam"})]
        );

        let mut stage = Stage::new("output", json!({"device": "sink.b"}));
        assert_eq!(
            stage.does(down()),
            [json!({"cmd": "setMonitorOutput", "device": "sink.b"})]
        );
        let mut stage = Stage::new("output", json!({"device": "sink.b", "also": true}));
        let both = json!({"cmd": "setMonitorOutputs", "devices": ["sink.a", "sink.b"]});
        assert_eq!(stage.does(down()), [both]);
        let mut stage = Stage::new("output", json!({}));
        assert_eq!(stage.does(down())[0]["device"], "sink.b");

        let mut stage = Stage::new("output-volume", json!({}));
        assert_eq!(stage.does(down()), [json!({"cmd": "toggleMonitorMuted"})]);
        assert_eq!(stage.does(turn(1))[0]["cmd"], "setOutputVolume");
    }

    #[test]
    fn a_clip_that_is_held() {
        let mut stage = Stage::new("clip", json!({"clip": "horn"}));
        assert_eq!(
            stage.does(down()),
            [json!({"cmd": "playClip", "clip": "horn"})]
        );
        assert_eq!(
            stage.does(up()),
            [json!({"cmd": "releaseClip", "clip": "horn"})]
        );
        stage.does(down());
        let release = json!({"cmd": "releaseClip", "clip": "horn"});
        let hide = ToProvider::Hide { item: "a".into() };
        assert_eq!(stage.does(hide), [release], "it was still held");
        let mut stage = Stage::new("clip", json!({"clip": ""}));
        assert_eq!(stage.does(down()), [json!({"cmd": "stopClips"})]);
        assert!(stage.does(up()).is_empty());
    }

    #[test]
    fn refused_commands_are_reported() {
        let mut stage = Stage::new("mix", json!({"mix": "stream"}));
        stage.does(turn(1));
        assert!(stage.engine.items["a"].wanted.is_some());
        let refused = News::Result(1, Some("It is locked.".into()));
        stage.engine.hear(refused, stage.now);
        assert_eq!(stage.problems(), ["It is locked."]);
        assert!(stage.engine.items["a"].wanted.is_none());
    }

    #[test]
    fn it_comes_back_after_a_break() {
        let mut stage = Stage::new("mix", json!({"mix": "stream"}));
        stage.pictures();
        stage.engine.hear(News::Closed(None), stage.now);
        assert_eq!(stage.engine.next(), Some(stage.now + AGAIN[0]));
        assert_eq!(stage.pictures(), 1);
        stage.does(down());
        assert_eq!(stage.problems(), ["OpenXLR is not running"]);
        // A hidden item does not try again.
        stage
            .engine
            .host(ToProvider::Hide { item: "a".into() }, stage.now);
        assert_eq!(stage.engine.next(), None);
    }

    #[test]
    fn hidden_items_cost_nothing() {
        let mut stage = Stage::new("channel", json!({"channel": "music"}));
        stage
            .engine
            .host(ToProvider::Hide { item: "a".into() }, stage.now);
        assert_eq!(stage.engine.next(), Some(stage.now + LINGER));
        stage.engine.wake(stage.now + LINGER);
        assert!(stage.engine.link.is_none());
        assert_eq!(stage.engine.next(), None);
    }

    #[test]
    fn the_last_words_of_an_old_program_do_not_count() {
        let mut stage = Stage::new("mix", json!({"mix": "stream"}));
        let link = || Link::over(Box::new(Paper::default()));
        let old = stage.engine.link.replace(link()).unwrap().connection;
        stage.engine.asked.insert(1, For::Item("a".into()));
        let late = [News::Result(1, Some("no".into())), News::Closed(None)];
        for news in late {
            stage.engine.told(old, news, stage.now);
        }
        assert!(stage.engine.link.is_some() && stage.engine.state.is_some());
        assert!(stage.engine.asked.contains_key(&1) && stage.problems().is_empty());
        let new = stage.engine.link.as_ref().unwrap().connection;
        stage.engine.told(new, News::Closed(None), stage.now);
        assert!(stage.engine.link.is_none());
    }

    #[test]
    fn levels_draw_only_when_they_change() {
        let mut stage = Stage::new("channel", json!({"channel": "music"}));
        stage.pictures();
        let mut loud = |level| {
            let levels = [("ch:music".to_string(), (level, level))].into();
            stage.engine.hear(News::Levels(levels), stage.now);
            stage.pictures()
        };
        assert_eq!([loud(0.5), loud(0.5), loud(0.6)], [1, 0, 1]);
    }

    /// Only reads, nothing is pressed or turned.
    #[test]
    #[ignore = "needs OpenXLR"]
    fn the_mixer_of_this_computer() {
        let (outbox, inbox) = channel();
        let mut provider = start(outbox);
        for (item, action, settings, width) in [
            ("music-a", "channel", json!({"channel": "music"}), 200),
            ("music-b", "channel", json!({"channel": "music"}), 400),
            ("mix", "mix", json!({"mix": "monitor"}), 400),
            ("gain", "gain", json!({"input": "1"}), 400),
            ("output", "output", json!({}), 400),
            ("volume", "output-volume", json!({}), 200),
        ] {
            provider.handle(ToProvider::Show {
                item: format!("{item}-{width}"),
                action: format!("openxlr/{action}"),
                settings,
                place: Place::Strip,
                position: 0,
                width,
                height: 100,
                look: Look::default(),
            });
        }
        let end = Instant::now() + Duration::from_secs(4);
        let mut last = HashMap::new();
        let mut count = 0;
        while let Ok((_, message)) =
            inbox.recv_timeout(end.saturating_duration_since(Instant::now()))
        {
            match message {
                FromProvider::Draw { item, drawing } => {
                    last.insert(item, drawing);
                    count += 1;
                }
                FromProvider::Actions { actions } => println!("{} actions", actions.len()),
                other => println!("{other:?}"),
            }
        }
        println!("{count} pictures in 4 seconds");
        for (item, drawing) in last {
            let width = item.rsplit('-').next().unwrap().parse().unwrap();
            crate::pen::tests::save(&drawing, &format!("xlr-{item}"), width, 100);
        }
        provider.stop();
    }
}
