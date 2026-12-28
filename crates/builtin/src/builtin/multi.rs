// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Does several things one after the other.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;
use usrdeck_core::action::ActionInfo;
use usrdeck_core::provider::Command;

use super::keyboard::Keyboard;
use super::{Action, Context, Now, run};
use crate::fields;
use crate::pen::{Pen, TEXT};
use crate::worker::{Out, spawn, text};

const STEPS: usize = 8;
/// Longer waits are a mistake, and nothing could stop them.
const LONGEST: u64 = 60_000;

pub fn info() -> ActionInfo {
    let kinds = [
        ("", "Nothing"),
        ("hotkey", "Press keys"),
        ("text", "Type a text"),
        ("run", "Run a command"),
        ("open", "Open a file or address"),
        ("media", "Media key"),
        ("page", "Open a page"),
        ("profile", "Open a profile"),
        ("slide", "Change the slideshows"),
        ("brightness", "Set the brightness"),
        ("wait", "Wait"),
    ];
    let help = "Keys such as ctrl+c, a text, a command, play-pause, next, a page or profile id, \
                the number of a slide, percent, or milliseconds";
    let mut settings = vec![fields::text("name", "Name", "")];
    for step in 1..=STEPS {
        let (what, label) = (format!("do{step}"), format!("Step {step}"));
        settings.push(fields::choice(&what, &label, &kinds));
        let with = fields::text(&format!("with{step}"), "With", "ctrl+c");
        settings.push(fields::note(with, if step == 1 { help } else { "" }));
    }
    fields::action(
        "builtin/multi",
        "Several actions",
        "System",
        "list-checks",
        fields::ALL,
        "Up to eight steps, one after the other",
        settings,
    )
}

#[derive(Clone, Debug, PartialEq)]
struct Step {
    what: String,
    with: String,
}

#[derive(Default)]
pub struct Multi {
    name: String,
    steps: Vec<Step>,
    busy: Arc<AtomicBool>,
}

impl Action for Multi {
    fn settings(&mut self, settings: &Value) {
        self.name = text(settings, "name", "").into();
        self.steps = (1..=STEPS)
            .map(|step| Step {
                what: text(settings, &format!("do{step}"), "").into(),
                with: text(settings, &format!("with{step}"), "").into(),
            })
            .filter(|step| !step.what.is_empty())
            .collect();
    }

    fn press(&mut self, cx: &Context) {
        if self.steps.is_empty() {
            cx.out.failed(cx.item, "No steps are set");
            return;
        }
        // A second press while it runs would mix the steps.
        if self.busy.swap(true, Ordering::AcqRel) {
            return;
        }
        let (steps, busy) = (self.steps.clone(), self.busy.clone());
        let (item, out, keyboard) = (cx.item.to_string(), cx.out.clone(), cx.keyboard.clone());
        let thread = spawn("steps", move || {
            for step in &steps {
                if let Err(message) = take(step, &item, &out, &keyboard) {
                    out.failed(&item, message);
                    break;
                }
            }
            busy.store(false, Ordering::Release);
        });
        if thread.is_none() {
            self.busy.store(false, Ordering::Release);
        }
    }

    fn draw(&mut self, pen: &mut Pen, _now: Now) {
        pen.button("list-checks", TEXT, &self.name);
    }

    fn needs_keyboard(&self) -> bool {
        let typed = ["hotkey", "text", "media"];
        self.steps
            .iter()
            .any(|step| typed.contains(&step.what.as_str()))
    }
}

fn take(step: &Step, item: &str, out: &Out, keyboard: &Keyboard) -> Result<(), String> {
    let with = step.with.trim();
    let number = || {
        let number = with.trim_end_matches(['%', ' ']).parse::<u64>();
        number.map_err(|_| format!("{with:?} is not a number"))
    };
    match step.what.as_str() {
        "hotkey" => keyboard.press(item, with),
        "text" => keyboard.text(item, &step.with),
        "media" => keyboard.media(item, with),
        "run" => run::run(with, &run::Way::default(), item, out),
        "open" => run::open(with, item, out),
        "page" => out.command(match with {
            "" | "next" => Command::NextPage,
            "previous" => Command::PreviousPage,
            id => Command::Page { id: id.into() },
        }),
        "slide" => out.command(match with {
            "" | "next" => Command::NextSlide { show: None },
            "previous" => Command::PreviousSlide { show: None },
            _ => Command::Slide {
                show: None,
                index: (number()?.clamp(1, 1000) - 1) as u32,
            },
        }),
        "profile" => out.command(Command::Profile { id: with.into() }),
        "brightness" => out.command(Command::Brightness {
            value: number()?.min(100) as u8,
        }),
        "wait" => std::thread::sleep(Duration::from_millis(number()?.min(LONGEST))),
        other => return Err(format!("There is no step {other:?}")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::mpsc::channel;
    use usrdeck_core::provider::FromProvider;

    #[test]
    fn steps_run_in_order_and_stop_at_a_mistake() {
        let mut multi = Multi::default();
        multi.settings(&json!({
            "do1": "page", "with1": "previous", "do2": "wait", "with2": "5",
            "do4": "brightness", "with4": "40%", "do5": "wait", "with5": "soon",
            "do6": "page",
        }));
        assert_eq!(multi.steps.len(), 5);
        assert!(!multi.needs_keyboard());
        let (outbox, inbox) = channel();
        let out = Out::new("test", outbox);
        let keyboard = Keyboard::start(out.clone());
        let cx = Context {
            item: "a",
            now: Now::get(),
            out: &out,
            keyboard: &keyboard,
            link: None,
            sound: None,
            apps: &Default::default(),
        };
        multi.press(&cx);
        let next = || inbox.recv_timeout(Duration::from_secs(5)).unwrap().1;
        let command = |command| FromProvider::Command { command };
        assert_eq!(next(), command(Command::PreviousPage));
        assert_eq!(next(), command(Command::Brightness { value: 40 }));
        assert!(matches!(next(), FromProvider::Failed { .. }));
        assert!(inbox.recv_timeout(Duration::from_millis(50)).is_err());
    }
}
