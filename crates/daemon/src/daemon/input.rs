// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The deck comes and goes, and somebody uses it.

use super::*;

impl Daemon {
    pub(super) fn deck_event(&mut self, event: DeckEvent) {
        match event {
            DeckEvent::Connected(info) => {
                self.problem = None;
                if self.layout_deck() != info {
                    self.pictures.clear();
                }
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
                self.deck = None;
                self.problem = problem;
                self.arrange();
                self.tell_status();
            }
            DeckEvent::Input(input) => {
                if self.check(input).is_ok() {
                    self.input(input, None);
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
                let item = self.page().and_then(|page| page.keys.get(&key));
                let item = item.map(|item| item.id.clone());
                self.keys.insert(
                    key,
                    Held {
                        item: item.clone(),
                        connection,
                    },
                );
                if let Some(item) = item {
                    self.send(&item.clone(), ToProvider::KeyDown { item });
                }
            }
            Input::KeyUp { key } => {
                if let Some(item) = self.keys.remove(&key).and_then(|held| held.item) {
                    self.send(&item.clone(), ToProvider::KeyUp { item });
                }
            }
            Input::DialDown { dial } => {
                if self.dials.contains_key(&dial) {
                    return;
                }
                let item = self.dial_item(dial);
                self.dials.insert(
                    dial,
                    Held {
                        item: item.clone(),
                        connection,
                    },
                );
                if let Some(item) = item {
                    self.send(&item.clone(), ToProvider::DialDown { item, dial });
                }
            }
            Input::DialUp { dial } => {
                if let Some(item) = self.dials.remove(&dial).and_then(|held| held.item) {
                    self.send(&item.clone(), ToProvider::DialUp { item, dial });
                }
            }
            Input::DialTurn { dial, steps } => {
                let pressed = self.dials.contains_key(&dial);
                if let Some(item) = self.dial_item(dial) {
                    let message = ToProvider::DialTurn {
                        item: item.clone(),
                        dial,
                        steps,
                        pressed,
                    };
                    self.send(&item, message);
                }
            }
            Input::Tap { x, y, long } => {
                if let Some((item, start, _)) = self.widget_at(x) {
                    let x = x - start;
                    self.send(&item.clone(), ToProvider::Tap { item, x, y, long });
                }
            }
            Input::Swipe { from, to } => match self.widget_at(from.0) {
                Some((item, start, width)) => {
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

    pub(super) fn dial_item(&self, dial: u8) -> Option<String> {
        Some(self.page()?.dial(dial)?.id.clone())
    }

    /// The item, where it starts, and its width.
    pub(super) fn widget_at(&self, x: u32) -> Option<(String, u32, u32)> {
        let widget = self.page()?.widget_at(x)?;
        Some((widget.item.id.clone(), widget.x, widget.width))
    }

    /// Lets go of keys and dials, so that no action believes it is held forever.
    pub(super) fn release(&mut self, which: impl Fn(&Held) -> bool) {
        let keys: Vec<u8> = keys_of(&self.keys, &which);
        for key in keys {
            if let Some(item) = self.keys.remove(&key).and_then(|held| held.item) {
                self.send(&item.clone(), ToProvider::KeyUp { item });
            }
        }
        let dials: Vec<u8> = keys_of(&self.dials, &which);
        for dial in dials {
            if let Some(item) = self.dials.remove(&dial).and_then(|held| held.item) {
                self.send(&item.clone(), ToProvider::DialUp { item, dial });
            }
        }
    }

    /// To the provider of an item that is shown.
    pub(super) fn send(&mut self, item: &str, message: ToProvider) {
        let Some(shown) = self.shown.get(item).filter(|shown| shown.is_told) else {
            return;
        };
        let name = provider_of(&shown.slot.item.action);
        if let Some(worker) = self.workers.iter_mut().find(|worker| worker.name == name) {
            worker.send(message);
        }
    }
}
