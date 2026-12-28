// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The list of routines: saving, deleting, and what programs on the socket are told.

use usrdeck_core::api::Topic;
use usrdeck_core::grant::{CodeState, wants_of};
use usrdeck_core::routine::{MOST_ROUTINES, TopicInfo, Trigger};

use super::*;
use crate::schedule;

/// How a plugin marks the events among the things that it offers.
const EVENT: &str = "Event: ";

impl Daemon {
    pub(in crate::daemon) fn routines(&self) -> &[Routine] {
        &self.routines.list
    }

    pub(super) fn save_routines(&self, list: &[Routine]) -> Result<(), String> {
        let all = routine::Routines {
            routines: list.to_vec(),
        };
        let path = &self.routines.path;
        let saved = ROUTINES.save(path, &all);
        saved.map_err(|error| format!("cannot save {}: {error}", path.display()))
    }

    pub(in crate::daemon) fn save_routine(&mut self, mut routine: Routine) -> Result<(), String> {
        routine.check()?;
        let is_used = |id: &str| self.store.item(id).is_some() || self.store.test(id).is_some();
        let others = self.routines.list.iter().filter(|own| own.id != routine.id);
        let is_known = others.clone().count() < self.routines.list.len();
        if !is_known && self.routines.list.len() >= MOST_ROUTINES {
            return Err(format!("there can be {MOST_ROUTINES} routines"));
        }
        if is_used(&routine.id) || routine.tests().any(|test| is_used(&test.id)) {
            return Err("an id of the routine is in use already".into());
        }
        let mut tests = others.flat_map(Routine::tests);
        if tests.any(|other| routine.tests().any(|test| test.id == other.id)) {
            return Err("a condition has the id of one in another routine".into());
        }
        drop(tests);
        // Only `save_script` changes code, so an old copy does no harm.
        if let Some(old) = self.routines.get(&routine.id)
            && matches!(
                (&old.does, &routine.does),
                (Does::Script { .. }, Does::Script { .. })
            )
        {
            routine.does = old.does.clone();
        }
        self.replace_routine(routine)
    }

    fn replace_routine(&mut self, routine: Routine) -> Result<(), String> {
        // Times until now are for the old one.
        self.routine_times(&ZonedDateTime::now(), Instant::now());
        let mut list = self.routines.list.clone();
        let id = routine.id.clone();
        let old = list.iter().position(|own| own.id == id);
        let is_on = routine.on;
        // Triggers that are the same and were on go on from what they know.
        let mut kept = BTreeSet::new();
        match old {
            Some(old) => {
                let old = std::mem::replace(&mut list[old], routine.clone());
                let is_same = |own: &&Trigger| old.on && is_on && old.triggers.contains(own);
                let same = routine.triggers.iter().filter(is_same);
                kept.extend(same.map(|trigger| trigger.id.clone()));
            }
            None => list.push(routine),
        }
        self.save_routines(&list)?;
        if self.routines.list.is_empty() {
            // The first look is not about what was open an hour ago.
            self.routines.seen = Some(self.see());
        }
        let own = self.routines.own.entry(id).or_default();
        own.problem = None;
        own.known.retain(|trigger, _| kept.contains(trigger));
        if !is_on {
            own.waiting.take_if(|start| start.trigger.is_some());
        }
        self.routines.list = list;
        self.routines_changed();
        Ok(())
    }

    pub(in crate::daemon) fn delete_routine(&mut self, id: &str) -> Result<(), String> {
        let mut list = self.routines.list.clone();
        list.retain(|routine| routine.id != id);
        if list.len() == self.routines.list.len() {
            return Err(format!("there is no routine {id}"));
        }
        self.save_routines(&list)?;
        let _ = self.stop_routine(id);
        self.routines.list = list;
        self.routines.own.remove(id);
        let result = self.grants.remove(SubjectKind::Routine, id);
        self.routines_changed();
        result
    }

    /// See `Daemon::save_code`.
    pub(in crate::daemon) fn save_script(
        &mut self,
        id: &str,
        settings: &Value,
    ) -> Result<CodeState, String> {
        let old = self.routines.get(id).ok_or("this routine is gone")?.clone();
        let (old_hash, granted) = self.pass_of_routine(&old).ok_or("it has no script")?;
        let js = settings.get("js").and_then(Value::as_str);
        let does = Does::Script {
            js: js.ok_or("the settings have no js")?.to_owned(),
            wants: wants_of(settings),
        };
        let new = Routine { does, ..old };
        new.check()?;
        let (hash, _) = self.pass_of_routine(&new).ok_or("it has no script")?;
        if let (Some(granted), Does::Script { wants, .. }) = (granted, &new.does)
            && hash != old_hash
        {
            let kept = granted.into_iter().filter(|one| wants.contains(one));
            self.grants.set(SubjectKind::Routine, id, &hash, kept)?;
        }
        self.replace_routine(new.clone())?;
        self.state_of_script(&new).ok_or("it has no script".into())
    }

    fn state_of_script(&self, routine: &Routine) -> Option<CodeState> {
        let (hash, granted) = self.pass_of_routine(routine)?;
        Some(CodeState {
            subject: routine.id.clone(),
            kind: SubjectKind::Routine,
            name: routine.name.clone(),
            profile: None,
            hash,
            wants: wants_of(&routine.does.settings()?),
            granted,
        })
    }

    pub(in crate::daemon) fn scripts(&self) -> Vec<CodeState> {
        let list = self.routines.list.iter();
        list.filter_map(|routine| self.state_of_script(routine))
            .collect()
    }

    pub(in crate::daemon) fn routines_changed(&mut self) {
        self.are_watches_outdated = true;
        self.api.routine_topics = self.routines.topics().cloned().collect();
        self.wait_for_routine();
        self.tell(&Told::Routines(self.routines.list.clone()));
        self.tell_code();
    }

    /// Sets the alarm for the next time of a routine.
    pub(in crate::daemon) fn wait_for_routine(&mut self) {
        let clock = ZonedDateTime::now().with_time_zone(self.time.local.zone());
        let checked = *self.routines.checked.get_or_insert(clock.timestamp());
        let triggers = self.routines.enabled().flat_map(|own| &own.triggers);
        // Not from now on: a time can have come since the last look.
        let next = triggers
            .filter_map(|trigger| schedule::next_unseen(checked, &clock, &trigger.when))
            .min();
        if next.is_some() && self.routines.alarm.is_none() {
            let events = self.events.clone();
            let ring = move || events.send(Event::Time).is_ok();
            self.routines.alarm = Some(Alarm::start(ring));
        }
        if let Some(alarm) = &self.routines.alarm {
            alarm.set(next.as_ref().and_then(schedule::for_alarm));
        }
    }

    pub(in crate::daemon) fn routine_states(&mut self) -> Vec<RoutineState> {
        let clock = ZonedDateTime::now().with_time_zone(self.time.local.zone());
        let list = self.routines.list.clone();
        let states = list.iter().map(|routine| {
            let own = self.routines.own.get(&routine.id);
            let next = next_time(routine, &clock).filter(|_| routine.on);
            let desk = self.desk_for(routine, None);
            let mut problem = own.and_then(|own| own.problem.clone());
            let is_script = matches!(routine.does, Does::Script { .. });
            if is_script && !self.routines.has_scripts {
                problem = Some(NO_SCRIPTS.into());
            } else if self.is_forbidden(routine) {
                problem = Some("its script is not allowed yet".into());
            } else if let Some(error) = desk.as_ref().err().filter(|_| routine.on) {
                problem = problem.or(Some(error.clone()));
            }
            let mut state = RoutineState {
                id: routine.id.clone(),
                is_running: own.is_some_and(|own| own.run.is_some()),
                last: own.and_then(|own| own.last.clone()),
                next: next.map(|time| time.timestamp().as_millisecond()),
                problem,
                tests: Vec::new(),
            };
            if routine.on {
                let desk = desk.unwrap_or_else(|_| self.first().number);
                let tests = self.on_desk(desk, |daemon| {
                    routine.tests().map(|test| daemon.test(test)).collect()
                });
                state.tests = tests.unwrap_or_default();
            }
            state
        });
        states.collect()
    }

    /// Only what is new.
    pub(super) fn tell_routine_states(&mut self) {
        if !self.connections.values().any(|one| one.is_subscribed) {
            return;
        }
        for state in self.routine_states() {
            let own = self.routines.own.entry(state.id.clone()).or_default();
            if own.told.as_ref() != Some(&state) {
                own.told = Some(state.clone());
                self.tell(&Told::Routine(state));
            }
        }
    }

    pub(in crate::daemon) fn topics(&self) -> Vec<TopicInfo> {
        let plain = |topic, name: &str, parts: &[(&str, &str)]| TopicInfo {
            topic,
            name: name.into(),
            names: Vec::new(),
            parts: owned(parts),
        };
        let song = [
            ("title", "Title"),
            ("artist", "Artist"),
            ("album", "Album"),
            ("is_playing", "Playing or paused"),
        ];
        let call = [
            ("channel.id", "Voice channel"),
            ("muted", "Muted or not"),
            ("deafened", "Deafened or not"),
            ("connected", "Discord is connected"),
        ];
        let mut all = vec![
            plain(Topic::Player, "Media player", &song),
            plain(Topic::Sound, "Volume", &[]),
            plain(Topic::Profiles, "Profiles and settings", &[]),
        ];
        for info in self.plugin_list() {
            if info.removed || info.apis.is_empty() {
                continue;
            }
            let events = info.apis.iter().filter_map(|api| {
                let note = api.note.strip_prefix(EVENT)?;
                Some((api.name.as_str(), note))
            });
            let names: Vec<_> = events.collect();
            let parts: &[_] = match info.id.as_str() {
                "spotify" | "tidal" => &song,
                "discord" => &call,
                _ => &[],
            };
            all.push(TopicInfo {
                names: owned(&names),
                ..plain(Topic::Plugin(info.id), &info.name, parts)
            });
        }
        all
    }
}

fn owned(list: &[(&str, &str)]) -> Vec<(String, String)> {
    let list = list.iter();
    list.map(|(value, text)| ((*value).into(), (*text).into()))
        .collect()
}

fn next_time(routine: &Routine, clock: &ZonedDateTime) -> Option<ZonedDateTime> {
    let triggers = routine.triggers.iter();
    let times = triggers.filter_map(|trigger| schedule::next(clock, &trigger.when));
    times.min()
}
