// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Native plugins and HTML widgets: programs that talk in lines of JSON.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use usrdeck_core::draw::{Drawing, Shape};
use usrdeck_core::provider::{FromProvider, ToProvider};

use crate::limits::Pauses;
use crate::manifest::{Plugin, check_actions, icon};
use crate::plugin::{Event, Handle, Shared};
use crate::program::{Heard, Launch, Program, reason};

/// A program ends when nothing of it was on the deck for this long.
pub const IDLE: Duration = Duration::from_secs(5 * 60);
const MAX_TEXT: usize = 300;

pub fn start(plugin: Plugin, shared: Shared) -> (Handle, Sender<Event>) {
    let (events, inbox) = channel();
    let id = shared.id.clone();
    let mut native = Native {
        shared,
        launch: plugin.launch,
        is_always_on: plugin.is_always_on,
        shown: BTreeMap::new(),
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

struct Native {
    shared: Shared,
    launch: Launch,
    is_always_on: bool,
    /// The `Show` of every item on the deck, with its newest settings. A program that starts
    /// again gets all of them.
    shown: BTreeMap<String, ToProvider>,
    program: Option<Program>,
    run: u64,
    pauses: Pauses,
    retry_at: Option<Instant>,
    idle_at: Option<Instant>,
    events: Sender<Event>,
}

impl Native {
    fn work(&mut self, inbox: &Receiver<Event>) {
        if self.is_always_on {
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
                for show in self.shown.values().cloned().collect::<Vec<_>>() {
                    self.write(&show);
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
        self.run += 1;
        if let Some(program) = self.program.take() {
            program.stop();
        }
        self.shared.set_running(false);
    }

    /// Starts it again after a pause, if something still needs it.
    fn broke(&mut self, problem: &str, ran: Duration) {
        self.run += 1;
        self.shared.set_running(false);
        self.shared.set_problem(Some(problem.into()));
        let pause = self.pauses.next(ran);
        if self.is_always_on || !self.shown.is_empty() {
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
        match &message {
            ToProvider::Show { item, .. } => {
                self.shown.insert(item.clone(), message.clone());
                self.idle_at = None;
                if self.program.is_none() {
                    // The start sends it. After a crash it waits for the end of the pause.
                    if self.retry_at.is_none() {
                        self.start();
                    }
                    return;
                }
            }
            ToProvider::Hide { item } => {
                if self.shown.remove(item).is_none() {
                    return;
                }
                if self.shown.is_empty() && !self.is_always_on {
                    self.retry_at = None;
                    self.idle_at = self.program.is_some().then(|| Instant::now() + IDLE);
                }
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
        let item = match &message {
            FromProvider::Draw { item, .. }
            | FromProvider::Settings { item, .. }
            | FromProvider::Done { item }
            | FromProvider::Failed { item, .. }
            | FromProvider::Page { item, .. } => Some(item),
            _ => None,
        };
        // It may still draw something that was hidden a moment ago.
        if item.is_some_and(|item| !self.shown.contains_key(item)) {
            return;
        }
        // It works, so an old problem is over.
        if matches!(message, FromProvider::Draw { .. }) && self.shared.info().problem.is_some() {
            self.shared.set_problem(None);
        }
        match &mut message {
            FromProvider::Actions { actions } => {
                for action in actions.iter_mut() {
                    action.icon = icon(folder, &action.icon).unwrap_or_default();
                }
                match check_actions(&self.shared.id, std::mem::take(actions)) {
                    Ok(good) => *actions = good,
                    Err(problem) => return self.shared.set_problem(Some(problem)),
                }
            }
            FromProvider::Draw { drawing, .. } => find_images(folder, drawing),
            FromProvider::Settings { item, settings } => {
                if let Some(ToProvider::Show { settings: old, .. }) = self.shown.get_mut(item) {
                    old.clone_from(settings);
                }
            }
            FromProvider::Failed { message, .. } => {
                *message = message.chars().take(MAX_TEXT).collect();
            }
            FromProvider::Log { message } => return self.shared.log.add(message),
            FromProvider::Page { .. }
            | FromProvider::Options(_)
            | FromProvider::Call { .. }
            | FromProvider::Answer { .. }
            | FromProvider::Emit { .. }
            | FromProvider::Console(_) => return,
            FromProvider::Done { .. } | FromProvider::Command { .. } => {}
        }
        self.shared.send(message);
    }
}

/// Plugins may name their pictures as they are called in their folder.
fn find_images(folder: &Path, drawing: &mut Drawing) {
    for shape in &mut drawing.shapes {
        if let Shape::Image { source, .. } = shape
            && !source.starts_with("data:")
            && !source.starts_with('/')
        {
            *source = folder.join(&*source).to_string_lossy().into_owned();
        }
    }
}
