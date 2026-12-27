// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Collects what providers send. Of drawings and settings only the newest of each item counts, so
//! a provider that sends far too much costs little memory and does not hold up the others.

use std::collections::HashMap;
use std::io;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;
use usrdeck_core::action::ActionInfo;
use usrdeck_core::draw::Drawing;
use usrdeck_core::provider::{FromProvider, Outbox, PanelChange, PanelKey};

/// More messages than this in a second are dropped, for each provider, and for each page that
/// calls or writes to its console.
const LIMIT: u32 = 200;
/// The same for all pages of a provider together.
const LIMIT_OF_PAGES: u32 = 2000;
/// No deck shows that many items.
const MOST_ITEMS: usize = 1000;

type Name = String;
type ItemId = String;

#[derive(Default)]
pub struct Mail {
    pub actions: HashMap<Name, Vec<ActionInfo>>,
    pub settings: HashMap<(Name, ItemId), Value>,
    pub drawings: HashMap<(Name, ItemId), Drawing>,
    pub panels: HashMap<(Name, ItemId), Drawing>,
    pub panel_keys: HashMap<(Name, ItemId), Option<Vec<PanelKey>>>,
    /// Of tests, by their ids.
    pub states: HashMap<(Name, ItemId), (Option<bool>, Option<String>)>,
    pub others: Vec<(Name, FromProvider)>,
}

#[derive(Default)]
struct Inside {
    mail: Mail,
    /// The daemon was told and has not looked yet.
    is_told: bool,
}

#[derive(Clone, Default)]
pub struct Mailbox(Arc<Mutex<Inside>>);

impl Mailbox {
    /// `notify` is called once until the next `take`.
    pub fn start(notify: impl Fn() + Send + 'static) -> io::Result<(Self, Outbox)> {
        let mailbox = Self::default();
        let (outbox, messages) = channel();
        let copy = mailbox.clone();
        thread::Builder::new()
            .name("mailbox".into())
            .spawn(move || copy.collect(&messages, notify))?;
        Ok((mailbox, outbox))
    }

    pub fn take(&self) -> Mail {
        let mut inside = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        inside.is_told = false;
        std::mem::take(&mut inside.mail)
    }

    fn collect(&self, messages: &Receiver<(Name, FromProvider)>, notify: impl Fn()) {
        let mut rates: HashMap<Name, Rate> = HashMap::new();
        // One page that floods must not take the calls of the others with it.
        let mut pages: HashMap<Name, (Rate, HashMap<ItemId, Rate>)> = HashMap::new();
        for (name, message) in messages {
            let mut inside = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let mail = &mut inside.mail;
            match message {
                FromProvider::Draw { item, drawing } => {
                    if mail.drawings.len() < MOST_ITEMS {
                        mail.drawings.insert((name, item), drawing);
                    }
                }
                FromProvider::Panel {
                    item,
                    change: PanelChange::Draw { drawing },
                } => {
                    if mail.panels.len() < MOST_ITEMS {
                        mail.panels.insert((name, item), drawing);
                    }
                }
                FromProvider::Panel {
                    item,
                    change: PanelChange::Keys { keys },
                } => {
                    if mail.panel_keys.len() < MOST_ITEMS {
                        mail.panel_keys.insert((name, item), keys);
                    }
                }
                FromProvider::Settings { item, settings } => {
                    if mail.settings.len() < MOST_ITEMS {
                        mail.settings.insert((name, item), settings);
                    }
                }
                FromProvider::State { id, value, message } => {
                    if mail.states.len() < MOST_ITEMS {
                        mail.states.insert((name, id), (value, message));
                    }
                }
                FromProvider::Actions { actions } => {
                    mail.actions.insert(name, actions);
                }
                other => {
                    let is_allowed = match page_of(&other) {
                        Some(item) => {
                            let (all, each) = pages.entry(name.clone()).or_default();
                            if each.len() >= MOST_ITEMS {
                                each.clear();
                            }
                            let rate = each.entry(item.to_owned()).or_default();
                            rate.allows(&name, LIMIT) && all.allows(&name, LIMIT_OF_PAGES)
                        }
                        None => rates.entry(name.clone()).or_default().allows(&name, LIMIT),
                    };
                    if !is_allowed {
                        continue;
                    }
                    mail.others.push((name, other));
                }
            }
            if !std::mem::replace(&mut inside.is_told, true) {
                drop(inside);
                notify();
            }
        }
    }
}

/// The item, when the message is from its page.
fn page_of(message: &FromProvider) -> Option<&str> {
    match message {
        FromProvider::Call { item, .. } => item.as_deref(),
        FromProvider::Console(line) => Some(&line.item),
        _ => None,
    }
}

struct Rate {
    start: Instant,
    count: u32,
}

impl Default for Rate {
    fn default() -> Self {
        Self {
            start: Instant::now(),
            count: 0,
        }
    }
}

impl Rate {
    fn allows(&mut self, name: &str, limit: u32) -> bool {
        if self.start.elapsed() > Duration::from_secs(1) {
            *self = Self::default();
        }
        self.count = self.count.saturating_add(1);
        if self.count == limit + 1 {
            eprintln!("usrdeckd: {name} sends too many messages, some are dropped");
        }
        self.count <= limit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flood_leaves_the_newest_drawing() {
        let (told, wait) = channel();
        let (mailbox, outbox) = Mailbox::start(move || told.send(()).unwrap()).unwrap();
        let send = |message| outbox.send(("test".to_owned(), message)).unwrap();
        for number in 0..=50_000 {
            send(FromProvider::Draw {
                item: "a".into(),
                drawing: Drawing {
                    background: Some(number.to_string()),
                    ..Drawing::default()
                },
            });
            send(FromProvider::Log {
                message: "x".into(),
            });
        }
        send(FromProvider::Actions { actions: vec![] });

        wait.recv().unwrap();
        let mut mail = Mail::default();
        while mail.actions.is_empty() {
            let new = mailbox.take();
            mail.actions = new.actions;
            mail.drawings.extend(new.drawings);
            mail.others.extend(new.others);
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(mail.drawings.len(), 1);
        let drawing = mail.drawings.into_values().next().unwrap();
        assert_eq!(drawing.background.as_deref(), Some("50000"));
        assert!(mail.others.len() < 10_000);
    }
}
