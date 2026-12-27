// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The deck comes and goes, and somebody uses it.

use super::menu::Button;
use super::*;

impl Daemon {
    pub(super) fn deck_event(&mut self, event: DeckEvent) {
        match event {
            DeckEvent::Connected(info) => {
                self.problem = None;
                if self.layout_deck() != info {
                    self.pictures.clear();
                }
                self.stats.connected(&info);
                self.deck = Some(info);
                self.arrange();
                self.paint_all();
                self.tell_status();
            }
            DeckEvent::Disconnected(problem) => {
                if let Some(problem) = &problem {
                    eprintln!("usrdeckd: {problem}");
                }
                self.release(|held| held.connection.is_none());
                self.stats.disconnected();
                self.deck = None;
                self.problem = problem;
                self.arrange();
                self.tell_status();
            }
            DeckEvent::Input(input) => {
                if self.check(input).is_ok() {
                    let deck = self.layout_deck();
                    self.is_counting = self.stats.count(input, &deck);
                    self.input(input, None);
                    self.is_counting = false;
                }
            }
        }
    }

    /// Without a deck, the editor still gets pictures as a Stream Deck + would show them.
    pub(super) fn layout_deck(&self) -> DeckInfo {
        self.deck.clone().unwrap_or_else(Simulated::info)
    }

    pub(super) fn check(&self, input: Input) -> Result<(), String> {
        let deck = self.layout_deck();
        let is_on_strip = |(x, y): (u32, u32)| {
            let (width, height) = deck.strip.unwrap_or_default();
            x < width && y < height
        };
        let (what, is_there) = match input {
            Input::KeyDown { key } | Input::KeyUp { key } => (
                format!("key {}", u32::from(key) + 1),
                key < layout::keys(&deck),
            ),
            Input::DialTurn { dial, .. } | Input::DialDown { dial } | Input::DialUp { dial } => {
                (format!("dial {}", u32::from(dial) + 1), dial < deck.dials)
            }
            Input::Tap { x, y, .. } => (format!("place {x}, {y}"), is_on_strip((x, y))),
            Input::Swipe { from, .. } => {
                (format!("place {}, {}", from.0, from.1), is_on_strip(from))
            }
        };
        if is_there {
            Ok(())
        } else {
            Err(format!("the deck has no {what}"))
        }
    }

    pub(super) fn input(&mut self, input: Input, connection: Option<u64>) {
        self.tell(&Told::Input(input));
        match input {
            Input::KeyDown { key } => {
                if self.keys.contains_key(&key) {
                    return;
                }
                let item = self.now.keys.get(&key);
                let items: Vec<_> = item.map(|item| item.id.clone()).into_iter().collect();
                let held = Held {
                    items: items.clone(),
                    connection,
                };
                self.keys.insert(key, held);
                self.send_all(items, |item| ToProvider::KeyDown { item });
            }
            Input::KeyUp { key } => {
                if let Some(held) = self.keys.remove(&key) {
                    self.send_all(held.items, |item| ToProvider::KeyUp { item });
                }
            }
            Input::DialDown { dial } => {
                if self.dials.contains_key(&dial) {
                    return;
                }
                let item = self.dial_item(dial);
                let items = item.map(|item| self.goals(&item, Gesture::Press).0);
                let items = items.unwrap_or_default();
                let held = Held {
                    items: items.clone(),
                    connection,
                };
                self.dials.insert(dial, held);
                self.send_all(items, |item| ToProvider::DialDown { item, dial });
            }
            Input::DialUp { dial } => {
                if let Some(held) = self.dials.remove(&dial) {
                    self.send_all(held.items, |item| ToProvider::DialUp { item, dial });
                }
            }
            Input::DialTurn { dial, steps } => {
                let pressed = self.dials.contains_key(&dial);
                if let Some(item) = self.dial_item(dial) {
                    let (items, _) = self.goals(&item, Gesture::Turn);
                    self.send_all(items, |item| ToProvider::DialTurn {
                        item,
                        dial,
                        steps,
                        pressed,
                    });
                }
            }
            Input::Tap { x, y, long } => {
                if let Some((item, start, width)) = self.widget_at(x)
                    && !self.touch_menu(&item, x - start, width, long)
                {
                    self.tap(&item, (x - start, y), long);
                }
            }
            Input::Swipe { from, to } => match self.widget_at(from.0) {
                Some((item, start, width)) if self.is_menu_open(&item) => {
                    if from.0.abs_diff(to.0) < SWIPE {
                        self.touch_menu(&item, from.0 - start, width, false);
                    } else if to.0 < from.0 {
                        self.press_button(Button::Left);
                    } else {
                        self.press_button(Button::Right);
                    }
                }
                Some((item, start, width)) => {
                    let (items, has_extras) = self.goals(&item, Gesture::Swipe);
                    if has_extras {
                        if from.0.abs_diff(to.0) < SWIPE {
                            return self.tap(&item, (from.0 - start, from.1), false);
                        }
                        let dial = self.position(&item);
                        let steps = if to.0 < from.0 { 1 } else { -1 };
                        return self.send_all(items, |item| ToProvider::DialTurn {
                            item,
                            dial,
                            steps,
                            pressed: false,
                        });
                    }
                    // A swipe can end outside of the widget.
                    let inside = |(x, y): (u32, u32)| {
                        (x.saturating_sub(start).min(width.saturating_sub(1)), y)
                    };
                    let message = ToProvider::Swipe {
                        item: item.clone(),
                        from: inside(from),
                        to: inside(to),
                    };
                    self.send(&item, message);
                }
                // Like turning a page: the finger goes left for the next one.
                None if from.0.abs_diff(to.0) >= SWIPE => {
                    let command = if to.0 < from.0 {
                        Command::NextPage
                    } else {
                        Command::PreviousPage
                    };
                    let _ = self.command(command);
                }
                None => {}
            },
        }
    }

    /// Who gets a gesture on an item: its extras for that, or the item itself. The second value
    /// tells whether these are extras.
    fn goals(&self, id: &str, gesture: Gesture) -> (Vec<String>, bool) {
        let item = self.now.find(id);
        let extras = item.into_iter().flat_map(|item| item.extras_for(gesture));
        let extras: Vec<_> = extras.map(|extra| extra.id.clone()).collect();
        if extras.is_empty() {
            (vec![id.to_owned()], false)
        } else {
            (extras, true)
        }
    }

    /// The dial below an item.
    pub(super) fn position(&self, id: &str) -> u8 {
        let deck = self.layout_deck();
        self.shown
            .get(id)
            .map_or(0, |shown| shown.slot.position(&deck))
    }

    fn tap(&mut self, item: &str, (x, y): (u32, u32), long: bool) {
        let (items, has_extras) = self.goals(item, Gesture::Tap);
        if !has_extras {
            return self.send_all(items, |item| ToProvider::Tap { item, x, y, long });
        }
        let dial = self.position(item);
        self.send_all(items.clone(), |item| ToProvider::DialDown { item, dial });
        self.send_all(items, |item| ToProvider::DialUp { item, dial });
    }

    fn send_all(&mut self, items: Vec<String>, message: impl Fn(String) -> ToProvider) {
        for item in items {
            self.send(&item.clone(), message(item));
        }
    }

    pub(super) fn dial_item(&self, dial: u8) -> Option<String> {
        Some(self.now.dial(dial)?.id.clone())
    }

    /// The item, where it starts, and its width.
    pub(super) fn widget_at(&self, x: u32) -> Option<(String, u32, u32)> {
        let widget = self.now.widget_at(x)?;
        Some((widget.item.id.clone(), widget.x, widget.width))
    }

    /// Lets go of keys and dials, so that no action believes it is held forever.
    pub(super) fn release(&mut self, which: impl Fn(&Held) -> bool) {
        let keys: Vec<u8> = keys_of(&self.keys, &which);
        for key in keys {
            if let Some(held) = self.keys.remove(&key) {
                self.send_all(held.items, |item| ToProvider::KeyUp { item });
            }
        }
        let dials: Vec<u8> = keys_of(&self.dials, &which);
        for dial in dials {
            if let Some(held) = self.dials.remove(&dial) {
                self.send_all(held.items, |item| ToProvider::DialUp { item, dial });
            }
        }
    }

    /// To the provider of an item that is shown.
    pub(super) fn send(&mut self, item: &str, message: ToProvider) {
        let Some(shown) = self.shown.get(item).filter(|shown| shown.is_told) else {
            return;
        };
        let action = &shown.slot.item.action;
        let is_release = matches!(
            message,
            ToProvider::KeyUp { .. } | ToProvider::DialUp { .. }
        );
        if self.is_counting && !is_release {
            self.stats.count_action(action);
        }
        let name = provider_of(action);
        if let Some(worker) = self.workers.iter_mut().find(|worker| worker.name == name) {
            worker.send(message);
        }
    }
}
