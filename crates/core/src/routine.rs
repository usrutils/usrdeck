// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Routines: something that usrdeck does by itself when something happens, at a time, or by hand.
//!
//! They are in a file of their own and not in profiles, so nobody gets one with an import.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::api::Topic;
use crate::block::{Condition, DEEPEST, MOST_TESTS, Test, TestState};
use crate::grant::{Permission, WANTS};
use crate::model::{Item, Look};

/// The action that starts a routine.
pub const ACTION: &str = "builtin/routine";

pub const MOST_ROUTINES: usize = 100;
/// Of one routine.
pub const MOST_TRIGGERS: usize = 16;
pub const MOST_STEPS: usize = 50;
/// Letters of a script.
pub const MOST_CODE: usize = 512 * 1024;
/// Of one `Step::Wait`, in milliseconds.
pub const LONGEST_WAIT: u32 = 30_000;
/// A run ends after this many seconds.
pub const LONGEST_RUN: u64 = 60;
/// After this many failures in a row, a routine is turned off.
pub const MOST_FAILURES: u32 = 3;
/// Starts in a minute, except for those with `ipc::Call::RunRoutine`.
pub const MOST_STARTS: usize = 30;

/// `routines.json`
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Routines {
    pub routines: Vec<Routine>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Routine {
    /// Unique, also among items. The user allows a script by it.
    pub id: String,
    pub name: String,
    /// Off: it only runs by hand.
    #[serde(default)]
    pub on: bool,
    #[serde(default)]
    pub triggers: Vec<Trigger>,
    /// When this is not true, a trigger does nothing. By hand it does not count.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only_if: Option<Condition>,
    /// The serial number of the deck that it is about. None: the one where it was started, or else
    /// the first one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deck: Option<String>,
    pub does: Does,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Trigger {
    /// Unique in the routine.
    pub id: String,
    #[serde(flatten)]
    pub when: When,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "when", rename_all = "kebab-case")]
pub enum When {
    /// usrdeck starts.
    Start,
    Time {
        /// Such as `07:30`, by the clock of the computer.
        at: String,
        /// From 1, Monday, to 7, Sunday. Empty: every day.
        #[serde(default)]
        days: Vec<u8>,
    },
    /// Counted from midnight, so 15 is each quarter of an hour.
    Every {
        minutes: u16,
    },
    /// It was not true, and now it is. What is true at the start does not count.
    Becomes {
        condition: Condition,
    },
    PageChanged,
    ProfileChanged,
    DeckConnected,
    DeckGone,
    StandbyStarts,
    StandbyEnds,
    /// Somebody presses it on the deck, whatever is on it. Counted from 0.
    Key {
        key: u8,
    },
    Dial {
        dial: u8,
        /// Turned, not pressed.
        #[serde(default)]
        turn: bool,
    },
    /// Something that pages can subscribe to, see `TopicInfo`.
    Event {
        topic: Topic,
        /// Of `FromProvider::Emit`, such as `change`. None: all of them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Only when this part of the event is another one than before, such as `title` or
        /// `channel.id`. The first one after the start does not count.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        of: Option<String>,
        /// Only when that part is this.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<Value>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case")]
pub enum Does {
    /// One after the other. It ends with the first one that cannot be started.
    Actions { steps: Vec<Step> },
    /// JavaScript, which runs only after the user allowed it.
    Script {
        js: String,
        #[serde(default)]
        wants: Vec<Permission>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)] // Only a few exist at a time.
#[serde(tag = "step", rename_all = "kebab-case")]
pub enum Step {
    /// Like a press on a key with this item. Actions with code of their own cannot be here, and
    /// not `ACTION` either.
    Action {
        #[serde(flatten)]
        item: Item,
    },
    Wait {
        /// In milliseconds.
        time: u32,
    },
}

/// How a routine is now.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RoutineState {
    pub id: String,
    pub is_running: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<LastRun>,
    /// When its time comes next, in milliseconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<i64>,
    /// Why it does not run, for people.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// Of `When::Becomes` and `Routine::only_if`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tests: Vec<TestState>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastRun {
    /// When it began, in milliseconds since 1970.
    pub at: i64,
    /// `Trigger::id`. None: by hand.
    pub trigger: Option<String>,
    /// None: it worked, or is still running.
    pub error: Option<String>,
}

/// What `When::Event` can have, for a list to choose from. Others work as well.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopicInfo {
    pub topic: Topic,
    /// For people.
    pub name: String,
    /// For `name`, with a text for people. Empty: this topic has no names.
    #[serde(default)]
    pub names: Vec<(String, String)>,
    /// For `of`, with a text for people.
    #[serde(default)]
    pub parts: Vec<(String, String)>,
}

/// A place on the deck for the changes of a routine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Spot {
    /// Counted from 0.
    Key { key: u8 },
    /// Without a widget on the strip.
    Dial { dial: u8 },
    Strip {
        x: u32,
        width: u32,
        #[serde(default)]
        dials: Vec<u8>,
    },
    /// Behind the whole strip. It is always `true`.
    Behind { background: bool },
}

/// Something new on the deck.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewItem {
    pub action: String,
    #[serde(default)]
    pub settings: Value,
    #[serde(default)]
    pub look: Look,
}

/// What is on the deck now. Without the settings, because there can be passwords in them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShownItem {
    pub spot: Spot,
    pub id: String,
    pub action: String,
    pub look: Look,
}

/// Hour and minute.
pub fn time_of(text: &str) -> Option<(i8, i8)> {
    let (hour, minute) = text.split_once(':')?;
    let part = |text: &str, most: i8| {
        let is_plain = (1..=2).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
        let number: i8 = text.parse().ok()?;
        (is_plain && number <= most).then_some(number)
    };
    let minute = Some(minute).filter(|minute| minute.len() == 2)?;
    Some((part(hour, 23)?, part(minute, 59)?))
}

impl Does {
    /// As settings of an item with code have them. None: there is no code.
    pub fn settings(&self) -> Option<Value> {
        match self {
            Self::Script { js, wants } => Some(json!({"js": js, WANTS: wants})),
            Self::Actions { .. } => None,
        }
    }
}

impl Routine {
    pub fn conditions(&self) -> impl Iterator<Item = &Condition> {
        let own = self
            .triggers
            .iter()
            .filter_map(|trigger| match &trigger.when {
                When::Becomes { condition } => Some(condition),
                _ => None,
            });
        own.chain(&self.only_if)
    }

    pub fn tests(&self) -> impl Iterator<Item = &Test> {
        self.conditions().flat_map(Condition::tests)
    }

    /// Why it cannot be saved, for people.
    pub fn check(&self) -> Result<(), String> {
        if self.id.is_empty() {
            return Err("the routine has no id".into());
        }
        if self.name.trim().is_empty() {
            return Err("the routine needs a name".into());
        }
        if self.triggers.len() > MOST_TRIGGERS {
            return Err(format!("a routine can have {MOST_TRIGGERS} triggers"));
        }
        for (place, trigger) in self.triggers.iter().enumerate() {
            let others = &self.triggers[..place];
            if trigger.id.is_empty() || others.iter().any(|other| other.id == trigger.id) {
                return Err("every trigger needs an id of its own".into());
            }
            trigger.when.check()?;
        }
        let tests: Vec<&Test> = self.tests().collect();
        for (place, test) in tests.iter().enumerate() {
            if test.id.is_empty() || tests[..place].iter().any(|other| other.id == test.id) {
                return Err("every condition needs an id of its own".into());
            }
        }
        if tests.len() > MOST_TESTS {
            return Err(format!("a routine can have {MOST_TESTS} conditions"));
        }
        if self
            .conditions()
            .any(|condition| condition.depth() > DEEPEST)
        {
            return Err(format!("groups can be {DEEPEST} deep"));
        }
        match &self.does {
            Does::Actions { steps } if steps.len() > MOST_STEPS => {
                Err(format!("a routine can have {MOST_STEPS} steps"))
            }
            Does::Actions { steps } => steps.iter().try_for_each(Step::check),
            Does::Script { js, .. } if js.len() > MOST_CODE => {
                Err("the code is longer than 512 KiB".into())
            }
            Does::Script { .. } => Ok(()),
        }
    }
}

impl When {
    fn check(&self) -> Result<(), String> {
        match self {
            Self::Time { at, .. } if time_of(at).is_none() => {
                Err(format!("{at:?} is no time, it looks like 07:30"))
            }
            Self::Time { days, .. } if days.iter().any(|day| !(1..=7).contains(day)) => {
                Err("the days go from 1, Monday, to 7, Sunday".into())
            }
            Self::Every { minutes } if !(1..=24 * 60).contains(minutes) => {
                Err("the minutes go from 1 to 1440".into())
            }
            _ => Ok(()),
        }
    }
}

impl Step {
    fn check(&self) -> Result<(), String> {
        match self {
            Self::Wait { time } if *time > LONGEST_WAIT => {
                Err(format!("a step can wait {} seconds", LONGEST_WAIT / 1000))
            }
            // It would start a chain that nobody can follow.
            Self::Action { item } if item.action == ACTION => {
                Err("a routine cannot start another one".into())
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn routine(text: Value) -> Routine {
        serde_json::from_value(text).unwrap()
    }

    #[test]
    fn it_is_easy_to_write_by_hand() {
        let morning = routine(json!({
            "id": "r", "name": "Morning", "on": true,
            "triggers": [
                {"id": "a", "when": "time", "at": "07:30", "days": [1, 5]},
                {"id": "b", "when": "becomes", "condition": {"id": "t", "kind": "when/page",
                    "settings": {"page": "p"}}},
                {"id": "c", "when": "event", "topic": "plugin:spotify", "name": "change",
                    "of": "title"},
                {"id": "d", "when": "standby-ends"},
            ],
            "does": {"do": "actions", "steps": [
                {"step": "wait", "time": 500},
                {"step": "action", "id": "i", "action": "builtin/open", "settings": {"a": 1}},
            ]},
        }));
        let text = serde_json::to_value(&morning).unwrap();
        assert_eq!(text["triggers"][2]["topic"], "plugin:spotify");
        assert_eq!(text["does"]["steps"][1]["id"], "i");
        assert_eq!(routine(text), morning);
        assert_eq!(morning.tests().count(), 1);
        assert_eq!(morning.check(), Ok(()));
        assert_eq!(morning.does.settings(), None);
        let script = routine(
            json!({"id": "r", "name": "S", "does": {"do": "script", "js": "1",
            "wants": ["deck"]}}),
        );
        assert!(!script.on);
        let settings = json!({"js": "1", "wants": ["deck"]});
        assert_eq!(script.does.settings(), Some(settings));
    }

    #[test]
    fn what_cannot_work_is_not_saved() {
        let with = |triggers: Value| {
            routine(json!({"id": "r", "name": "N", "triggers": triggers,
                "does": {"do": "actions", "steps": []}}))
        };
        let test = json!({"id": "t", "kind": "when/page"});
        let wrong = [
            json!([{"id": "a", "when": "time", "at": "7:5"}]),
            json!([{"id": "a", "when": "time", "at": "24:00"}]),
            json!([{"id": "a", "when": "time", "at": "07:00", "days": [0]}]),
            json!([{"id": "a", "when": "every", "minutes": 0}]),
            json!([{"id": "", "when": "start"}]),
            json!([{"id": "a", "when": "start"}, {"id": "a", "when": "deck-gone"}]),
            json!([{"id": "a", "when": "becomes", "condition": {"all": [test, test]}}]),
        ];
        for triggers in wrong {
            assert!(with(triggers.clone()).check().is_err(), "{triggers}");
        }
        assert_eq!(time_of("7:05"), Some((7, 5)));
        for text in ["+7:05", "07:060", "0700", "-1:00", ""] {
            assert_eq!(time_of(text), None, "{text}");
        }
        let chain = json!({"id": "r", "name": "N", "does": {"do": "actions", "steps": [
            {"step": "action", "id": "i", "action": ACTION}]}});
        assert!(routine(chain).check().is_err());
    }

    #[test]
    fn places_are_told_apart() {
        let strip = Spot::Strip {
            x: 0,
            width: 200,
            dials: vec![0],
        };
        let spots = [
            (json!({"key": 3}), Spot::Key { key: 3 }),
            (json!({"dial": 1}), Spot::Dial { dial: 1 }),
            (
                json!({"background": true}),
                Spot::Behind { background: true },
            ),
            (json!({"x": 0, "width": 200, "dials": [0]}), strip),
        ];
        for (text, spot) in spots {
            assert_eq!(serde_json::from_value::<Spot>(text.clone()).unwrap(), spot);
            assert_eq!(serde_json::to_value(&spot).unwrap(), text);
        }
        assert!(serde_json::from_value::<Spot>(json!({"x": 1})).is_err());
    }
}
