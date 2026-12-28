// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Native plugins and HTML widgets: programs that talk in lines of JSON.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use usrdeck_core::action::Found;
use usrdeck_core::draw::{Drawing, Shape};
use usrdeck_core::ipc::Outcome;
use usrdeck_core::provider::{FromProvider, PanelChange, ToProvider};

use crate::limits::Pauses;
use crate::manifest::{CUSTOM, Plugin, check_actions, check_conditions, icon};
use crate::plugin::{Event, Handle, Shared};
use crate::program::{Heard, Launch, Program, reason};

/// A program ends when nothing of it was on the deck for this long.
pub const IDLE: Duration = Duration::from_secs(5 * 60);
/// The same for one that ran only to say which actions it has.
const LISTED: Duration = Duration::from_secs(5);
const MAX_TEXT: usize = 300;
/// Letters in one line of a console.
const MAX_LINE: usize = 4000;
const MAX_WAITING: usize = 64;
/// Of one answer to a search.
const MAX_OPTIONS: usize = 200;

pub fn start(plugin: Plugin, shared: Shared) -> (Handle, Sender<Event>) {
    let (events, inbox) = channel();
    let id = shared.id.clone();
    let mut native = Native {
        shared,
        is_own: plugin.launch.is_own,
        is_unlisted: plugin.launch.is_own,
        is_looked_at: false,
        is_busy: false,
        launch: plugin.launch,
        is_always_on: plugin.is_always_on,
        is_web: plugin.is_web,
        has_api: !plugin.apis.is_empty(),
        first: First::default(),
        waiting: Vec::new(),
        shown: BTreeMap::new(),
        watched: BTreeMap::new(),
        runs: BTreeMap::new(),
        program: None,
        run: 0,
        pauses: Pauses::default(),
        retry_at: None,
        idle_at: None,
        events: events.clone(),
    };
    let thread = thread::spawn(move || native.work(&inbox));
    (Handle::new(id, events.clone(), thread), events)
}

/// What a program has to know before its items. It gets this again after every start.
#[derive(Default)]
struct First {
    units: Option<ToProvider>,
    /// What the plugin itself may do.
    own: Option<ToProvider>,
    options: Option<ToProvider>,
    /// A deck is awake.
    awake: Option<ToProvider>,
    /// Somebody listens to what it tells.
    listened: Option<ToProvider>,
    /// What the pages of items may do.
    items: BTreeMap<String, ToProvider>,
}

impl First {
    /// False: it is something else.
    fn keep(&mut self, message: &ToProvider) -> bool {
        match message {
            ToProvider::Units(_) => self.units = Some(message.clone()),
            ToProvider::Granted { item: None, .. } => self.own = Some(message.clone()),
            ToProvider::Options { .. } => self.options = Some(message.clone()),
            ToProvider::Awake { .. } => self.awake = Some(message.clone()),
            ToProvider::Listened { is_on } => {
                self.listened = is_on.then(|| message.clone());
            }
            ToProvider::Granted { item: Some(id), .. } => {
                self.items.insert(id.clone(), message.clone());
            }
            _ => return false,
        }
        true
    }

    fn of_plugin(&self) -> impl Iterator<Item = &ToProvider> {
        let all = [
            &self.units,
            &self.own,
            &self.options,
            &self.awake,
            &self.listened,
        ];
        all.into_iter().flatten()
    }
}

struct Native {
    shared: Shared,
    launch: Launch,
    /// It comes with usrdeck.
    is_own: bool,
    /// It has not said yet which actions it has. Only the program itself knows them.
    is_unlisted: bool,
    /// The user has its settings open.
    is_looked_at: bool,
    /// It said that it must go on.
    is_busy: bool,
    is_always_on: bool,
    is_web: bool,
    has_api: bool,
    first: First,
    /// Questions of others that a program gets as soon as it runs.
    waiting: Vec<ToProvider>,
    /// The `Show` of every item on the deck, with its newest settings. A program that starts
    /// again gets all of them.
    shown: BTreeMap<String, ToProvider>,
    /// The `Watch` of every condition that a block needs, for the same reason.
    watched: BTreeMap<String, ToProvider>,
    /// The scripts of routines that run now, with the number of the run.
    runs: BTreeMap<String, u64>,
    program: Option<Program>,
    run: u64,
    pauses: Pauses,
    retry_at: Option<Instant>,
    idle_at: Option<Instant>,
    events: Sender<Event>,
}

impl Native {
    fn work(&mut self, inbox: &Receiver<Event>) {
        if self.is_needed() {
            self.start();
        }
        loop {
            let due = [self.retry_at, self.idle_at].into_iter().flatten().min();
            let event = match due {
                Some(due) => inbox.recv_timeout(due.saturating_duration_since(Instant::now())),
                None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match event {
                Ok(Event::To(message)) => self.tell(message),
                Ok(Event::Heard(run, heard)) if run == self.run => self.hear(heard),
                Ok(Event::Looked(is_on)) => {
                    self.is_looked_at = is_on;
                    self.rest();
                    if is_on {
                        self.wake();
                    }
                }
                Ok(Event::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(_) | Err(RecvTimeoutError::Timeout) => {}
            }
            let now = Instant::now();
            if self.retry_at.is_some_and(|at| at <= now) {
                self.start();
            }
            if self.idle_at.is_some_and(|at| at <= now) {
                self.stop();
            }
        }
        self.stop();
    }

    fn is_needed(&self) -> bool {
        self.is_always_on
            || self.is_unlisted
            || self.is_looked_at
            || self.is_busy
            || self.first.listened.is_some()
            || !self.shown.is_empty()
            || !self.watched.is_empty()
            || !self.runs.is_empty()
            || !self.waiting.is_empty()
    }

    /// Starts it, unless it runs or waits for the end of a pause after a crash.
    fn wake(&mut self) {
        if self.program.is_none() && self.retry_at.is_none() {
            self.start();
        }
    }

    /// Lets it end after a while when nothing needs it any more.
    fn rest(&mut self) {
        if self.is_needed() {
            self.idle_at = None;
            return;
        }
        self.retry_at = None;
        if self.program.is_some() {
            self.idle_at.get_or_insert_with(|| Instant::now() + IDLE);
        }
    }

    fn start(&mut self) {
        self.retry_at = None;
        if self.program.is_some() {
            return;
        }
        self.run += 1;
        let (run, events) = (self.run, self.events.clone());
        let hear = move |heard| {
            let _ = events.send(Event::Heard(run, heard));
        };
        match Program::start(&self.launch, &self.shared.log, hear) {
            Ok(program) => {
                self.program = Some(program);
                self.shared.set_running(true);
                let mut messages: Vec<_> = self.first.of_plugin().cloned().collect();
                for (id, show) in self.shown.iter().chain(&self.watched) {
                    messages.extend(self.first.items.get(id).cloned());
                    messages.push(show.clone());
                }
                messages.append(&mut self.waiting);
                for message in messages {
                    self.write(&message);
                }
            }
            Err(error) => {
                let name = self.launch.program.display();
                self.broke(&format!("{name} does not start: {error}"), Duration::ZERO);
            }
        }
    }

    fn stop(&mut self) {
        self.idle_at = None;
        self.retry_at = None;
        self.is_busy = false;
        self.run += 1;
        if let Some(program) = self.program.take() {
            program.stop();
        }
        self.shared.set_running(false);
    }

    /// Starts it again after a pause, if something still needs it.
    fn broke(&mut self, problem: &str, ran: Duration) {
        self.run += 1;
        self.is_busy = false;
        self.shared.set_broken(problem);
        // What it said is old now.
        for id in self.watched.keys() {
            self.shared.send(FromProvider::State {
                id: id.clone(),
                value: None,
                message: Some("its plugin has stopped".into()),
            });
        }
        // A script does not start again, because half of what it does could be done.
        self.waiting
            .retain(|message| !matches!(message, ToProvider::Run { .. }));
        for (id, run) in std::mem::take(&mut self.runs) {
            self.first.items.remove(&id);
            let error = Some("the part of usrdeck that runs JavaScript has stopped".into());
            self.shared.send(FromProvider::Ended { id, run, error });
        }
        let pause = self.pauses.next(ran);
        if self.is_needed() {
            self.retry_at = Some(Instant::now() + pause);
        }
    }

    fn write(&mut self, message: &ToProvider) {
        let Some(program) = &self.program else {
            return;
        };
        let line = serde_json::to_string(message).unwrap_or_default();
        if !program.send(line) {
            self.end("The program does not read its messages");
        }
    }

    fn end(&mut self, problem: &str) {
        if let Some(mut program) = self.program.take() {
            let ran = program.started.elapsed();
            program.collect();
            self.broke(problem, ran);
        }
    }

    fn tell(&mut self, message: ToProvider) {
        if self.first.keep(&message) {
            self.rest();
            if self.program.is_none() {
                // The start sends it.
                if self.first.listened.is_some() {
                    self.wake();
                }
                return;
            }
        }
        match &message {
            // One that comes with usrdeck, with its settings open or a moment ago.
            ToProvider::Button { .. } => {
                if !self.is_needed() {
                    self.idle_at = Some(Instant::now() + IDLE);
                }
                if self.program.is_none() {
                    if self.waiting.len() < MAX_WAITING {
                        self.waiting.push(message);
                        self.wake();
                    }
                    return;
                }
            }
            ToProvider::Ask { id, .. } => {
                if !self.is_needed() {
                    self.idle_at = Some(Instant::now() + IDLE);
                }
                if self.program.is_none() {
                    if self.waiting.len() < MAX_WAITING && self.has_api {
                        self.waiting.push(message);
                        self.wake();
                    } else {
                        let result = Outcome::Error("The plugin does not answer".into());
                        self.shared.send(FromProvider::Answer { id: *id, result });
                    }
                    return;
                }
            }
            ToProvider::LookUp { id, .. } => {
                if !self.is_needed() {
                    self.idle_at = Some(Instant::now() + IDLE);
                }
                if self.program.is_none() {
                    if self.waiting.len() < MAX_WAITING {
                        self.waiting.push(message);
                        self.wake();
                    } else {
                        let found = Found {
                            problem: Some("The plugin does not answer".into()),
                            ..Found::default()
                        };
                        self.shared.send(FromProvider::Found { id: *id, found });
                    }
                    return;
                }
            }
            ToProvider::Show { item, .. } => {
                self.shown.insert(item.clone(), message.clone());
                self.idle_at = None;
                if self.program.is_none() {
                    // The start sends it. After a crash it waits for the end of the pause.
                    self.wake();
                    return;
                }
            }
            ToProvider::Watch { id, .. } => {
                self.watched.insert(id.clone(), message.clone());
                self.idle_at = None;
                if self.program.is_none() {
                    self.wake();
                    return;
                }
            }
            ToProvider::Run { id, run, .. } => {
                self.runs.insert(id.clone(), *run);
                self.idle_at = None;
                if self.program.is_none() {
                    // The start sends it, after what the script may do.
                    self.waiting.extend(self.first.items.get(id).cloned());
                    self.waiting.push(message);
                    self.wake();
                    return;
                }
            }
            ToProvider::StopRun { id, run } => {
                if self.runs.get(id) != Some(run) {
                    return;
                }
                if self.program.is_none() {
                    self.waiting.retain(
                        |message| !matches!(message, ToProvider::Run { id: own, .. } if own == id),
                    );
                    self.end_run(id, *run, Some("it was stopped".into()));
                    return;
                }
            }
            ToProvider::Unwatch { id } => {
                if self.watched.remove(id).is_none() {
                    return;
                }
                self.first.items.remove(id);
                self.rest();
            }
            ToProvider::Hide { item } => {
                if self.shown.remove(item).is_none() {
                    return;
                }
                self.first.items.remove(item);
                self.rest();
            }
            ToProvider::Settings { item, settings } => {
                let Some(ToProvider::Show { settings: old, .. }) = self.shown.get_mut(item) else {
                    return;
                };
                if old == settings {
                    return;
                }
                old.clone_from(settings);
            }
            _ => {}
        }
        self.write(&message);
    }

    /// The first end of a run counts, and there is no other.
    fn end_run(&mut self, id: &str, run: u64, error: Option<String>) {
        if self.runs.get(id) != Some(&run) {
            return;
        }
        self.runs.remove(id);
        self.first.items.remove(id);
        self.rest();
        let id = id.to_owned();
        self.shared.send(FromProvider::Ended { id, run, error });
    }

    fn hear(&mut self, heard: Heard) {
        match heard {
            Heard::Line(line) => match serde_json::from_str(&line) {
                Ok(message) => self.receive(message),
                Err(error) => {
                    let start: String = line.chars().take(200).collect();
                    let log = &self.shared.log;
                    log.add(&format!("usrdeck: not a message: {error}: {start}"));
                }
            },
            Heard::Broken(problem) => self.end(&problem),
            Heard::Ended => {
                if let Some(mut program) = self.program.take() {
                    let ran = program.started.elapsed();
                    let status = program.collect();
                    self.broke(&reason(status), ran);
                }
            }
        }
    }

    fn receive(&mut self, mut message: FromProvider) {
        let folder = &self.launch.folder;
        // A program can only speak for itself, but the helper knows which page asked.
        if let FromProvider::Call { item, .. } = &mut message
            && !self.is_web
        {
            *item = None;
        }
        let item = match &message {
            FromProvider::Draw { item, .. }
            | FromProvider::Settings { item, .. }
            | FromProvider::Done { item }
            | FromProvider::Failed { item, .. }
            | FromProvider::Page { item, .. }
            | FromProvider::Panel { item, .. }
            | FromProvider::Call {
                item: Some(item), ..
            } => Some(item),
            FromProvider::Console(line) => Some(&line.item),
            _ => None,
        };
        // It may still draw something that was hidden a moment ago.
        let is_known = |item| {
            self.shown.contains_key(item)
                || self.watched.contains_key(item)
                || self.runs.contains_key(item)
        };
        if item.is_some_and(|item| !is_known(item)) {
            return;
        }
        // It works, so an old problem is over.
        let is_good = match message {
            FromProvider::Draw { .. } | FromProvider::State { .. } => true,
            FromProvider::Actions { .. } => self.is_own,
            _ => false,
        };
        if is_good && self.shared.info().problem.is_some() {
            self.shared.set_problem(None);
        }
        match &mut message {
            FromProvider::Actions { actions } => {
                // The names of the icons of usrdeck are right, and it has no files.
                for action in actions.iter_mut().filter(|_| !self.is_own) {
                    action.icon = icon(folder, &action.icon).unwrap_or_default();
                }
                if std::mem::take(&mut self.is_unlisted) && !self.is_needed() {
                    self.idle_at = Some(Instant::now() + LISTED);
                }
                match check_actions(&self.shared.id, std::mem::take(actions)) {
                    Ok(good) => *actions = good,
                    Err(problem) => return self.shared.set_problem(Some(problem)),
                }
            }
            FromProvider::Conditions { conditions } if !self.is_web => {
                for condition in conditions.iter_mut().filter(|_| !self.is_own) {
                    condition.icon = icon(folder, &condition.icon).unwrap_or_default();
                }
                match check_conditions(&self.shared.id, std::mem::take(conditions)) {
                    Ok(good) => *conditions = good,
                    Err(problem) => return self.shared.set_problem(Some(problem)),
                }
            }
            FromProvider::State { id, message, .. } if self.watched.contains_key(id) => {
                *message = message
                    .take()
                    .map(|text| text.chars().take(MAX_TEXT).collect());
            }
            FromProvider::Draw { .. } | FromProvider::Panel { .. } if self.is_own => {}
            FromProvider::Options(_) | FromProvider::Sky { .. } if self.is_own => {}
            FromProvider::Busy { is_on } => {
                self.is_busy = self.is_own && *is_on;
                return self.rest();
            }
            FromProvider::Draw { drawing, .. }
            | FromProvider::Panel {
                change: PanelChange::Draw { drawing },
                ..
            } => find_images(folder, drawing),
            FromProvider::Panel {
                change: PanelChange::Keys { keys: Some(keys) },
                ..
            } => {
                for key in keys {
                    find_images(folder, &mut key.drawing);
                }
            }
            FromProvider::Settings { item, settings } => {
                if let Some(ToProvider::Show { settings: old, .. }) = self.shown.get_mut(item) {
                    old.clone_from(settings);
                }
            }
            FromProvider::Failed { message, .. } => {
                *message = message.chars().take(MAX_TEXT).collect();
            }
            FromProvider::Log { message } => return self.shared.log.add(message),
            FromProvider::Call { .. } => {}
            FromProvider::Found { found, .. } => {
                let cut = |text: &mut String| *text = text.chars().take(MAX_TEXT).collect();
                found.options.truncate(MAX_OPTIONS);
                for option in &mut found.options {
                    cut(&mut option.label);
                    cut(&mut option.note);
                }
                cut(&mut found.note);
                found.problem.iter_mut().for_each(cut);
            }
            FromProvider::Answer { .. } | FromProvider::Emit { .. } if self.has_api => {}
            FromProvider::Console(line) if self.is_web => {
                line.text = line.text.chars().take(MAX_LINE).collect();
                // The code of an item is written by the user, who sees this in the editor.
                if self.shared.id != CUSTOM {
                    self.shared
                        .log
                        .add(&format!("{}: {}", line.item, line.text));
                }
            }
            // Pages have no way to use them yet.
            FromProvider::Panel { .. } | FromProvider::Flash { .. } | FromProvider::Wake { .. }
                if self.is_web =>
            {
                return;
            }
            FromProvider::Ended { id, run, error } => {
                let error = error.as_deref();
                let error = error.map(|text| text.chars().take(MAX_TEXT).collect());
                return self.end_run(&id.clone(), *run, error);
            }
            FromProvider::Page { .. }
            | FromProvider::Listed
            | FromProvider::Conditions { .. }
            | FromProvider::State { .. }
            | FromProvider::Options(_)
            | FromProvider::Sky { .. }
            | FromProvider::Answer { .. }
            | FromProvider::Emit { .. }
            | FromProvider::Console(_) => return,
            FromProvider::Done { .. }
            | FromProvider::Command { .. }
            | FromProvider::Panel { .. }
            | FromProvider::Flash { .. }
            | FromProvider::Wake { .. } => {}
        }
        self.shared.send(message);
    }
}

/// Plugins may name their pictures as they are called in their folder.
fn find_images(folder: &Path, drawing: &mut Drawing) {
    for shape in &mut drawing.shapes {
        if let Shape::Image { source, .. } = shape
            && !source.starts_with("data:")
            && !usrdeck_core::paths::is_path(source)
        {
            *source = folder.join(&*source).to_string_lossy().into_owned();
        }
    }
}
