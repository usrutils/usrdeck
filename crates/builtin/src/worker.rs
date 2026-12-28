// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What the providers share: a thread that sleeps until something happens, and the way back to
//! the daemon.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;

use serde_json::Value;
use usrdeck_core::action::ActionInfo;
use usrdeck_core::draw::Drawing;
use usrdeck_core::ipc::Outcome;
use usrdeck_core::provider::{Command, FromProvider, Outbox, Provider, ToProvider};

/// What wakes the thread of a provider. `E` is for its own events.
pub enum Event<E> {
    Host(Box<ToProvider>),
    Own(E),
    Stop,
}

/// Passes the messages of the daemon on to a thread.
pub struct Worker<E> {
    name: &'static str,
    events: Sender<Event<E>>,
    thread: Option<JoinHandle<()>>,
}

impl<E: Send + 'static> Worker<E> {
    pub fn start(
        name: &'static str,
        run: impl FnOnce(Receiver<Event<E>>, Sender<Event<E>>) + Send + 'static,
    ) -> Self {
        let (events, inbox) = channel();
        let own = events.clone();
        Self {
            name,
            events,
            thread: spawn(name, move || run(inbox, own)),
        }
    }
}

impl<E: Send + 'static> Provider for Worker<E> {
    fn name(&self) -> &str {
        self.name
    }

    fn handle(&mut self, message: ToProvider) {
        let _ = self.events.send(Event::Host(Box::new(message)));
    }

    fn stop(&mut self) {
        let _ = self.events.send(Event::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Tells the connections of a provider apart. News wait in a queue, so the last words of a
/// connection that was given up can come when the next one is there already.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Number(u64);

impl Number {
    pub fn next() -> Self {
        static LAST: AtomicU64 = AtomicU64::new(0);
        Self(LAST.fetch_add(1, Ordering::Relaxed))
    }
}

/// None when the system has no threads left. The provider is silent then, the daemon goes on.
pub fn spawn(name: &str, run: impl FnOnce() + Send + 'static) -> Option<JoinHandle<()>> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(run)
        .ok()
}

/// Sends messages to the daemon, and drawings only when they changed.
pub struct Out {
    provider: &'static str,
    outbox: Outbox,
    drawn: RefCell<HashMap<String, Drawing>>,
    listed: RefCell<Vec<ActionInfo>>,
}

impl Clone for Out {
    /// For another thread. It draws nothing, so it starts without drawings.
    fn clone(&self) -> Self {
        Self::new(self.provider, self.outbox.clone())
    }
}

impl Out {
    pub fn new(provider: &'static str, outbox: Outbox) -> Self {
        Self {
            provider,
            outbox,
            drawn: RefCell::default(),
            listed: RefCell::default(),
        }
    }

    pub fn send(&self, message: FromProvider) {
        let _ = self.outbox.send((self.provider.into(), message));
    }

    pub fn draw(&self, item: &str, drawing: Drawing) {
        let mut drawn = self.drawn.borrow_mut();
        if drawn.get(item) == Some(&drawing) {
            return;
        }
        drawn.insert(item.into(), drawing.clone());
        self.send(FromProvider::Draw {
            item: item.into(),
            drawing,
        });
    }

    /// The daemon forgets the picture of a hidden item, so the next one has to be sent.
    pub fn forget(&self, item: &str) {
        self.drawn.borrow_mut().remove(item);
    }

    pub fn actions(&self, actions: Vec<ActionInfo>) {
        if *self.listed.borrow() == actions {
            return;
        }
        self.listed.replace(actions.clone());
        self.send(FromProvider::Actions { actions });
    }

    pub fn done(&self, item: &str) {
        self.send(FromProvider::Done { item: item.into() });
    }

    pub fn failed(&self, item: &str, message: impl Into<String>) {
        self.send(FromProvider::Failed {
            item: item.into(),
            message: message.into(),
        });
    }

    pub fn result(&self, item: &str, result: Result<(), String>) {
        if let Err(message) = result {
            self.failed(item, message);
        }
    }

    /// To `ToProvider::Ask`.
    pub fn answer(&self, id: u64, result: Result<Value, String>) {
        let result = match result {
            Ok(value) => Outcome::Ok(value),
            Err(message) => Outcome::Error(message),
        };
        self.send(FromProvider::Answer { id, result });
    }

    /// Tells those who listen to this plugin.
    pub fn emit(&self, name: &str, with: Value) {
        self.send(FromProvider::Emit {
            name: name.into(),
            with,
        });
    }

    pub fn command(&self, command: Command) {
        self.send(FromProvider::Command { command });
    }

    pub fn log(&self, message: impl Into<String>) {
        self.send(FromProvider::Log {
            message: message.into(),
        });
    }
}

/// Reads settings. Missing or odd values become the default, as in `Field::default`.
pub fn text<'a>(settings: &'a Value, key: &str, default: &'a str) -> &'a str {
    settings.get(key).and_then(Value::as_str).unwrap_or(default)
}

/// Also takes numbers that were typed as text.
pub fn number(settings: &Value, key: &str, default: f64) -> f64 {
    let value = settings.get(key);
    value
        .and_then(Value::as_f64)
        .or_else(|| value?.as_str()?.trim().parse().ok())
        .filter(|number| number.is_finite())
        .unwrap_or(default)
}

pub fn switch(settings: &Value, key: &str, default: bool) -> bool {
    settings
        .get(key)
        .and_then(Value::as_bool)
        .unwrap_or(default)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn odd_settings_become_the_default() {
        let settings = json!({"a": "5", "b": null, "c": 7, "d": "x"});
        assert_eq!(number(&settings, "a", 1.0), 5.0);
        assert_eq!(number(&settings, "b", 1.0), 1.0);
        assert_eq!(number(&settings, "d", 1.0), 1.0);
        assert_eq!(text(&settings, "c", "x"), "x");
        assert!(switch(&Value::Null, "a", true));
    }

    #[test]
    fn a_drawing_is_sent_once() {
        let (outbox, inbox) = channel();
        let out = Out::new("test", outbox);
        out.draw("a", Drawing::default());
        out.draw("a", Drawing::default());
        assert_eq!(inbox.try_iter().count(), 1);
        out.forget("a");
        out.draw("a", Drawing::default());
        assert_eq!(inbox.try_iter().count(), 1);
    }
}
