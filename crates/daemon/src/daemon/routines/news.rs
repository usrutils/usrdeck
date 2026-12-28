// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Finds out what has happened that starts a routine.

use usrdeck_core::api::Topic;
use usrdeck_core::block::Condition;

use super::*;
use crate::schedule;

/// A deck at the last look.
#[derive(Clone, PartialEq)]
pub(super) struct Seen {
    desk: usize,
    deck: String,
    is_connected: bool,
    profile: String,
    page: String,
    is_in_standby: bool,
}

/// The part of an event with a path such as `channel.id`.
fn part<'a>(event: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(event, |value, name| match value {
        Value::Array(all) => all.get(name.parse::<usize>().ok()?),
        _ => value.get(name),
    })
}

impl Daemon {
    /// Starts all routines with such a trigger.
    fn happened(&mut self, cause: &Cause, now: Instant, is_it: impl Fn(&When) -> bool) {
        let found: Vec<(String, String)> = self
            .routines
            .enabled()
            .filter_map(|routine| {
                let mut triggers = routine.triggers.iter();
                let trigger = triggers.find(|trigger| is_it(&trigger.when))?;
                Some((routine.id.clone(), trigger.id.clone()))
            })
            .collect();
        for (id, trigger) in found {
            self.trigger(&id, &trigger, cause, now);
        }
    }

    /// Compares the decks and conditions with the last look.
    pub(super) fn notice(&mut self, now: Instant) {
        if self.routines.list.is_empty() {
            return;
        }
        let new = self.see();
        let old = self.routines.seen.replace(new.clone());
        let is_first = old.is_none();
        let old = old.unwrap_or_default();
        let cause = |desk| Cause {
            desk,
            data: &Value::Null,
            is_free: false,
        };
        if is_first {
            self.happened(&cause(None), now, |when| *when == When::Start);
        }
        let connected = |all: &[Seen], one: &Seen| {
            let mut all = all.iter();
            all.any(|own| own.is_connected && own.deck == one.deck)
        };
        for gone in old.iter().filter(|one| one.is_connected) {
            if !connected(&new, gone) {
                self.happened(&cause(None), now, |when| *when == When::DeckGone);
            }
        }
        for one in &new {
            let cause = cause(Some(one.desk));
            if one.is_connected && !connected(&old, one) {
                self.happened(&cause, now, |when| *when == When::DeckConnected);
            }
            let mut old = old.iter();
            let Some(old) = old.find(|old| (old.desk, &old.deck) == (one.desk, &one.deck)) else {
                continue;
            };
            if old.profile != one.profile {
                self.happened(&cause, now, |when| *when == When::ProfileChanged);
            }
            if (&old.profile, &old.page) != (&one.profile, &one.page) {
                self.happened(&cause, now, |when| *when == When::PageChanged);
            }
            if old.is_in_standby != one.is_in_standby {
                let wanted = match one.is_in_standby {
                    true => When::StandbyStarts,
                    false => When::StandbyEnds,
                };
                self.happened(&cause, now, |when| *when == wanted);
            }
        }
        self.notice_conditions(now);
    }

    pub(super) fn see(&self) -> Vec<Seen> {
        let desks = self.in_order().into_iter();
        let seen = desks.map(|desk| Seen {
            desk: desk.number,
            deck: desk.id.clone(),
            is_connected: desk.deck.is_some(),
            profile: desk.state.profile.clone(),
            page: self
                .page_of(desk)
                .map(|page| page.id.clone())
                .unwrap_or_default(),
            is_in_standby: self.is_in_standby(desk),
        });
        seen.collect()
    }

    /// None: unknown.
    pub(super) fn holds(&self, condition: &Condition) -> Option<bool> {
        condition.value(&|test| self.test(test).value)
    }

    fn notice_conditions(&mut self, now: Instant) {
        let mut conditions = Vec::new();
        for routine in self.routines.enabled() {
            for trigger in &routine.triggers {
                if let When::Becomes { condition } = &trigger.when
                    && let Ok(desk) = self.desk_for(routine, None)
                {
                    let ids = (routine.id.clone(), trigger.id.clone());
                    conditions.push((ids, condition.clone(), desk));
                }
            }
        }
        for ((id, trigger), condition, desk) in conditions {
            let value = self.on_desk(desk, |daemon| daemon.holds(&condition));
            // While it is unknown, the last answer counts.
            let Some(value) = value.flatten() else {
                continue;
            };
            let own = self.routines.own.entry(id.clone()).or_default();
            let old = own.known.insert(trigger.clone(), value.into());
            if value && old == Some(false.into()) {
                let cause = Cause {
                    desk: Some(desk),
                    data: &Value::Null,
                    is_free: false,
                };
                self.trigger(&id, &trigger, &cause, now);
            }
        }
    }

    /// Somebody uses the current deck. Presses by programs do not count.
    pub(in crate::daemon) fn input_for_routines(&mut self, input: Input) {
        // This one only wakes it.
        if self.routines.list.is_empty() || self.is_resting() {
            return;
        }
        let wanted = match input {
            Input::KeyDown { key } => When::Key { key },
            Input::DialDown { dial } => When::Dial { dial, turn: false },
            Input::DialTurn { dial, .. } => When::Dial { dial, turn: true },
            _ => return,
        };
        let cause = Cause {
            desk: Some(self.desk.number % standby::STANDBY),
            data: &Value::Null,
            is_free: true,
        };
        self.happened(&cause, Instant::now(), |when| *when == wanted);
    }

    /// The alarm rang, or somebody set the clock.
    pub(in crate::daemon) fn routine_times(&mut self, clock: &ZonedDateTime, now: Instant) {
        let clock = clock.with_time_zone(self.time.local.zone());
        let checked = self.routines.checked.replace(clock.timestamp());
        let Some(checked) = checked else { return };
        let cause = Cause {
            desk: None,
            data: &Value::Null,
            is_free: true,
        };
        self.happened(&cause, now, |when| schedule::is_due(checked, &clock, when));
    }

    /// Something that pages can subscribe to.
    pub(in crate::daemon) fn event_for_routines(
        &mut self,
        desk: Option<usize>,
        topic: &Topic,
        event: &Value,
    ) {
        let (name, content) = match topic {
            Topic::Plugin(_) => (event["name"].as_str(), &event["with"]),
            _ => (None, event),
        };
        let mut found = Vec::new();
        for routine in self.routines.enabled() {
            for trigger in &routine.triggers {
                let When::Event {
                    topic: own,
                    name: wanted,
                    of,
                    to,
                } = &trigger.when
                else {
                    continue;
                };
                if own != topic || wanted.as_deref().is_some_and(|own| Some(own) != name) {
                    continue;
                }
                let ids = (routine.id.clone(), trigger.id.clone());
                match of {
                    None if to.as_ref().is_none_or(|to| to == content) => found.push((ids, None)),
                    None => {}
                    Some(path) => {
                        let value = part(content, path).cloned();
                        // Another event of the same plugin may not have this part at all.
                        let value = value.or_else(|| wanted.is_some().then_some(Value::Null));
                        let is_wanted = to.is_none() || *to == value;
                        found.extend(value.map(|value| (ids, Some((value, is_wanted)))));
                    }
                }
            }
        }
        for ((id, trigger), value) in found {
            if let Some((value, is_wanted)) = value {
                let own = self.routines.own.entry(id.clone()).or_default();
                let old = own.known.insert(trigger.clone(), value.clone());
                if !is_wanted || old.is_none_or(|old| old == value) {
                    continue;
                }
            }
            let cause = Cause {
                desk: desk.map(|desk| desk % standby::STANDBY),
                data: event,
                is_free: false,
            };
            self.trigger(&id, &trigger, &cause, Instant::now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_of_events() {
        let event = json!({"channel": {"id": "7"}, "people": [{"name": "a"}], "title": null});
        assert_eq!(part(&event, "channel.id"), Some(&"7".into()));
        assert_eq!(part(&event, "people.0.name"), Some(&"a".into()));
        assert_eq!(part(&event, "title"), Some(&Value::Null));
        assert_eq!(part(&event, "channel.name"), None);
        assert_eq!(part(&event, "people.x"), None);
    }
}
