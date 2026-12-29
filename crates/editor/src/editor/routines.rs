// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What usrdeck does by itself when something happens. The page has a list of the routines, and
//! the open one takes its place.

use std::sync::LazyLock;

use gpui::{AnyElement, ClickEvent, Div, div};
use serde_json::Value;
use usrdeck_core::action::{Field, FieldKind};
use usrdeck_core::block::Condition;
use usrdeck_core::grant::is_code;
use usrdeck_core::routine::{
    ACTION, Does, LONGEST_WAIT, MOST_ROUTINES, MOST_STEPS, MOST_TRIGGERS, Routine, RoutineState,
    Step, TopicInfo, Trigger, When, time_of,
};

use super::blocks::{Choose, Holder, new_test};
use super::inspector::{Key, ROW, drop_button, row, tool};
use super::*;
use crate::document::{RoutineChange, copy_of_routine, item_of_script, item_of_test, steps_of};
use crate::icon::Icon;
use crate::menu::Item as Entry;
use crate::theme::Theme;
use crate::widgets::{
    button, heading, keyboard, segment, segments, setting_label, setting_row, settings_panel,
    switch, tip,
};

const HELP: &str = "https://deck.usrutils.org/customize/routines/";
const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
/// What a new script starts with.
const EXAMPLE: &str = "// What started this, such as \"time\" or \"key\".\n\
                       console.log(usrdeck.event.when);\n";

type ChooseWhen = Rc<dyn Fn(&mut Editor, When, &mut Context<Editor>)>;

/// So that the script is edited in the same window as the code of a widget.
pub(super) static SCRIPT_INFO: LazyLock<ActionInfo> = LazyLock::new(|| ActionInfo {
    id: crate::document::SCRIPT.into(),
    name: "Script".into(),
    category: String::new(),
    note: String::new(),
    icon: "ph-bold:lightning".into(),
    places: Vec::new(),
    width: 0,
    fields: vec![Field {
        key: "js".into(),
        label: "JavaScript".into(),
        note: String::new(),
        default: "".into(),
        advanced: false,
        help: None,
        needs: None,
        first: None,
        kind: FieldKind::Code {
            language: "js".into(),
        },
        ask: false,
        only: None,
    }],
    settings_page: None,
    help: None,
    menu: None,
    ignores_press: false,
    turns_pressed: false,
    presses_twice: None,
    spans_keys: false,
});

#[derive(Default)]
pub(super) struct Routines {
    /// The daemon knows what routines are.
    is_known: bool,
    /// It did so once, so the page stays in the list without a connection.
    pub(super) is_there: bool,
    states: HashMap<String, RoutineState>,
    /// What they can listen to.
    pub(super) topics: Vec<TopicInfo>,
    pub(super) open: Option<String>,
}

impl Routines {
    pub(super) fn disconnected(&mut self) {
        self.is_known = false;
        self.states.clear();
    }

    pub(super) fn hear(&mut self, states: Vec<RoutineState>) {
        let states = states.into_iter();
        self.states
            .extend(states.map(|state| (state.id.clone(), state)));
    }

    pub(super) fn state(&self, id: &str) -> Option<&RoutineState> {
        self.states.get(id)
    }
}

/// What is typed about the open routine. Triggers have ids, steps only have their place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum RoutineKey {
    Name,
    Time(String),
    Minutes(String),
    To(String),
    Wait(usize),
}

impl RoutineKey {
    pub(super) fn name(&self) -> String {
        match self {
            Self::Name => "routine name".into(),
            Self::Time(id) => format!("time {id}"),
            Self::Minutes(id) => format!("minutes {id}"),
            Self::To(id) => format!("value {id}"),
            Self::Wait(at) => format!("wait {at}"),
        }
    }

    pub(super) fn is_number(&self) -> bool {
        matches!(self, Self::Minutes(_) | Self::Wait(_))
    }

    pub(super) fn placeholder(&self) -> &'static str {
        match self {
            Self::Time(_) => "07:30",
            Self::To(_) => "Anything else",
            _ => "",
        }
    }

    /// The least, the most, and one step.
    pub(super) fn range(&self) -> Option<(f64, f64, f64)> {
        match self {
            Self::Minutes(_) => Some((1., 24. * 60., 1.)),
            Self::Wait(_) => Some((0., f64::from(LONGEST_WAIT) / 1000., 0.5)),
            _ => None,
        }
    }
}

fn new_routine(name: String) -> Routine {
    Routine {
        id: spot::new_id(),
        name,
        on: true,
        triggers: Vec::new(),
        only_if: None,
        deck: None,
        does: Does::Actions { steps: Vec::new() },
    }
}

/// `text` as JSON has it, so 5 and true are not texts.
fn value_from(text: &str) -> Option<Value> {
    if text.is_empty() {
        return None;
    }
    let plain = serde_json::from_str(text).ok();
    let plain = plain.filter(|value: &Value| value.is_number() || value.is_boolean());
    Some(plain.unwrap_or_else(|| text.into()))
}

/// Which days are switched on. None means all of them.
fn with_day(days: &[u8], day: u8) -> Vec<u8> {
    let mut days: Vec<u8> = if days.is_empty() {
        (1..=7).collect()
    } else {
        days.to_vec()
    };
    match days.iter().position(|other| *other == day) {
        Some(at) => _ = days.remove(at),
        None => days.push(day),
    }
    days.sort_unstable();
    if days.len() == 7 { Vec::new() } else { days }
}

fn on_days(days: &[u8]) -> String {
    match days {
        [] => String::new(),
        [1, 2, 3, 4, 5] => " from Monday to Friday".into(),
        [6, 7] => " at the weekend".into(),
        days => {
            let names = days.iter().filter_map(|day| DAYS.get(*day as usize - 1));
            let names: Vec<_> = names.copied().collect();
            format!(" on {}", names.join(", "))
        }
    }
}

/// Such as "14:03", with the day when that is another one.
fn time_text(at: i64) -> Option<String> {
    let at = jiff::Timestamp::from_millisecond(at).ok()?;
    let at = at.to_zoned_datetime(jiff::tz::TimeZone::system());
    let is_today = at.date() == jiff::ZonedDateTime::now().date();
    let format = if is_today {
        "%H:%M"
    } else {
        "%a %-d %B, %H:%M"
    };
    Some(at.strftime(format).to_string())
}

impl Editor {
    // The daemon

    pub(super) fn hear_routines(&mut self, all: Vec<Routine>, cx: &mut Context<Self>) {
        (self.routines.is_known, self.routines.is_there) = (true, true);
        self.document.daemon_has_routines(all);
        self.changed(cx);
    }

    pub(super) fn save_routines(&mut self, cx: &mut Context<Self>) {
        if !self.routines.is_known {
            return;
        }
        let mut console = Vec::new();
        for change in self.document.unsaved_routines() {
            self.document.sent_routine(&change);
            match change {
                RoutineChange::Save { routine, code } => {
                    if let Err(problem) = routine.check() {
                        let text = format!("{} is not saved: {problem}", routine.name);
                        self.tell_problem(text, cx);
                        continue;
                    }
                    if let Some(settings) = routine.does.settings().filter(|_| code) {
                        let item = routine.id.clone();
                        console.push(item.clone());
                        self.link.send(Call::SaveCode { item, settings });
                    }
                    self.link.send(Call::SaveRoutine((*routine).clone()));
                }
                RoutineChange::Delete(id) => self.link.send(Call::DeleteRoutine { id }),
            }
        }
        if !console.is_empty() {
            self.console(cx).update(cx, |all, cx| {
                console.iter().for_each(|id| all.clear(id));
                cx.notify();
            });
        }
    }

    // Changes

    fn open_routine(&self) -> Option<&Arc<Routine>> {
        self.document.routine(self.routines.open.as_ref()?)
    }

    fn go_to_routine(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.document.end_field();
        self.routines.open = id;
        self.refresh_fields(cx);
        cx.notify();
    }

    fn change_routine(
        &mut self,
        field: Option<&str>,
        change: impl FnOnce(&mut Routine),
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.routines.open.clone() {
            self.document.change_routine(field, &id, change);
            self.changed(cx);
        }
    }

    fn change_trigger(
        &mut self,
        field: Option<&str>,
        id: &str,
        change: impl FnOnce(&mut When),
        cx: &mut Context<Self>,
    ) {
        let change = |routine: &mut Routine| {
            let mut triggers = routine.triggers.iter_mut();
            if let Some(trigger) = triggers.find(|trigger| trigger.id == id) {
                change(&mut trigger.when);
            }
        };
        self.change_routine(field, change, cx);
    }

    fn change_steps(&mut self, change: impl FnOnce(&mut Vec<Step>), cx: &mut Context<Self>) {
        let change = |routine: &mut Routine| {
            if let Does::Actions { steps } = &mut routine.does {
                change(steps);
            }
        };
        self.change_routine(None, change, cx);
    }

    pub(super) fn change_when_of_routine(
        &mut self,
        holder: &Holder,
        change: impl FnOnce(&mut Condition),
        cx: &mut Context<Self>,
    ) {
        let Some(mut routine) = self.open_routine().map(|routine| (**routine).clone()) else {
            return;
        };
        let condition = match holder {
            Holder::Becomes(_, id) => {
                let mut triggers = routine.triggers.iter_mut();
                let trigger = triggers.find(|trigger| trigger.id == *id);
                trigger.and_then(|trigger| match &mut trigger.when {
                    When::Becomes { condition } => Some(condition),
                    _ => None,
                })
            }
            Holder::OnlyIf(_) => routine.only_if.as_mut(),
            Holder::Branch(_) => None,
        };
        let Some(condition) = condition else { return };
        change(condition);
        if let Err(problem) = routine.check() {
            return self.tell_problem(format!("This does not work: {problem}."), cx);
        }
        self.document.end_field();
        self.change_routine(None, |old| *old = routine, cx);
    }

    fn add_routine(&mut self, cx: &mut Context<Self>) {
        let count = self.document.routines().len();
        if count >= MOST_ROUTINES {
            let text = format!("There can be {MOST_ROUTINES} routines at most.");
            return self.tell_problem(text, cx);
        }
        let is_taken = |name: &String| {
            let mut routines = self.document.routines().iter();
            routines.any(|routine| routine.name == *name)
        };
        let mut names = (count + 1..).map(|number| format!("Routine {number}"));
        let name = names.find(|name| !is_taken(name)).unwrap_or_default();
        let routine = new_routine(name);
        let id = routine.id.clone();
        self.document
            .change_routines(|all| all.push(Arc::new(routine)));
        self.changed(cx);
        self.go_to_routine(Some(id), cx);
    }

    fn duplicate_routine(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.document.routines().len() >= MOST_ROUTINES {
            let text = format!("There can be {MOST_ROUTINES} routines at most.");
            return self.tell_problem(text, cx);
        }
        self.document.change_routines(|all| {
            if let Some(at) = all.iter().position(|routine| routine.id == id) {
                let mut copy = copy_of_routine(&all[at]);
                copy.name = format!("{} copy", copy.name);
                // Otherwise both would do the same thing at once.
                copy.on = false;
                all.insert(at + 1, Arc::new(copy));
            }
        });
        self.changed(cx);
    }

    fn delete_routine(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(name) = self.document.routine(id).map(|one| one.name.clone()) else {
            return;
        };
        self.document
            .change_routines(|all| all.retain(|routine| routine.id != id));
        self.changed(cx);
        self.go_to_routine(None, cx);
        self.tell_deleted(&name, cx);
    }

    fn switch_routine(&mut self, id: &str, cx: &mut Context<Self>) {
        self.document
            .change_routine(None, id, |routine| routine.on = !routine.on);
        self.changed(cx);
    }

    fn run_or_stop(&mut self, id: &str, cx: &mut Context<Self>) {
        let state = self.routines.state(id);
        let call = if state.is_some_and(|state| state.is_running) {
            Call::StopRoutine { id: id.into() }
        } else {
            self.save_now(cx);
            Call::RunRoutine { routine: id.into() }
        };
        self.link.send(call);
    }

    // Fields

    /// What has settings in the open routine, in the form of items.
    pub(super) fn routine_items(&self) -> Vec<Item> {
        let Some(routine) = self.open_routine() else {
            return Vec::new();
        };
        let steps = steps_of(routine).iter().filter_map(|step| match step {
            Step::Action { item } => Some(item.clone()),
            Step::Wait { .. } => None,
        });
        steps.chain(routine.tests().map(item_of_test)).collect()
    }

    pub(super) fn routine_keys(&self) -> Vec<RoutineKey> {
        let Some(routine) = self.open_routine() else {
            return Vec::new();
        };
        let mut keys = vec![RoutineKey::Name];
        keys.extend(routine.triggers.iter().filter_map(|trigger| {
            let id = trigger.id.clone();
            match &trigger.when {
                When::Time { .. } => Some(RoutineKey::Time(id)),
                When::Every { .. } => Some(RoutineKey::Minutes(id)),
                When::Event { of: Some(_), .. } => Some(RoutineKey::To(id)),
                _ => None,
            }
        }));
        let steps = steps_of(routine).iter().enumerate();
        let waits = steps.filter(|(_, step)| matches!(step, Step::Wait { .. }));
        keys.extend(waits.map(|(at, _)| RoutineKey::Wait(at)));
        keys
    }

    pub(super) fn routine_text(&self, key: &RoutineKey) -> Option<String> {
        let routine = self.open_routine()?;
        let when = |id: &str| {
            let mut triggers = routine.triggers.iter();
            Some(&triggers.find(|trigger| trigger.id == id)?.when)
        };
        Some(match key {
            RoutineKey::Name => routine.name.clone(),
            RoutineKey::Time(id) => match when(id)? {
                When::Time { at, .. } => at.clone(),
                _ => return None,
            },
            RoutineKey::Minutes(id) => match when(id)? {
                When::Every { minutes } => minutes.to_string(),
                _ => return None,
            },
            RoutineKey::To(id) => match when(id)? {
                When::Event { to: Some(to), .. } => value_text(to),
                _ => return None,
            },
            RoutineKey::Wait(at) => match steps_of(routine).get(*at)? {
                Step::Wait { time } => (f64::from(*time) / 1000.).to_string(),
                Step::Action { .. } => return None,
            },
        })
    }

    /// Returns whether the text can be used.
    pub(super) fn take_routine_text(
        &mut self,
        key: &RoutineKey,
        text: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let (field, text) = (key.name(), text.trim());
        let field = Some(field.as_str());
        let number = text.replace(',', ".").parse::<f64>().ok();
        let number = number.filter(|number| {
            key.range()
                .is_some_and(|(min, max, _)| (min..=max).contains(number))
        });
        match key {
            RoutineKey::Name if text.is_empty() => return false,
            RoutineKey::Name => {
                self.change_routine(field, |routine| routine.name = text.into(), cx);
            }
            RoutineKey::Time(id) => {
                if time_of(text).is_none() {
                    return false;
                }
                let change = |when: &mut When| {
                    if let When::Time { at, .. } = when {
                        *at = text.into();
                    }
                };
                self.change_trigger(field, id, change, cx);
            }
            RoutineKey::Minutes(id) => {
                let Some(number) = number.filter(|number| number.fract() == 0.) else {
                    return false;
                };
                let change = |when: &mut When| {
                    if let When::Every { minutes } = when {
                        *minutes = number as u16;
                    }
                };
                self.change_trigger(field, id, change, cx);
            }
            RoutineKey::To(id) => {
                let change = |when: &mut When| {
                    if let When::Event { to, .. } = when {
                        *to = value_from(text);
                    }
                };
                self.change_trigger(field, id, change, cx);
            }
            RoutineKey::Wait(at) => {
                let Some(number) = number else { return false };
                let change = |routine: &mut Routine| {
                    if let Does::Actions { steps } = &mut routine.does
                        && let Some(Step::Wait { time }) = steps.get_mut(*at)
                    {
                        *time = (number * 1000.).round() as u32;
                    }
                };
                self.change_routine(field, change, cx);
            }
        }
        true
    }

    // Words

    fn topic(&self, when: &When) -> Option<&TopicInfo> {
        let When::Event { topic, .. } = when else {
            return None;
        };
        self.routines
            .topics
            .iter()
            .find(|info| info.topic == *topic)
    }

    /// The name of a kind of trigger.
    fn kind_of_trigger(&self, when: &When) -> String {
        let name = match when {
            When::Start => "usrdeck starts",
            When::Time { .. } => "At a time",
            When::Every { .. } => "Every few minutes",
            When::Becomes { .. } => "A condition becomes true",
            When::PageChanged => "Another page opens",
            When::ProfileChanged => "Another profile opens",
            When::DeckConnected => "A deck is connected",
            When::DeckGone => "A deck is disconnected",
            When::StandbyStarts => "Standby starts",
            When::StandbyEnds => "Standby ends",
            When::Key { .. } => "A key is pressed",
            When::Dial { .. } => "A dial is used",
            When::Event { topic, .. } => {
                let info = self.topic(when);
                return info.map_or_else(|| topic.to_string(), |info| info.name.clone());
            }
        };
        name.into()
    }

    /// Such as "At 07:30 from Monday to Friday".
    fn words_of_trigger(&self, when: &When) -> String {
        match when {
            When::Time { at, days } => format!("At {at}{}", on_days(days)),
            When::Every { minutes: 1 } => "Every minute".into(),
            When::Every { minutes } => format!("Every {minutes} minutes"),
            When::Becomes { condition } => format!("When {}", self.words_of(condition)),
            When::Key { key } => format!("Press on key {}", key + 1),
            When::Dial { dial, turn: true } => format!("Turn of dial {}", dial + 1),
            When::Dial { dial, .. } => format!("Press on dial {}", dial + 1),
            _ => self.kind_of_trigger(when),
        }
    }

    /// Text about how it went, and whether that is a problem.
    fn news_of_routine(&self, id: &str) -> Option<(String, bool)> {
        let state = self.routines.state(id)?;
        if let Some(problem) = &state.problem {
            // From the daemon, in the middle of a sentence.
            let mut letters = problem.chars();
            let first = letters.next().into_iter().flat_map(char::to_uppercase);
            return Some((first.chain(letters.clone()).collect(), true));
        }
        if state.is_running {
            return Some(("It runs now".into(), false));
        }
        let last = state.last.as_ref()?;
        let at = time_text(last.at)?;
        Some(match &last.error {
            Some(error) => (format!("Failed at {at}: {error}"), true),
            None => (format!("Ran at {at}"), false),
        })
    }

    // Menus

    /// All kinds of triggers.
    fn trigger_entries(&self, this: &Entity<Self>, choose: &ChooseWhen) -> Vec<Entry> {
        let entry = |when: When| {
            let (this, choose) = (this.clone(), Rc::clone(choose));
            Entry::action(self.kind_of_trigger(&when), move |_, cx| {
                this.update(cx, |this, cx| choose(this, when.clone(), cx));
            })
        };
        let becomes: Choose = {
            let choose = Rc::clone(choose);
            Rc::new(move |this, kind, cx| {
                let condition = new_test(kind);
                choose(this, When::Becomes { condition }, cx);
            })
        };
        let time = When::Time {
            at: "08:00".into(),
            days: Vec::new(),
        };
        let conditions = Self::entries_of(&self.conditions, this, &becomes, "");
        let mut entries = vec![entry(time), entry(When::Every { minutes: 15 })];
        if !conditions.is_empty() {
            entries.push(Entry::submenu("A condition becomes true", conditions));
        }
        entries.push(Entry::Separator);
        entries.push(entry(When::Key { key: 0 }));
        if self.shape.dials > 0 {
            entries.push(entry(When::Dial {
                dial: 0,
                turn: false,
            }));
        }
        entries.extend([When::PageChanged, When::ProfileChanged].map(entry));
        entries.push(Entry::Separator);
        let others = [
            When::Start,
            When::DeckConnected,
            When::DeckGone,
            When::StandbyStarts,
            When::StandbyEnds,
        ];
        entries.extend(others.map(entry));
        let topics = self.routines.topics.iter().map(|info| {
            entry(When::Event {
                topic: info.topic.clone(),
                name: None,
                of: None,
                to: None,
            })
        });
        let topics: Vec<_> = topics.collect();
        if !topics.is_empty() {
            entries.push(Entry::submenu("Something else happens", topics));
        }
        entries
    }

    fn add_trigger(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.open_routine().map_or(0, |one| one.triggers.len());
        if count >= MOST_TRIGGERS {
            let text = format!("A routine can have {MOST_TRIGGERS} triggers at most.");
            return self.tell_problem(text, cx);
        }
        let choose: ChooseWhen = Rc::new(|this, when, cx| {
            let trigger = Trigger {
                id: spot::new_id(),
                when,
            };
            this.change_routine(None, |routine| routine.triggers.push(trigger), cx);
        });
        let entries = self.trigger_entries(&cx.entity(), &choose);
        self.show_menu(entries, at, window, cx);
    }

    fn add_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Code needs a word of the user of its own, and a script can do more than that anyway.
        let fits = |info: &ActionInfo| !is_code(info) && info.id != ACTION && !info.id.is_empty();
        let title = "What the routine does";
        self.find_some(Place::Key, title, fits, window, cx, |this, info, cx| {
            let item = this.answered(info, new_item(info));
            this.push_step(Step::Action { item }, cx);
        });
    }

    fn push_step(&mut self, step: Step, cx: &mut Context<Self>) {
        let count = self.open_routine().map_or(0, |one| steps_of(one).len());
        if count >= MOST_STEPS {
            let text = format!("A routine can have {MOST_STEPS} steps at most.");
            return self.tell_problem(text, cx);
        }
        self.change_steps(|steps| steps.push(step), cx);
    }

    // Drawing

    pub(super) fn routines_page(
        &self,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if !self.routines.is_known {
            let text = "Routines come from usrdeckd, which is not running or too old.";
            return vec![div().text_color(theme.muted).child(text).into_any_element()];
        }
        match self.open_routine() {
            Some(routine) => self.routine_settings(routine, theme, window, cx),
            None => self.routine_list(theme, cx),
        }
    }

    fn routine_list(&self, theme: Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let about = "usrdeck runs a routine by itself when something happens, at a time, or when \
                     a key starts it.";
        let help = web_link("help routines", "Learn more", HELP.into(), theme);
        let add = keyboard(button("New routine", theme), theme)
            .on_click(cx.listener(|this, _, _, cx| this.add_routine(cx)));
        let head = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(12.))
            .child(div().max_w(px(560.)).text_color(theme.muted).child(about))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .child(add)
                    .child(help),
            );
        let routines = self.document.routines().iter();
        let rows: Vec<_> = routines
            .map(|routine| self.routine_row(routine, theme, cx))
            .collect();
        let list = (!rows.is_empty()).then(|| settings_panel(rows, theme).into_any_element());
        std::iter::once(head.into_any_element())
            .chain(list)
            .collect()
    }

    fn routine_row(&self, routine: &Routine, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let id = routine.id.clone();
        let triggers = routine.triggers.iter();
        let words: Vec<_> = triggers
            .map(|trigger| self.words_of_trigger(&trigger.when))
            .collect();
        let when = if words.is_empty() {
            "Only by hand".to_string()
        } else {
            words.join(", ")
        };
        let news = self.news_of_routine(&id);
        let news = news.map(|(text, is_problem)| {
            let color = if is_problem {
                theme.danger
            } else {
                theme.muted
            };
            div()
                .text_size(px(12.))
                .text_color(color)
                .child(SharedString::from(text))
        });
        let label = setting_label(routine.name.clone(), when, theme.muted).children(news);
        let open = div()
            .id(SharedString::from(format!("routine {id}")))
            .debug_selector(|| format!("routine {}", routine.name))
            .flex_1()
            .min_w_0()
            .py(px(4.))
            .px(px(8.))
            .mx(px(-8.))
            .rounded(px(8.))
            .cursor_pointer()
            .hover(|row| row.bg(theme.hover))
            .child(label)
            .on_click({
                let id = id.clone();
                cx.listener(move |this, _, _, cx| this.go_to_routine(Some(id.clone()), cx))
            });
        let on = keyboard(switch(format!("on {id}"), routine.on, theme), theme).on_click({
            let id = id.clone();
            cx.listener(move |this, _, _, cx| this.switch_routine(&id, cx))
        });
        let menu = tool(format!("menu of {id}"), Icon::DotsThree, theme)
            .bg(theme.raised)
            .tooltip(tip("Duplicate or delete"))
            .on_click({
                let id = id.clone();
                cx.listener(move |this, event: &ClickEvent, window, cx| {
                    this.routine_menu(&id, event.position(), window, cx);
                })
            });
        setting_row()
            .gap(px(12.))
            .child(keyboard(open, theme))
            .child(self.run_button(&id, theme, cx).bg(theme.raised))
            .child(menu)
            .child(on)
            .into_any_element()
    }

    fn run_button(&self, id: &str, theme: Theme, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let state = self.routines.state(id);
        let (icon, text) = if state.is_some_and(|state| state.is_running) {
            (Icon::Stop, "Stop it")
        } else {
            (Icon::Play, "Run it now")
        };
        let own = id.to_string();
        tool(format!("run {id}"), icon, theme)
            .tooltip(tip(text))
            .on_click(cx.listener(move |this, _, _, cx| this.run_or_stop(&own, cx)))
    }

    fn routine_menu(
        &mut self,
        id: &str,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity();
        let run = |run: fn(&mut Self, &str, &mut Context<Self>)| {
            let (this, id) = (this.clone(), id.to_string());
            move |_: &mut Window, cx: &mut gpui::App| this.update(cx, |this, cx| run(this, &id, cx))
        };
        let entries = vec![
            Entry::action("Duplicate", run(Self::duplicate_routine)).icon(Icon::Copy),
            Entry::action("Delete", run(Self::delete_routine)).icon(Icon::Trash),
        ];
        self.show_menu(entries, at, window, cx);
    }

    fn routine_settings(
        &self,
        routine: &Arc<Routine>,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let id = routine.id.clone();
        let back = tool("all routines", Icon::ArrowLeft, theme)
            .tooltip(tip("All routines"))
            .on_click(cx.listener(|this, _, _, cx| this.go_to_routine(None, cx)));
        let name = self
            .text_box(&Key::Routine(RoutineKey::Name), theme, window, cx)
            .flex_1()
            .max_w(px(320.));
        let menu = tool("menu of routine", Icon::DotsThree, theme)
            .tooltip(tip("Duplicate or delete"))
            .on_click({
                let id = id.clone();
                cx.listener(move |this, event: &ClickEvent, window, cx| {
                    this.routine_menu(&id, event.position(), window, cx);
                })
            });
        let on = keyboard(switch("routine on", routine.on, theme), theme).on_click({
            let id = id.clone();
            cx.listener(move |this, _, _, cx| this.switch_routine(&id, cx))
        });
        let head = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(back)
            .child(name)
            .child(div().flex_1())
            .child(self.run_button(&id, theme, cx))
            .child(menu)
            .child(on);
        let state = self.routines.state(&id);
        let next = state.and_then(|state| time_text(state.next?));
        let next = next.map(|next| (format!("Next at {next}"), false));
        let off = (!routine.on).then(|| {
            let text = "It is off, so it only runs with the button or a key.";
            (text.to_string(), false)
        });
        let news = self.news_of_routine(&id).into_iter().chain(next).chain(off);
        let news = news.map(|(text, is_problem)| {
            let color = if is_problem {
                theme.danger
            } else {
                theme.muted
            };
            div().text_color(color).child(SharedString::from(text))
        });
        let news: Vec<_> = news.collect();
        let news = (!news.is_empty()).then(|| {
            div()
                .debug_selector(|| "routine news".into())
                .flex()
                .flex_col()
                .gap(px(4.))
                .children(news)
                .into_any_element()
        });
        let part = |title: &'static str, content: Vec<AnyElement>| {
            div()
                .id(title)
                .pt(px(14.))
                .border_t_1()
                .border_color(theme.border)
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(heading(title).text_size(px(13.)))
                .children(content)
                .into_any_element()
        };
        let mut parts = vec![head.into_any_element()];
        parts.extend(news);
        parts.push(part("Starts", self.triggers(routine, theme, window, cx)));
        // By hand it does not count.
        if !routine.triggers.is_empty() {
            parts.push(part(
                "But only if",
                self.only_if(routine, theme, window, cx),
            ));
        }
        let does = self.does(routine, theme, window, cx);
        parts.push(part("Does", does));
        parts
    }

    fn triggers(
        &self,
        routine: &Routine,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let triggers = routine.triggers.iter().enumerate();
        let mut rows: Vec<_> = triggers
            .map(|(at, trigger)| self.trigger_box(routine, at, trigger, theme, window, cx))
            .collect();
        if rows.is_empty() {
            let text = "Nothing starts it yet. The button above and the action “Run a routine” \
                        always work.";
            rows.push(div().text_color(theme.muted).child(text).into_any_element());
        }
        let add = keyboard(button("Add a trigger…", theme), theme).on_click(cx.listener(
            |this, event: &ClickEvent, window, cx| {
                this.add_trigger(event.position(), window, cx);
            },
        ));
        rows.push(div().flex().child(add).into_any_element());
        rows
    }

    fn trigger_box(
        &self,
        routine: &Routine,
        at: usize,
        trigger: &Trigger,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = trigger.id.clone();
        let name = self.kind_of_trigger(&trigger.when);
        let kind = drop_button(format!("trigger {at}"), name, None, theme).on_click({
            let id = id.clone();
            cx.listener(move |this, event: &ClickEvent, window, cx| {
                let id = id.clone();
                let choose: ChooseWhen = Rc::new(move |this, new, cx| {
                    this.change_trigger(None, &id, |when| *when = new, cx);
                });
                let entries = this.trigger_entries(&cx.entity(), &choose);
                this.show_menu(entries, event.position(), window, cx);
            })
        });
        let remove = tool(format!("remove trigger {at}"), Icon::X, theme)
            .tooltip(tip("Remove this trigger"))
            .on_click({
                let id = id.clone();
                cx.listener(move |this, _, _, cx| {
                    let change = |routine: &mut Routine| {
                        routine.triggers.retain(|trigger| trigger.id != id);
                    };
                    this.change_routine(None, change, cx);
                })
            });
        let details = match &trigger.when {
            When::Time { days, .. } => {
                let key = Key::Routine(RoutineKey::Time(id.clone()));
                let time = self
                    .text_box(&key, theme, window, cx)
                    .w(px(76.))
                    .flex_none();
                let days = segments(format!("days {id}"), theme).children((1..=7).map(|day| {
                    let is_on = days.is_empty() || days.contains(&day);
                    let id = id.clone();
                    let name = DAYS[usize::from(day) - 1];
                    segment(name, is_on, theme).px(px(8.)).on_click(cx.listener(
                        move |this, _, _, cx| {
                            let change = |when: &mut When| {
                                if let When::Time { days, .. } = when
                                    && *days != [day]
                                {
                                    *days = with_day(days, day);
                                }
                            };
                            this.change_trigger(None, &id, change, cx);
                        },
                    ))
                }));
                vec![time.into_any_element(), days.into_any_element()]
            }
            When::Every { .. } => {
                let key = Key::Routine(RoutineKey::Minutes(id.clone()));
                vec![
                    self.number_box(key, theme, window, cx).into_any_element(),
                    div().child("minutes, from midnight").into_any_element(),
                ]
            }
            When::Key { key } => {
                let count = self.shape.keys().max(key + 1);
                let set = |when: &mut When, new| {
                    if let When::Key { key } = when {
                        *key = new;
                    }
                };
                vec![self.number_menu(("Key", at), &id, (*key, count), set, theme, cx)]
            }
            When::Dial { dial, turn } => {
                let count = self.shape.dials.max(dial + 1);
                let set = |when: &mut When, new| {
                    if let When::Dial { dial, .. } = when {
                        *dial = new;
                    }
                };
                let parts = [("Pressed", false), ("Turned", true)];
                let how =
                    segments(format!("dial how {id}"), theme).children(parts.map(|(name, new)| {
                        let id = id.clone();
                        segment(name, new == *turn, theme).on_click(cx.listener(
                            move |this, _, _, cx| {
                                let change = |when: &mut When| {
                                    if let When::Dial { turn, .. } = when {
                                        *turn = new;
                                    }
                                };
                                this.change_trigger(None, &id, change, cx);
                            },
                        ))
                    }));
                vec![
                    self.number_menu(("Dial", at), &id, (*dial, count), set, theme, cx),
                    how.into_any_element(),
                ]
            }
            When::Event { .. } => self.event_controls(at, trigger, theme, window, cx),
            _ => Vec::new(),
        };
        let condition = match &trigger.when {
            When::Becomes { condition } => {
                let holder = Holder::Becomes(routine.id.clone(), id.clone());
                let editor = self.condition_box(&holder, condition, &[], theme, window, cx);
                Some(div().pl(px(16.)).child(editor))
            }
            _ => None,
        };
        div()
            .id(SharedString::from(format!("trigger box {id}")))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.))
                            .child(keyboard(kind, theme))
                            .children(details),
                    )
                    .child(remove),
            )
            .children(condition)
            .into_any_element()
    }

    /// A menu with the keys or dials of the deck.
    fn number_menu(
        &self,
        (word, at): (&'static str, usize),
        trigger: &str,
        (now, count): (u8, u8),
        set: fn(&mut When, u8),
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let trigger = trigger.to_string();
        let name = format!("{word} {}", now + 1);
        let menu = drop_button(format!("{word} of {at}"), name, None, theme).on_click(cx.listener(
            move |this, event: &ClickEvent, window, cx| {
                let entity = cx.entity();
                let entries = (0..count).map(|number| {
                    let (entity, trigger) = (entity.clone(), trigger.clone());
                    Entry::action(format!("{word} {}", number + 1), move |_, cx| {
                        entity.update(cx, |this, cx| {
                            this.change_trigger(None, &trigger, |when| set(when, number), cx);
                        });
                    })
                    .checked(number == now)
                });
                this.show_menu(entries.collect(), event.position(), window, cx);
            },
        ));
        keyboard(menu, theme).into_any_element()
    }

    /// Which events of a topic count, and for what in them.
    fn event_controls(
        &self,
        at: usize,
        trigger: &Trigger,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let When::Event { name, of, .. } = &trigger.when else {
            return Vec::new();
        };
        let info = self.topic(&trigger.when);
        let choice = |id: &str,
                      all: &'static str,
                      options: Option<&[(String, String)]>,
                      now: &Option<String>,
                      set: fn(&mut When, Option<String>),
                      cx: &mut Context<Self>| {
            let mut options: Vec<(String, String)> = options.unwrap_or_default().to_vec();
            // One that is not in the list was written by hand and stays.
            if let Some(now) = now
                .as_ref()
                .filter(|now| options.iter().all(|one| one.0 != **now))
            {
                options.push((now.clone(), now.clone()));
            }
            if options.is_empty() {
                return None;
            }
            let text = now.as_ref().and_then(|now| {
                let option = options.iter().find(|option| option.0 == *now)?;
                Some(option.1.clone())
            });
            let (trigger, now) = (trigger.id.clone(), now.clone());
            let menu = drop_button(
                format!("{id} {at}"),
                text.unwrap_or_else(|| all.into()),
                None,
                theme,
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                let entity = cx.entity();
                let all = std::iter::once((None, all.to_string()));
                let options = options.iter().cloned();
                let options = all.chain(options.map(|(value, text)| (Some(value), text)));
                let entries = options.map(|(value, text)| {
                    let (entity, trigger) = (entity.clone(), trigger.clone());
                    let is_now = value == now;
                    Entry::action(text, move |_, cx| {
                        entity.update(cx, |this, cx| {
                            let value = value.clone();
                            this.change_trigger(None, &trigger, |when| set(when, value), cx);
                        });
                    })
                    .checked(is_now)
                });
                this.show_menu(entries.collect(), event.position(), window, cx);
            }));
            Some(keyboard(menu, theme).into_any_element())
        };
        let names = info.map(|info| info.names.as_slice());
        let set_name = |when: &mut When, new| {
            if let When::Event { name, .. } = when {
                *name = new;
            }
        };
        let set_part = |when: &mut When, new: Option<String>| {
            if let When::Event { of, to, .. } = when {
                if *of != new {
                    *to = None;
                }
                *of = new;
            }
        };
        let parts = info.map(|info| info.parts.as_slice());
        let mut controls = Vec::new();
        controls.extend(choice("event", "Every event", names, name, set_name, cx));
        controls.extend(choice("part", "Any change", parts, of, set_part, cx));
        if of.is_some() {
            let key = Key::Routine(RoutineKey::To(trigger.id.clone()));
            let value = self.text_box(&key, theme, window, cx).w(px(160.));
            // They stay on one line.
            let value = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child("changes to")
                .child(value);
            controls.push(value.into_any_element());
        }
        controls
    }

    fn only_if(
        &self,
        routine: &Routine,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(condition) = &routine.only_if else {
            let add = keyboard(button("Add a condition…", theme), theme).on_click(cx.listener(
                |this, event: &ClickEvent, window, cx| {
                    let choose: Choose = Rc::new(|this, kind, cx| {
                        let new = new_test(kind);
                        this.change_routine(None, |routine| routine.only_if = Some(new), cx);
                    });
                    this.choose_condition(event.position(), choose, window, cx);
                },
            ));
            return vec![div().flex().child(add).into_any_element()];
        };
        let holder = Holder::OnlyIf(routine.id.clone());
        let editor = self.condition_box(&holder, condition, &[], theme, window, cx);
        let remove = tool("remove only if", Icon::X, theme)
            .tooltip(tip("Always, without a condition"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.change_routine(None, |routine| routine.only_if = None, cx);
            }));
        let row = div()
            .flex()
            .gap(px(8.))
            .child(div().flex_1().min_w_0().child(editor))
            .child(remove);
        vec![row.into_any_element()]
    }

    fn does(
        &self,
        routine: &Arc<Routine>,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let is_script = matches!(routine.does, Does::Script { .. });
        let kinds = [("Actions", false), ("Script", true)];
        let kinds = segments("does", theme).children(kinds.map(|(name, script)| {
            segment(name, script == is_script, theme).on_click(cx.listener(
                move |this, _, _, cx| {
                    if script == is_script {
                        return;
                    }
                    let does = if script {
                        Does::Script {
                            js: EXAMPLE.into(),
                            wants: Vec::new(),
                        }
                    } else {
                        Does::Actions { steps: Vec::new() }
                    };
                    this.change_routine(None, |routine| routine.does = does, cx);
                },
            ))
        }));
        let mut rows = vec![div().flex().child(kinds).into_any_element()];
        match item_of_script(routine) {
            Some(script) => {
                let id = routine.id.clone();
                let edit = keyboard(button("Edit code…", theme), theme)
                    .on_click(cx.listener(move |this, _, _, cx| this.open_code(&id, cx)));
                let help = web_link("help script", "What a script can do", HELP.into(), theme);
                rows.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(14.))
                        .child(edit)
                        .child(help)
                        .into_any_element(),
                );
                let grants = self.item_grants(&script, theme, cx);
                rows.extend(grants.map(IntoElement::into_any_element));
            }
            None => rows.extend(self.steps(routine, theme, window, cx)),
        }
        rows.extend(self.deck_of_routine(routine, theme, cx));
        rows
    }

    fn steps(
        &self,
        routine: &Routine,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let steps = steps_of(routine);
        let count = steps.len();
        let rows = steps.iter().enumerate().map(|(at, step)| {
            let move_to = |to: usize, icon, text: &'static str, cx: &mut Context<Self>| {
                tool(format!("{text} {at}"), icon, theme)
                    .tooltip(tip(text))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let change = |steps: &mut Vec<Step>| {
                            if at.max(to) < steps.len() {
                                steps.swap(at, to);
                            }
                        };
                        this.change_steps(change, cx);
                    }))
            };
            let up = (at > 0).then(|| move_to(at - 1, Icon::ArrowUp, "Move up", cx));
            let down = (at + 1 < count).then(|| move_to(at + 1, Icon::ArrowDown, "Move down", cx));
            let remove = tool(format!("remove step {at}"), Icon::X, theme)
                .tooltip(tip("Remove this step"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let change = |steps: &mut Vec<Step>| {
                        if at < steps.len() {
                            steps.remove(at);
                        }
                    };
                    this.change_steps(change, cx);
                }));
            let (what, settings) = match step {
                Step::Wait { .. } => {
                    let key = Key::Routine(RoutineKey::Wait(at));
                    let what = div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child("Wait")
                        .child(self.number_box(key, theme, window, cx))
                        .child("seconds");
                    (what, None)
                }
                Step::Action { item } => {
                    let info = self.info(&item.action);
                    let color = if info.is_some() {
                        theme.text
                    } else {
                        theme.danger
                    };
                    let what = div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(self.icon_of(item)(16., color))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(color)
                                .child(self.name_of(item)),
                        );
                    let has_fields = info.is_some_and(|info| {
                        !info.fields.is_empty() || info.settings_page.is_some()
                    });
                    let settings = has_fields.then(|| {
                        let extra = Some(item.id.as_str());
                        div()
                            .pl(px(26.))
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(self.own_fields(item, extra, false, theme, window, cx))
                            .child(self.own_fields(item, extra, true, theme, window, cx))
                    });
                    (what, settings)
                }
            };
            div()
                .id(("step", at))
                .debug_selector(|| format!("step {at}"))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .min_h(px(ROW))
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(what.flex_1().min_w_0())
                        .children(up)
                        .children(down)
                        .child(remove),
                )
                .children(settings)
                .into_any_element()
        });
        let mut rows: Vec<_> = rows.collect();
        let add = keyboard(button("Add an action…", theme), theme)
            .on_click(cx.listener(|this, _, window, cx| this.add_step(window, cx)));
        let wait = keyboard(button("Add a pause", theme), theme).on_click(cx.listener(
            |this, _, _, cx| {
                this.push_step(Step::Wait { time: 1000 }, cx);
            },
        ));
        rows.push(
            div()
                .flex()
                .gap(px(8.))
                .child(add)
                .child(wait)
                .into_any_element(),
        );
        rows
    }

    /// Only with several decks there is something to choose.
    fn deck_of_routine(
        &self,
        routine: &Routine,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.decks.len() < 2 && routine.deck.is_none() {
            return None;
        }
        const USUAL: &str = "The one where it starts";
        let mut decks: Vec<(Option<String>, String)> = vec![(None, USUAL.into())];
        let known = self.decks.iter().map(|status| &status.deck);
        decks.extend(known.map(|deck| (Some(deck.id.clone()), deck.name.clone())));
        if decks.iter().all(|(id, _)| *id != routine.deck) {
            decks.push((routine.deck.clone(), "A deck that is not connected".into()));
        }
        let now = decks.iter().find(|(id, _)| *id == routine.deck);
        let name = now.map_or_else(String::new, |(_, name)| name.clone());
        let current = routine.deck.clone();
        let menu = drop_button("deck of routine", name, None, theme).on_click(cx.listener(
            move |this, event: &ClickEvent, window, cx| {
                let entity = cx.entity();
                let entries = decks.iter().cloned().map(|(id, name)| {
                    let entity = entity.clone();
                    let is_now = id == current;
                    Entry::action(name, move |_, cx| {
                        let id = id.clone();
                        entity.update(cx, |this, cx| {
                            this.change_routine(None, |routine| routine.deck = id, cx);
                        });
                    })
                    .checked(is_now)
                });
                this.show_menu(entries.collect(), event.position(), window, cx);
            },
        ));
        let row = row("Deck", "", theme).child(keyboard(menu, theme));
        Some(row.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn days_and_values() {
        assert_eq!(with_day(&[], 7), [1, 2, 3, 4, 5, 6]);
        assert_eq!(with_day(&[1, 2, 3, 4, 5, 7], 6), Vec::<u8>::new());
        assert_eq!(with_day(&[3], 1), [1, 3]);
        assert_eq!(on_days(&[1, 3]), " on Mon, Wed");
        assert_eq!(value_from("5"), Some(json!(5)));
        assert_eq!(value_from("true"), Some(json!(true)));
        assert_eq!(value_from("[1]"), Some(json!("[1]")));
        assert_eq!(value_from(""), None);
    }
}
