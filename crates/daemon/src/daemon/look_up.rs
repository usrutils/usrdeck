// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Passes on what somebody types into a choice with a search. The provider finds the options, and
//! needs neither the item nor its page for that.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use serde_json::Value;
use usrdeck_core::action::{Field, FieldKind, Found};
use usrdeck_core::ipc::Outcome;
use usrdeck_core::provider::ToProvider;
use usrdeck_core::soundboard::PROVIDER;

use super::{Daemon, provider_of};

/// A plugin may have to start, and then wait for a server.
const PATIENCE: Duration = Duration::from_millis(if cfg!(test) { 400 } else { 20_000 });
const MOST_LETTERS: usize = 200;
const MOST_KNOWN: usize = 50;
const MOST_OPTIONS: usize = 50;
/// Nobody types so fast, and nothing piles up in a plugin that does not answer.
const MOST_OPEN: usize = 32;

/// Tickets for lists of sounds start here, so they are never those of `api`. JSON still has them
/// exactly.
const SOUNDS: u64 = 1 << 52;

pub(super) fn is_own(ticket: u64) -> bool {
    ticket >= SOUNDS
}

struct Waiting {
    connection: u64,
    /// Of the request.
    id: u64,
    provider: String,
    until: Instant,
}

#[derive(Default)]
pub(super) struct LookUps {
    waiting: BTreeMap<u64, Waiting>,
    last: u64,
}

impl LookUps {
    pub(super) fn due(&self) -> Option<Instant> {
        self.waiting.values().map(|waiting| waiting.until).min()
    }
}

fn is_searched(fields: &[Field], key: &str) -> bool {
    let mut fields = fields.iter();
    fields.any(|field| {
        let is_search = matches!(
            field.kind,
            FieldKind::Choice {
                search: Some(_),
                ..
            }
        );
        field.key == key && is_search
    })
}

impl Daemon {
    /// `asker` is the connection and the id of its request.
    pub(super) fn look_up(
        &mut self,
        asker: (u64, u64),
        action: String,
        key: String,
        text: String,
        known: Vec<Value>,
    ) {
        if let Err(problem) = self.pass_on(asker, action, key, text, known) {
            self.reply(asker.0, asker.1, Err(problem));
        }
    }

    fn pass_on(
        &mut self,
        (connection, id): (u64, u64),
        action: String,
        key: String,
        text: String,
        mut known: Vec<Value>,
    ) -> Result<(), String> {
        let provider = provider_of(&action).to_owned();
        let has_field = if let Some(info) = self.info(&action) {
            is_searched(&info.fields, &key)
        } else if let Some(info) = self.conditions().iter().find(|info| info.id == action) {
            is_searched(&info.fields, &key)
        } else {
            let options = self
                .plugin_list()
                .into_iter()
                .find(|info| info.id == action);
            let options = options.and_then(|info| info.options);
            options.is_some_and(|options| is_searched(&options.fields, &key))
        };
        if !has_field {
            return Err(format!("{action} has nothing to search for as {key} now"));
        }
        if text.chars().count() > MOST_LETTERS {
            return Err("the text is too long".into());
        }
        if self.look_ups.waiting.len() >= MOST_OPEN {
            return Err("too many searches are open".into());
        }
        known.truncate(MOST_KNOWN);
        self.look_ups.last += 1;
        let ticket = self.look_ups.last;
        let waiting = Waiting {
            connection,
            id,
            provider: provider.clone(),
            until: Instant::now() + PATIENCE,
        };
        self.look_ups.waiting.insert(ticket, waiting);
        let message = ToProvider::LookUp {
            id: ticket,
            action,
            key,
            text,
            known,
        };
        self.send_to(&provider, message);
        Ok(())
    }

    pub(super) fn look_for_sounds(&mut self, asker: (u64, u64), board: String) {
        let problem = if !self.has_soundboard(&board) {
            Some(format!("{board} is no soundboard that is there now"))
        } else if self.look_ups.waiting.len() >= MOST_OPEN {
            Some("too many searches are open".into())
        } else {
            None
        };
        if let Some(problem) = problem {
            self.reply(asker.0, asker.1, Err(problem));
            return;
        }
        self.look_ups.last += 1;
        let ticket = SOUNDS + self.look_ups.last;
        let waiting = Waiting {
            connection: asker.0,
            id: asker.1,
            provider: board.clone(),
            until: Instant::now() + PATIENCE,
        };
        self.look_ups.waiting.insert(ticket, waiting);
        let message = ToProvider::Ask {
            id: ticket,
            from: PROVIDER.into(),
            from_name: "Soundboard".into(),
            name: "sounds".into(),
            with: Value::Null,
        };
        self.send_to(&board, message);
    }

    pub(super) fn has_told_sounds(&mut self, provider: &str, ticket: u64, result: Outcome) {
        let waiting = self.look_ups.waiting.get(&ticket);
        if waiting.is_some_and(|waiting| waiting.provider == provider) {
            let result = match result {
                Outcome::Ok(value) => Ok(value),
                Outcome::Error(error) => Err(error),
            };
            self.end_look_up(ticket, result);
        }
    }

    /// A provider can only answer what it was asked itself.
    pub(super) fn has_found(&mut self, provider: &str, ticket: u64, mut found: Found) {
        let waiting = self.look_ups.waiting.get(&ticket);
        if waiting.is_none_or(|waiting| waiting.provider != provider) {
            return;
        }
        found.options.truncate(MOST_OPTIONS);
        let found = serde_json::to_value(found).map_err(|error| error.to_string());
        self.end_look_up(ticket, found);
    }

    fn end_look_up(&mut self, ticket: u64, result: Result<Value, String>) {
        if let Some(waiting) = self.look_ups.waiting.remove(&ticket) {
            self.reply(waiting.connection, waiting.id, result);
        }
    }

    pub(super) fn end_late_look_ups(&mut self, now: Instant) {
        let late = self
            .look_ups
            .waiting
            .iter()
            .filter_map(|(ticket, waiting)| {
                let mut workers = self.workers.iter();
                if !workers.any(|worker| worker.name == waiting.provider) {
                    Some((*ticket, "the plugin has stopped"))
                } else if waiting.until <= now {
                    Some((*ticket, "there was no answer in time"))
                } else {
                    None
                }
            });
        for (ticket, problem) in late.collect::<Vec<_>>() {
            self.end_look_up(ticket, Err(problem.into()));
        }
    }
}
