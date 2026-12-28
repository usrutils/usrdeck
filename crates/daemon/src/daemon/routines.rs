// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Runs routines: one run of each at a time, and one more start may wait for its end.
//!
//! No routine starts itself. While it does something, `Api::cause` has its id and those that led
//! to it, and what happens because of that starts none of them.

mod news;
mod own;

use jiff::Timestamp;
use serde_json::json;
use usrdeck_builtin::signal::Alarm;
use usrdeck_core::api;
use usrdeck_core::file::Problem;
use usrdeck_core::file::kinds::ROUTINES;
use usrdeck_core::grant::{Permission, SubjectKind, hash_item};
use usrdeck_core::routine::{
    self, Does, LONGEST_RUN, LastRun, MOST_FAILURES, MOST_STARTS, Routine, RoutineState, Step, When,
};

use self::news::Seen;
use super::*;
use crate::services::Order;

/// The helper cannot run scripts of routines yet. To let them run, remove this, `NO_SCRIPTS` and
/// what uses `Routines::has_scripts`. The tests play the helper themselves.
const HAS_SCRIPTS: bool = cfg!(test);
const NO_SCRIPTS: &str = "Scripts do not work in this version yet";
/// The provider that runs JavaScript.
pub(super) const WEB: &str = "web";
const RUN: Duration = Duration::from_secs(LONGEST_RUN);
const MINUTE: Duration = Duration::from_secs(60);
/// What an action or a program does can take this long to show. Until then it starts nothing that
/// started the action.
const ECHO: Duration = Duration::from_secs(2);
/// Plugins and decks have this long after the start before the first routine runs.
const FIRST: Duration = Duration::from_secs(5);
/// Services answer to nobody with this number.
const NOBODY: u64 = 0;

#[derive(Default)]
pub(super) struct Routines {
    path: PathBuf,
    list: Vec<Routine>,
    own: HashMap<String, Own>,
    /// None until a routine has a time.
    alarm: Option<Alarm>,
    /// Times up to here are done.
    checked: Option<Timestamp>,
    /// What was open at the last look. None: nobody has looked.
    seen: Option<Vec<Seen>>,
    /// Nothing runs before.
    ready_at: Option<Instant>,
    is_ready: bool,
    next: u64,
    pub(super) has_scripts: bool,
}

/// What the daemon remembers about a routine.
#[derive(Default)]
struct Own {
    run: Option<Run>,
    waiting: Option<Start>,
    /// In the last minute.
    starts: Vec<Instant>,
    failures: u32,
    last: Option<LastRun>,
    problem: Option<String>,
    /// By the ids of triggers: what the condition said, or the part of the event.
    known: HashMap<String, Value>,
    /// What it did may still have an effect until then.
    echo: Option<Instant>,
    /// It pressed keys, which may have its own action on them.
    pressed: Option<Instant>,
    told: Option<RoutineState>,
}

struct Start {
    /// None: by hand.
    trigger: Option<String>,
    desk: usize,
    /// For the script.
    event: Value,
    /// The routines that led to this one.
    chain: BTreeSet<String>,
}

struct Run {
    number: u64,
    until: Instant,
    desk: usize,
    chain: BTreeSet<String>,
    work: Work,
}

enum Work {
    /// Those that are left, and when they go on.
    Steps(std::vec::IntoIter<Step>, Instant),
    Script,
}

/// Something that can start a routine.
struct Cause<'a> {
    desk: Option<usize>,
    data: &'a Value,
    /// By a person or the clock, so it is no effect of a routine.
    is_free: bool,
}

impl Routines {
    /// `settings` is a file in the same folder.
    pub(super) fn load(settings: &std::path::Path) -> Self {
        let path = settings.with_file_name("routines.json");
        let loaded = ROUTINES.load::<routine::Routines>(&path);
        let mut list = loaded.map(|all| all.routines).unwrap_or_else(|problem| {
            if problem != Problem::Missing {
                crate::settings::report(&path, &problem);
            }
            Vec::new()
        });
        let mut own = HashMap::new();
        for routine in &mut list {
            // Somebody wrote it by hand.
            if let Err(problem) = routine.check() {
                eprintln!("usrdeckd: the routine {}: {problem}", routine.name);
                routine.on = false;
                let problem = Some(problem);
                let known = Own {
                    problem,
                    ..Own::default()
                };
                own.insert(routine.id.clone(), known);
            }
        }
        let mut ids = BTreeSet::new();
        list.retain(|routine| ids.insert(routine.id.clone()));
        Self {
            path,
            list,
            own,
            has_scripts: HAS_SCRIPTS,
            ..Self::default()
        }
    }

    fn get(&self, id: &str) -> Option<&Routine> {
        self.list.iter().find(|routine| routine.id == id)
    }

    fn enabled(&self) -> impl Iterator<Item = &Routine> {
        self.list.iter().filter(|routine| routine.on)
    }

    /// Tests that have to be watched.
    pub(super) fn tests(&self) -> impl Iterator<Item = &usrdeck_core::block::Test> {
        self.enabled().flat_map(Routine::tests)
    }

    pub(super) fn topics(&self) -> impl Iterator<Item = &api::Topic> {
        let triggers = self.enabled().flat_map(|routine| &routine.triggers);
        triggers.filter_map(|trigger| match &trigger.when {
            When::Event { topic, .. } => Some(topic),
            _ => None,
        })
    }

    fn run(&self, id: &str) -> Option<&Run> {
        self.own.get(id)?.run.as_ref()
    }

    /// The deck of a script that runs now.
    pub(super) fn desk_of(&self, id: &str) -> Option<usize> {
        let run = self.run(id)?;
        matches!(run.work, Work::Script).then_some(run.desk)
    }

    pub(super) fn due(&self) -> Option<Instant> {
        let own = self.own.values();
        let mut has_waiting = false;
        let times: Vec<Instant> = own
            .filter_map(|own| {
                has_waiting |= own.waiting.is_some();
                let run = own.run.as_ref()?;
                Some(match run.work {
                    Work::Steps(_, at) => at.min(run.until),
                    Work::Script => run.until,
                })
            })
            .collect();
        let ready = self.ready_at.filter(|_| has_waiting && !self.is_ready);
        times.into_iter().chain(ready).min()
    }
}

impl Daemon {
    pub(super) fn do_what_is_due_for_routines(&mut self, now: Instant) {
        if self.routines.list.is_empty() {
            return;
        }
        self.notice(now);
        self.end_late_runs(now);
        self.go_on_with_steps(now);
        self.begin_waiting(now);
        self.tell_routine_states();
    }

    fn is_ready_for_routines(&mut self, now: Instant) -> bool {
        if self.routines.is_ready {
            return true;
        }
        let ready_at = *self.routines.ready_at.get_or_insert(now + FIRST);
        let has_deck = self.in_order().iter().any(|desk| desk.deck.is_some());
        let are_ready = self.workers.iter().all(Worker::is_ready);
        self.routines.is_ready = now >= ready_at || (has_deck && are_ready);
        self.routines.is_ready
    }

    /// The desk that a routine is about. Err: its deck is not there.
    fn desk_for(&self, routine: &Routine, wanted: Option<usize>) -> Result<usize, String> {
        let Some(id) = &routine.deck else {
            return Ok(wanted.unwrap_or_else(|| self.first().number));
        };
        let desks = self.in_order().into_iter();
        let mut desks = desks.filter(|desk| desk.deck.is_some() && desk.id == *id);
        let desk = desks.next().ok_or("its deck is not connected")?;
        Ok(desk.number)
    }

    /// The hash of the script, and what the user allowed it. None: it has none.
    pub(super) fn pass_of_routine(
        &self,
        routine: &Routine,
    ) -> Option<(String, Option<Vec<Permission>>)> {
        let Does::Script { js, .. } = &routine.does else {
            return None;
        };
        let hash = hash_item(&routine.id, &routine.does.settings()?);
        let granted = self.grants.get(SubjectKind::Routine, &routine.id, &hash);
        // Without any code there is nothing to ask about.
        let granted = granted.or_else(|| js.trim().is_empty().then(Vec::new));
        Some((hash, granted))
    }

    fn is_forbidden(&self, routine: &Routine) -> bool {
        let pass = self.pass_of_routine(routine);
        pass.is_some_and(|(_, granted)| granted.is_none())
    }

    /// Something happened that can start this routine.
    fn trigger(&mut self, id: &str, trigger: &str, cause: &Cause, now: Instant) {
        let Some(routine) = self.routines.get(id).cloned() else {
            return;
        };
        let mut chain = self.api.cause.clone();
        if !cause.is_free {
            for (other, own) in &self.routines.own {
                if own.echo.is_some_and(|echo| now < echo) {
                    chain.insert(other.clone());
                }
            }
        }
        if chain.contains(id) || self.is_forbidden(&routine) {
            return;
        }
        let Ok(desk) = self.desk_for(&routine, cause.desk) else {
            return;
        };
        // It is about another deck.
        if cause.desk.is_some_and(|own| own != desk) {
            return;
        }
        if let Some(condition) = &routine.only_if
            && self.on_desk(desk, |daemon| daemon.holds(condition)) != Some(Some(true))
        {
            return;
        }
        let own = self.routines.own.entry(id.to_owned()).or_default();
        own.starts.retain(|start| *start + MINUTE > now);
        if own.starts.len() >= MOST_STARTS {
            own.problem = Some(format!(
                "it was started more than {MOST_STARTS} times in a minute, some are left out"
            ));
            return;
        }
        own.starts.push(now);
        let when = routine.triggers.iter().find(|own| own.id == trigger);
        let when = when.map(|trigger| json!(trigger.when)["when"].clone());
        own.waiting = Some(Start {
            trigger: Some(trigger.to_owned()),
            desk,
            event: json!({"when": when, "trigger": trigger, "data": cause.data}),
            chain,
        });
    }

    fn on_desk<T>(&mut self, desk: usize, work: impl FnOnce(&mut Self) -> T) -> Option<T> {
        let current = self.desk.number;
        if !self.turn_to(desk) {
            return None;
        }
        let result = work(self);
        self.turn_to(current);
        Some(result)
    }

    /// Somebody wants it now. `wanted` is its id or name.
    pub(super) fn run_by_hand(&mut self, wanted: &str) -> Result<(), String> {
        let id = self.id_of_routine(wanted)?;
        let desk = self.desk.number % standby::STANDBY;
        self.start_by_hand(&id, desk, BTreeSet::new())
    }

    /// From an action or a script.
    pub(super) fn run_by_command(&mut self, id: &str) -> Result<(), String> {
        let now = Instant::now();
        let id = self.id_of_routine(id)?;
        let chain = self.api.cause.clone();
        let desk = self.desk.number % standby::STANDBY;
        let own = self.routines.own.entry(id.clone()).or_default();
        if chain.contains(&id) || own.pressed.is_some_and(|until| now < until) {
            return Err("a routine cannot start itself".into());
        }
        own.starts.retain(|start| *start + MINUTE > now);
        if own.starts.len() >= MOST_STARTS {
            return Err("this routine was started too often in the last minute".into());
        }
        own.starts.push(now);
        self.start_by_hand(&id, desk, chain)
    }

    fn id_of_routine(&self, wanted: &str) -> Result<String, String> {
        if self.routines.get(wanted).is_some() {
            return Ok(wanted.to_owned());
        }
        let wanted_name = wanted.to_lowercase();
        let list = self.routines.list.iter();
        let mut named = list.filter(|routine| routine.name.to_lowercase() == wanted_name);
        match (named.next(), named.next()) {
            (Some(routine), None) => Ok(routine.id.clone()),
            (Some(_), Some(_)) => Err(format!("there are several routines called {wanted}")),
            _ => Err(format!("there is no routine {wanted}")),
        }
    }

    fn start_by_hand(
        &mut self,
        id: &str,
        desk: usize,
        chain: BTreeSet<String>,
    ) -> Result<(), String> {
        let routine = self.routines.get(id).ok_or("this routine is gone")?.clone();
        routine.check()?;
        if !self.routines.has_scripts && matches!(routine.does, Does::Script { .. }) {
            return Err(NO_SCRIPTS.into());
        }
        if self.is_forbidden(&routine) {
            return Err(format!("the script of {} is not allowed yet", routine.name));
        }
        let desk = self.desk_for(&routine, Some(desk))?;
        let own = self.routines.own.entry(id.to_owned()).or_default();
        own.waiting = Some(Start {
            trigger: None,
            desk,
            event: json!({"when": null, "trigger": null, "data": null}),
            chain,
        });
        Ok(())
    }

    fn begin_waiting(&mut self, now: Instant) {
        let own = self.routines.own.iter();
        let ids: Vec<String> = own
            .filter(|(_, own)| own.waiting.is_some() && own.run.is_none())
            .map(|(id, _)| id.clone())
            .collect();
        if ids.is_empty() || !self.is_ready_for_routines(now) {
            return;
        }
        for id in ids {
            let own = self.routines.own.get_mut(&id);
            let start = own.and_then(|own| own.waiting.take());
            if let Some((start, routine)) = start.zip(self.routines.get(&id).cloned()) {
                self.begin(&routine, start, now);
            }
        }
        self.go_on_with_steps(now);
    }

    fn begin(&mut self, routine: &Routine, start: Start, now: Instant) {
        let id = &routine.id;
        self.routines.next += 1;
        let number = self.routines.next;
        let work = match &routine.does {
            Does::Actions { steps } => Work::Steps(steps.clone().into_iter(), now),
            Does::Script { .. } => Work::Script,
        };
        let own = self.routines.own.entry(id.clone()).or_default();
        own.last = Some(LastRun {
            at: Timestamp::now().as_millisecond(),
            trigger: start.trigger,
            error: None,
        });
        own.problem = None;
        let mut chain = start.chain;
        chain.insert(id.clone());
        own.run = Some(Run {
            number,
            until: now + RUN,
            desk: start.desk,
            chain,
            work,
        });
        if let Some((hash, granted)) = self.pass_of_routine(routine) {
            let mut event = start.event;
            let desks = self.in_order().into_iter();
            let mut desks = desks.filter(|desk| desk.number == start.desk);
            event["deck"] = json!(
                desks
                    .next()
                    .and_then(|desk| desk.deck.as_ref())
                    .map(|d| &d.id)
            );
            self.send_script(routine, number, hash, granted, event);
        }
    }

    fn send_script(
        &mut self,
        routine: &Routine,
        run: u64,
        hash: String,
        granted: Option<Vec<Permission>>,
        mut event: Value,
    ) {
        if !self.routines.has_scripts {
            return self.end_run(&routine.id, Some(NO_SCRIPTS), false);
        }
        let Some(permissions) = granted else {
            return self.end_run(&routine.id, Some("the script is not allowed yet"), false);
        };
        if !self.workers.iter().any(|worker| worker.name == WEB) {
            let problem = "the part of usrdeck that runs JavaScript is not running";
            return self.end_run(&routine.id, Some(problem), false);
        }
        // It learns no more from its start than from a subscription.
        let trigger = event["trigger"].as_str().unwrap_or_default();
        let trigger = routine.triggers.iter().find(|own| own.id == trigger);
        if let Some(When::Event { topic, .. }) = trigger.map(|trigger| &trigger.when)
            && topic
                .needs()
                .is_some_and(|needed| !permissions.contains(&needed))
        {
            event["data"] = Value::Null;
        }
        let granted = ToProvider::Granted {
            item: Some(routine.id.clone()),
            hash,
            permissions,
        };
        self.send_as_is(WEB, granted);
        let message = ToProvider::Run {
            id: routine.id.clone(),
            run,
            settings: routine.does.settings().unwrap_or_default(),
            event,
        };
        self.send_as_is(WEB, message);
    }

    /// Does something for a routine, so that its effects do not start it again.
    pub(super) fn as_routine<T>(&mut self, id: &str, work: impl FnOnce(&mut Self) -> T) -> T {
        let now = Instant::now();
        // What happened before is not its doing.
        self.notice(now);
        let chain = self.routines.run(id).map(|run| run.chain.clone());
        let old = std::mem::replace(&mut self.api.cause, chain.unwrap_or_default());
        let result = work(self);
        self.notice(now);
        self.api.cause = old;
        result
    }

    /// The effects of this call of a script come later, from somewhere else.
    pub(super) fn note_echo(&mut self, id: &str, call: &api::Call) {
        let has_echo = matches!(
            call,
            api::Call::Input(_)
                | api::Call::RunAction { .. }
                | api::Call::Run { .. }
                | api::Call::Open { .. }
                | api::Call::PlayerDo(_)
                | api::Call::SetSound { .. }
                | api::Call::Ask { .. }
        );
        let until = Some(Instant::now() + ECHO);
        if let Some(own) = self.routines.own.get_mut(id).filter(|_| has_echo) {
            own.echo = until;
            if matches!(call, api::Call::Input(_)) {
                own.pressed = until;
            }
        }
    }

    fn go_on_with_steps(&mut self, now: Instant) {
        let own = self.routines.own.iter();
        let ids: Vec<String> = own
            .filter(|(_, own)| {
                let work = own.run.as_ref().map(|run| &run.work);
                matches!(work, Some(Work::Steps(_, at)) if *at <= now)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            self.go_on(&id, now);
        }
    }

    fn go_on(&mut self, id: &str, now: Instant) {
        loop {
            let own = self.routines.own.get_mut(id);
            let run = own.and_then(|own| own.run.as_mut());
            let Some(Run {
                desk,
                work: Work::Steps(steps, at),
                ..
            }) = run
            else {
                return;
            };
            let desk = *desk;
            let item = match steps.next() {
                None => return self.end_run(id, None, true),
                Some(Step::Wait { time }) => {
                    *at = now + Duration::from_millis(time.into());
                    return;
                }
                Some(Step::Action { item }) => item,
            };
            let result = self.as_routine(id, |daemon| {
                if !daemon.turn_to_or_awake(desk) {
                    return Err("the deck is not connected any more".into());
                }
                daemon.run_action(&item.action, item.settings, Some(id))
            });
            if let Some(own) = self.routines.own.get_mut(id) {
                own.echo = Some(now + ECHO);
            }
            if let Err(problem) = result {
                return self.end_run(id, Some(&problem), true);
            }
        }
    }

    /// An action of a routine has said that it did not work.
    pub(super) fn action_of_routine_failed(&mut self, item: &str, message: &str) {
        let id = self.api.routine_of(item);
        if let Some(own) = id.and_then(|id| self.routines.own.get_mut(&id))
            && let Some(last) = &mut own.last
        {
            last.error = Some(message.into());
        }
    }

    fn end_late_runs(&mut self, now: Instant) {
        let own = self.routines.own.iter();
        let late = own.filter(|(_, own)| own.run.as_ref().is_some_and(|run| run.until <= now));
        let late: Vec<String> = late.map(|(id, _)| id.clone()).collect();
        for id in late {
            let problem = format!("it took longer than {LONGEST_RUN} seconds");
            self.stop_script(&id);
            self.end_run(&id, Some(&problem), true);
        }
    }

    fn stop_script(&mut self, id: &str) {
        if self.routines.desk_of(id).is_some()
            && let Some(run) = self.routines.run(id).map(|run| run.number)
        {
            self.send_as_is(WEB, ToProvider::StopRun { id: id.into(), run });
        }
    }

    /// From the helper. A late one is about a run that nobody knows any more.
    pub(super) fn script_ended(&mut self, id: &str, run: u64, error: Option<&str>) {
        let is_known = self.routines.run(id).is_some_and(|own| own.number == run);
        if is_known && self.routines.desk_of(id).is_some() {
            self.end_run(id, error, true);
        }
    }

    /// Its program is gone, and with it all scripts.
    pub(super) fn scripts_stopped(&mut self, provider: &str) {
        if provider != WEB {
            return;
        }
        let ids: Vec<String> = self.routines.own.keys().cloned().collect();
        for id in ids {
            if self.routines.desk_of(&id).is_some() {
                let problem = Some("the part of usrdeck that runs JavaScript has stopped");
                self.end_run(&id, problem, false);
            }
        }
    }

    pub(super) fn stop_routine(&mut self, id: &str) -> Result<(), String> {
        let id = self.id_of_routine(id)?;
        if let Some(own) = self.routines.own.get_mut(&id) {
            own.waiting = None;
        }
        self.stop_script(&id);
        self.end_run(&id, Some("somebody stopped it"), false);
        Ok(())
    }

    /// `counts`: an error is the fault of the routine.
    fn end_run(&mut self, id: &str, error: Option<&str>, counts: bool) {
        let was_script = self.routines.desk_of(id).is_some();
        let Some(own) = self.routines.own.get_mut(id) else {
            return;
        };
        if own.run.take().is_none() {
            return;
        }
        if let Some(last) = &mut own.last
            && error.is_some()
        {
            last.error = error.map(Into::into);
        }
        match error {
            None => own.failures = 0,
            Some(_) if counts => own.failures += 1,
            Some(_) => {}
        }
        let is_hopeless = own.failures >= MOST_FAILURES;
        if was_script {
            // It holds no key and hears no more.
            self.forget(&(WEB.into(), Some(id.into())));
        }
        if is_hopeless {
            self.turn_off(id, error.unwrap_or_default());
        }
    }

    fn turn_off(&mut self, id: &str, error: &str) {
        let problem = format!("it failed {MOST_FAILURES} times in a row and is off now: {error}");
        let list = &mut self.routines.list;
        let routine = list.iter_mut().find(|routine| routine.id == id);
        let Some(routine) = routine.filter(|routine| routine.on) else {
            return;
        };
        routine.on = false;
        let title = format!("The routine {} is off", routine.name);
        if let Some(own) = self.routines.own.get_mut(id) {
            own.failures = 0;
            own.waiting = None;
            own.problem = Some(problem);
        }
        if let Err(problem) = self.save_routines(&self.routines.list) {
            eprintln!("usrdeckd: {problem}");
        }
        let text = format!("It failed {MOST_FAILURES} times in a row: {error}");
        self.api.order(NOBODY, Order::Notify { title, text });
        self.routines_changed();
    }
}
