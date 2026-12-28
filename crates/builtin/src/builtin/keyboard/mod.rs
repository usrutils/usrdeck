// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Presses keys for the user, on a thread of its own. Each system has its own way to do so.

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod system;

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};

use super::layout::media;
use crate::worker::{Out, spawn};
use system::Keys;

enum Order {
    Wake,
    Sleep,
    /// Hold a combination until `Release`.
    Hold {
        item: String,
        keys: String,
    },
    Release {
        item: String,
    },
    Press {
        item: String,
        keys: String,
    },
    Media {
        item: String,
        key: String,
    },
    Text {
        item: String,
        text: String,
    },
}

/// Gives orders to the thread with the keyboard.
#[derive(Clone)]
pub struct Keyboard {
    orders: Sender<Order>,
}

impl Keyboard {
    pub fn start(out: Out) -> Self {
        let (orders, inbox) = channel();
        spawn("keyboard", move || Hands::new(out).run(inbox));
        Self { orders }
    }

    fn order(&self, order: Order) {
        let _ = self.orders.send(order);
    }

    /// Makes the keyboard before the first press, so that one is not late.
    pub fn wake(&self) {
        self.order(Order::Wake);
    }

    pub fn sleep(&self) {
        self.order(Order::Sleep);
    }

    pub fn hold(&self, item: &str, keys: &str) {
        let (item, keys) = (item.into(), keys.into());
        self.order(Order::Hold { item, keys });
    }

    pub fn release(&self, item: &str) {
        self.order(Order::Release { item: item.into() });
    }

    pub fn press(&self, item: &str, keys: &str) {
        let (item, keys) = (item.into(), keys.into());
        self.order(Order::Press { item, keys });
    }

    pub fn media(&self, item: &str, key: &str) {
        let (item, key) = (item.into(), key.into());
        self.order(Order::Media { item, key });
    }

    pub fn text(&self, item: &str, text: &str) {
        let (item, text) = (item.into(), text.into());
        self.order(Order::Text { item, text });
    }
}

/// The thread with the keyboard.
struct Hands {
    out: Out,
    keys: Keys,
    held: HashMap<String, Vec<u16>>,
}

impl Hands {
    fn new(out: Out) -> Self {
        Self {
            out,
            keys: Keys::default(),
            held: HashMap::new(),
        }
    }

    fn run(mut self, inbox: Receiver<Order>) {
        for order in inbox {
            let (item, result) = match order {
                Order::Wake => {
                    // A press reports it when this does not work.
                    let _ = self.keys.open();
                    continue;
                }
                Order::Sleep => {
                    let held = std::mem::take(&mut self.held);
                    self.keys.close(held.into_values().flatten().collect());
                    continue;
                }
                Order::Hold { item, keys } => {
                    let result = self.hold(&item, &keys);
                    (item, result)
                }
                Order::Release { item } => {
                    let result = self.release(&item);
                    (item, result)
                }
                Order::Press { item, keys } => {
                    let result = self.hold(&item, &keys);
                    let result = result.and_then(|()| self.release(&item));
                    (item, result)
                }
                Order::Media { item, key } => {
                    let code = media(&key).ok_or_else(|| format!("There is no key {key:?}"));
                    let result =
                        code.and_then(|code| self.keys.emit(&[(code, true), (code, false)]));
                    (item, result)
                }
                Order::Text { item, text } => {
                    let result = self.keys.text(&text);
                    (item, result)
                }
            };
            self.out.result(&item, result);
        }
    }

    fn hold(&mut self, item: &str, keys: &str) -> Result<(), String> {
        self.release(item)?;
        let keys = self.keys.layout()?.shortcut(keys)?;
        self.held.insert(item.into(), keys.clone());
        let down: Vec<_> = keys.iter().map(|key| (*key, true)).collect();
        self.keys.emit(&down)
    }

    fn release(&mut self, item: &str) -> Result<(), String> {
        let Some(keys) = self.held.remove(item) else {
            return Ok(());
        };
        let up: Vec<_> = keys.iter().rev().map(|key| (*key, false)).collect();
        self.keys.emit(&up)
    }
}
