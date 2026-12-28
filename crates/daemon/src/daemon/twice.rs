// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Two presses right after each other. Where something wants them, the first one waits until it is
//! clear that no second one comes. Everywhere else nothing waits.

use super::*;

/// From the first release until the second press, and how long a press can take before it is one
/// that somebody holds.
const WAIT: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Control {
    Key(u8),
    Dial(u8),
    Strip,
}

/// A press that waits, with its release if that was there already.
pub(super) struct Waiting {
    item: String,
    inputs: Vec<Input>,
    connection: Option<u64>,
    pub(super) until: Instant,
}

impl Daemon {
    /// True: it waits, or it was the second one.
    pub(super) fn press_waits(&mut self, input: Input, connection: Option<u64>) -> bool {
        let now = Instant::now();
        let control = match input {
            Input::KeyDown { key } => Control::Key(key),
            Input::DialDown { dial } => Control::Dial(dial),
            Input::Tap { long: false, .. } => Control::Strip,
            Input::KeyUp { .. } | Input::DialUp { .. } => return false,
            Input::DialTurn { .. } | Input::Tap { .. } | Input::Swipe { .. } => {
                // Whoever gets this has to know about the press before it.
                self.use_waiting(|_, _| true);
                return false;
            }
        };
        let item = self.pressed_item(input);
        let first = self.desk.waiting.get(&control);
        if first.is_some_and(|first| Some(&first.item) == item.as_ref() && now < first.until) {
            self.desk.waiting.remove(&control);
            // The release does nothing.
            let held = Held::new(Vec::new(), connection);
            match control {
                Control::Key(key) => drop(self.desk.keys.insert(key, held)),
                Control::Dial(dial) => drop(self.desk.dials.insert(dial, held)),
                Control::Strip => {}
            }
            if let Some(item) = item {
                self.press_twice(&item);
            }
            return true;
        }
        // In the order in which somebody pressed them. That can open another page.
        self.use_waiting(|_, _| true);
        let is_held = match control {
            Control::Key(key) => self.desk.keys.contains_key(&key),
            Control::Dial(dial) => self.desk.dials.contains_key(&dial),
            Control::Strip => false,
        };
        let item = self.pressed_item(input);
        let Some(item) = item.filter(|item| !is_held && self.wants_two(item)) else {
            return false;
        };
        let first = Waiting {
            item,
            inputs: vec![input],
            connection,
            until: now + WAIT,
        };
        self.desk.waiting.insert(control, first);
        true
    }

    /// True: the press before it still waits, so this does too.
    pub(super) fn release_waits(&mut self, input: Input) -> bool {
        let control = match input {
            Input::KeyUp { key } => Control::Key(key),
            Input::DialUp { dial } => Control::Dial(dial),
            _ => return false,
        };
        let Some(first) = self.desk.waiting.get_mut(&control) else {
            return false;
        };
        if first.inputs.len() == 1 {
            first.inputs.push(input);
            first.until = Instant::now() + WAIT;
        }
        true
    }

    /// These were no double presses.
    pub(super) fn use_waiting(&mut self, which: impl Fn(Control, &Waiting) -> bool) {
        let ended = self
            .desk
            .waiting
            .extract_if(.., |at, first| which(*at, first));
        for (_, first) in ended.collect::<Vec<_>>() {
            // Another page may be open by now.
            let item = first
                .inputs
                .first()
                .and_then(|input| self.pressed_item(*input));
            if item.is_some_and(|item| item == first.item) {
                for input in first.inputs {
                    self.use_input(input, first.connection);
                }
            }
        }
    }

    /// What is still down goes to nobody any more, like `release`.
    pub(super) fn forget_waiting(&mut self, which: impl Fn(&Held) -> bool) {
        self.desk.waiting.retain(|control, first| {
            let is_down = *control != Control::Strip && first.inputs.len() == 1;
            !(is_down && which(&Held::new(Vec::new(), first.connection)))
        });
    }

    fn pressed_item(&self, input: Input) -> Option<String> {
        match input {
            Input::KeyDown { key } => self
                .widget_of_key(key)
                .or_else(|| Some(self.desk.now.keys.get(&key)?.id.clone())),
            Input::DialDown { dial } => self.dial_item(dial),
            Input::Tap { x, .. } => {
                let (item, ..) = self.widget_at(x)?;
                // The buttons of a menu are not the item.
                (!self.is_menu_open(&item)).then_some(item)
            }
            _ => None,
        }
    }

    fn wants_two(&self, id: &str) -> bool {
        if self.goals(id, Gesture::PressTwice).1 {
            return true;
        }
        let item = self.desk.now.find(id);
        item.is_some_and(|item| {
            let info = self.info(&item.action);
            info.is_some_and(|info| info.takes_two(&item.settings, &self.layout_deck()))
        })
    }

    fn press_twice(&mut self, id: &str) {
        let (items, has_extras) = self.goals(id, Gesture::PressTwice);
        if has_extras {
            // On a key alone there is no dial.
            let is_key = self.desk.now.keys.values().any(|item| item.id == id);
            let dial = if is_key { 0 } else { self.position(id) };
            self.press_and_release(items, dial);
        } else {
            self.send_all(items, |item| ToProvider::PressedTwice { item });
        }
    }
}
