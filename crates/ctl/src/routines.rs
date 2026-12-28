// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Routines: what usrdeck does by itself.

use serde_json::Value;
use usrdeck_core::api::Topic;
use usrdeck_core::grant::{CodeState, SubjectKind};
use usrdeck_core::ipc::Call;
use usrdeck_core::routine::{Does, Routine, RoutineState, Step, Trigger, When};

use crate::cli::{Cli, RoutineCommand};
use crate::client::Client;
use crate::plugins::{allow, permissions, read};
use crate::session::find;
use crate::{Problem, done, json, print};

const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

pub fn routine(cli: &Cli, client: &mut Client, command: &RoutineCommand) -> Result<(), Problem> {
    let named = |client: &mut Client, name: &str| -> Result<Routine, Problem> {
        let all: Vec<Routine> = client.get(Call::Routines)?;
        let found = find(&all, name, "routine", |own| (&own.id, &own.name))?;
        Ok(found.clone())
    };
    let kind = SubjectKind::Routine;
    match command {
        RoutineCommand::List => {
            let all: Vec<Routine> = client.get(Call::Routines)?;
            let states: Vec<RoutineState> = client.get(Call::RoutineStates)?;
            print(cli, &json(&states)?, &list(&all, &states))
        }
        RoutineCommand::Show { routine } => {
            let routine = named(client, routine)?;
            print(cli, &json(&routine)?, &words(&routine))
        }
        RoutineCommand::Run { routine } => {
            let routine = named(client, routine)?.id;
            done(cli, client, Call::RunRoutine { routine })
        }
        RoutineCommand::Stop { routine } => {
            let id = named(client, routine)?.id;
            done(cli, client, Call::StopRoutine { id })
        }
        RoutineCommand::On { routine } | RoutineCommand::Off { routine } => {
            let on = matches!(command, RoutineCommand::On { .. });
            let routine = named(client, routine)?;
            done(cli, client, Call::SaveRoutine(Routine { on, ..routine }))
        }
        RoutineCommand::Save { file } => {
            let text = read(file)?;
            let routine = serde_json::from_str::<Routine>(&text);
            let routine = routine.map_err(|error| format!("this is no routine: {error}"))?;
            let script = routine.does.settings();
            let item = routine.id.clone();
            client.call(Call::SaveRoutine(routine))?;
            // The first call leaves the code of a known routine alone.
            let Some(settings) = script else {
                return print(cli, &Value::Null, "");
            };
            save_code(cli, client, item, settings)
        }
        RoutineCommand::Script { routine, js, wants } => {
            let routine = named(client, routine)?;
            let settings = routine.does.settings();
            let mut settings = settings.ok_or("this routine has a list of actions, no script")?;
            let Some(js) = js else {
                if wants.is_some() {
                    return Err("give the script too, with --js".into());
                }
                let text = settings["js"].as_str().unwrap_or_default();
                return print(cli, &settings, text);
            };
            settings["js"] = read(js)?.into();
            if let Some(wants) = wants {
                settings["wants"] = json(permissions(wants)?)?;
            }
            save_code(cli, client, routine.id, settings)
        }
        RoutineCommand::Delete { routine } => {
            let id = named(client, routine)?.id;
            done(cli, client, Call::DeleteRoutine { id })
        }
        RoutineCommand::Allow { routine, only, yes } => {
            let id = named(client, routine)?.id;
            allow(cli, client, kind, &id, only, *yes)
        }
        RoutineCommand::Forbid { routine } => {
            let subject = named(client, routine)?.id;
            done(cli, client, Call::Revoke { kind, subject })
        }
    }
}

fn save_code(cli: &Cli, client: &mut Client, item: String, settings: Value) -> Result<(), Problem> {
    let state: CodeState = client.get(Call::SaveCode { item, settings })?;
    let text = match &state.granted {
        Some(granted) if *granted == state.wants => "",
        Some(_) => "It wants more than it may do. See usrdeckctl routine allow",
        None => "It does not run before you allow it. See usrdeckctl routine allow",
    };
    print(cli, &json(&state)?, text)
}

fn list(all: &[Routine], states: &[RoutineState]) -> String {
    if all.is_empty() {
        return "There are no routines.".into();
    }
    let lines = all.iter().map(|routine| {
        let state = states.iter().find(|state| state.id == routine.id);
        let is_running = state.is_some_and(|state| state.is_running);
        let how = match (is_running, routine.on) {
            (true, _) => "runs now",
            (false, true) => "on",
            (false, false) => "off",
        };
        let problem = state.and_then(|state| {
            let last = state.last.as_ref().and_then(|last| last.error.as_ref());
            state.problem.as_ref().or(last)
        });
        let problem = problem.map_or(String::new(), |problem| format!(", {problem}"));
        format!("{} ({}): {how}{problem}", routine.name, routine.id)
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn words(routine: &Routine) -> String {
    let mut lines = vec![format!("{} ({})", routine.name, routine.id)];
    lines.push(if routine.on { "On" } else { "Off" }.into());
    let triggers = routine.triggers.iter();
    lines.extend(triggers.map(|trigger| format!("When {}", when(trigger))));
    if routine.only_if.is_some() {
        lines.push("Only under a condition, see --json".into());
    }
    if let Some(deck) = &routine.deck {
        lines.push(format!("On the deck {deck}"));
    }
    match &routine.does {
        Does::Actions { steps } => lines.extend(steps.iter().map(|step| match step {
            Step::Action { item } => format!("  {}", item.action),
            Step::Wait { time } => format!("  wait {time} ms"),
        })),
        Does::Script { js, .. } => lines.push(js.clone()),
    }
    lines.join("\n")
}

fn when(trigger: &Trigger) -> String {
    match &trigger.when {
        When::Start => "usrdeck starts".into(),
        When::Time { at, days } if days.is_empty() => format!("it is {at}"),
        When::Time { at, days } => {
            let days = days.iter();
            let days = days.filter_map(|day| DAYS.get(usize::from(*day).checked_sub(1)?));
            let days: Vec<&str> = days.copied().collect();
            format!("it is {at} on {}", days.join(", "))
        }
        When::Every { minutes: 1 } => "a minute is over".into(),
        When::Every { minutes } => format!("{minutes} minutes are over, from midnight on"),
        When::Becomes { .. } => "a condition becomes true, see --json".into(),
        When::PageChanged => "another page opens".into(),
        When::ProfileChanged => "another profile opens".into(),
        When::DeckConnected => "a deck is connected".into(),
        When::DeckGone => "a deck is unplugged".into(),
        When::StandbyStarts => "standby starts".into(),
        When::StandbyEnds => "standby ends".into(),
        When::Key { key } => format!("somebody presses key {}", u32::from(*key) + 1),
        When::Dial { dial, turn } => {
            let does = if *turn { "turns" } else { "presses" };
            format!("somebody {does} dial {}", u32::from(*dial) + 1)
        }
        When::Event {
            topic, name, of, ..
        } => event(topic, name.as_deref(), of.as_deref()),
    }
}

fn event(topic: &Topic, name: Option<&str>, part: Option<&str>) -> String {
    let name = name.map_or(String::new(), |name| format!(" {name}"));
    match part {
        Some(part) => format!("{part} of the event {topic}{name} changes"),
        None => format!("the event {topic}{name} comes"),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_routine_in_words() {
        let routine: Routine = serde_json::from_value(json!({
            "id": "r", "name": "Work", "on": true,
            "triggers": [
                {"id": "a", "when": "time", "at": "08:00", "days": [1, 5]},
                {"id": "b", "when": "dial", "dial": 1},
                {"id": "c", "when": "event", "topic": "plugin:spotify", "name": "change",
                    "of": "title"},
            ],
            "does": {"do": "actions", "steps": [
                {"step": "action", "id": "i", "action": "builtin/page"},
                {"step": "wait", "time": 500},
            ]},
        }))
        .unwrap();
        let wanted = [
            "Work (r)",
            "On",
            "When it is 08:00 on Mon, Fri",
            "When somebody presses dial 2",
            "When title of the event plugin:spotify change changes",
            "  builtin/page",
            "  wait 500 ms",
        ];
        assert_eq!(words(&routine), wanted.join("\n"));
        assert_eq!(list(&[routine], &[]), "Work (r): on");
    }
}
