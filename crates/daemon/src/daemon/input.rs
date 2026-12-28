// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Somebody uses a deck.

use usrdeck_core::model::Link;
use usrdeck_core::provider::PanelEvent;
use usrdeck_core::show::{Show, Slide};

use super::menu::Button;
use super::*;

impl Daemon {
    /// Without a deck, the editor still gets pictures, see `Daemon::layout`.
    pub(super) fn layout_deck(&self) -> DeckInfo {
        self.desk.deck.as_ref().unwrap_or(&self.layout).clone()
    }

    pub(super) fn check(&self, input: Input) -> Result<(), String> {
        let deck = self.layout_deck();
        let is_on_strip = |(x, y): (u32, u32)| {
            let (width, height) = deck.strip.unwrap_or_default();
            x < width && y < height
        };
        let (what, is_there) = match input {
            Input::KeyDown { key } | Input::KeyUp { key } => {
                (format!("key {}", u32::from(key) + 1), key < deck.keys())
            }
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
        if self.preview_input(input) || self.notice_input(input, Instant::now()) {
            return;
        }
        self.tell_here(&Told::Input(input));
        if self.standby_input(input, connection) {
            return;
        }
        if self.release_waits(input) {
            return self.begin_effect(input, Instant::now());
        }
        if self.flash_input(input, connection) || self.panel_input(input, connection) {
            return;
        }
        self.begin_effect(input, Instant::now());
        if !self.press_waits(input, connection) {
            self.use_input(input, connection);
        }
    }

    /// On the open page.
    pub(super) fn use_input(&mut self, input: Input, connection: Option<u64>) {
        match input {
            Input::KeyDown { key } => {
                if self.desk.keys.contains_key(&key) {
                    return;
                }
                if let Some(show) = self.show_of_key(key) {
                    return self.press_flip(key, &show, connection);
                }
                if let Some(widget) = self.widget_of_key(key) {
                    let dial = self.position(&widget);
                    let items = self.goals(&widget, Gesture::Press).0;
                    let held = Held {
                        as_dial: Some(dial),
                        ..Held::new(items.clone(), connection)
                    };
                    self.desk.keys.insert(key, held);
                    return self.send_all(items, |item| ToProvider::DialDown { item, dial });
                }
                let item = self.desk.item_on_key(key);
                let items: Vec<_> = item.map(|item| item.id.clone()).into_iter().collect();
                self.desk
                    .keys
                    .insert(key, Held::new(items.clone(), connection));
                if items.is_empty() {
                    self.turn_page_by_touch(key);
                }
                self.send_all(items, |item| ToProvider::KeyDown { item });
            }
            Input::KeyUp { key } => {
                if let Some(mut held) = self.desk.keys.remove(&key) {
                    self.send_key_up(key, &held);
                    if let Some(flip) = held.flip.take() {
                        self.end_flip(flip, &held, None);
                    }
                }
            }
            Input::DialDown { dial } => {
                if self.desk.dials.contains_key(&dial) {
                    return;
                }
                let item = self.dial_item(dial);
                if let Some(show) = self.show_of_dial(dial, item.as_deref()) {
                    let takes_turns = |item: &String| {
                        self.goals(item, Gesture::TurnPressed).1 || self.turns_pressed(item)
                    };
                    let is_late = item.as_ref().is_some_and(takes_turns);
                    let goals = item.map(|item| self.goals(&item, Gesture::Press).0);
                    let held = Held::new(vec![], connection);
                    let goals = goals.unwrap_or_default();
                    let (held, items) = self.flip_press(&show, goals, is_late, held);
                    let is_done = held.flip.is_none();
                    self.desk.dials.insert(dial, held);
                    self.send_all(items, |item| ToProvider::DialDown { item, dial });
                    if is_done {
                        self.change_by_hand(&show);
                    }
                    return;
                }
                let items = item.as_ref();
                let items = items.map(|item| self.goals(item, Gesture::Press).0);
                let is_late = item.is_some_and(|item| self.waits_for_turns(&item));
                let items = items.unwrap_or_default();
                let held = Held {
                    is_late,
                    ..Held::new(items.clone(), connection)
                };
                self.desk.dials.insert(dial, held);
                if !is_late {
                    self.send_all(items, |item| ToProvider::DialDown { item, dial });
                }
            }
            Input::DialUp { dial } => {
                if let Some(mut held) = self.desk.dials.remove(&dial) {
                    if let Some(flip) = held.flip.take() {
                        let items = held.items.clone();
                        self.send_all(items, |item| ToProvider::DialUp { item, dial });
                        return self.end_flip(flip, &held, Some(dial));
                    }
                    if held.is_late {
                        let items = held.items.clone();
                        self.send_all(items, |item| ToProvider::DialDown { item, dial });
                    }
                    self.send_all(held.items, |item| ToProvider::DialUp { item, dial });
                }
            }
            Input::DialTurn { dial, steps } => {
                let held = self.desk.dials.get_mut(&dial);
                let pressed = held.is_some();
                if let Some(held) = held {
                    // It is no press any more.
                    if held.is_late {
                        held.items.clear();
                    }
                    if held.is_late || held.flip.as_ref().is_some_and(|flip| flip.due().is_some()) {
                        held.flip = None;
                    }
                }
                if let Some(item) = self.dial_item(dial) {
                    let items = if pressed {
                        self.goals_of_pressed_turn(&item)
                    } else {
                        self.goals(&item, Gesture::Turn).0
                    };
                    self.send_all(items, |item| ToProvider::DialTurn {
                        item,
                        dial,
                        steps,
                        pressed,
                    });
                }
            }
            Input::Tap { x, y, long } => {
                let widget = self.widget_at(x);
                if let Some((item, start, width)) = &widget
                    && self.touch_menu(item, x - start, *width, long)
                {
                    return;
                }
                // Holding the finger is still for the widget, except on a toggle.
                if !self.flip_tap(x, y, long)
                    && let Some((item, start, _)) = widget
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
                _ if from.0.abs_diff(to.0) < SWIPE && self.flip_tap(from.0, from.1, false) => {}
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

    fn press_flip(&mut self, key: u8, show: &str, connection: Option<u64>) {
        let own = self.desk.base.show_on_key(key);
        let is_own = own.is_some_and(|own| own.id == show);
        let widget = self.widget_of_key(key).filter(|_| !is_own);
        let as_dial = widget.as_ref().map(|widget| self.position(widget));
        let items = match widget {
            Some(widget) => self.goals(&widget, Gesture::Press).0,
            None => {
                let item = self.desk.now.keys.get(&key).into_iter();
                item.map(|item| item.id.clone()).collect()
            }
        };
        let held = Held {
            as_dial,
            ..Held::new(vec![], connection)
        };
        let (held, items) = self.flip_press(show, items, false, held);
        let is_done = held.flip.is_none();
        self.desk.keys.insert(key, held);
        self.send_all(items, |item| match as_dial {
            Some(dial) => ToProvider::DialDown { item, dial },
            None => ToProvider::KeyDown { item },
        });
        if is_done {
            self.change_by_hand(show);
        }
    }

    /// The two touch keys of a Neo turn pages while nothing else is on them.
    fn turn_page_by_touch(&mut self, key: u8) {
        let deck = self.layout_deck();
        let first = deck.columns.saturating_mul(deck.rows);
        if key >= first {
            let is_forward = key + 1 == deck.keys();
            let _ = self.command(if is_forward {
                Command::NextPage
            } else {
                Command::PreviousPage
            });
        }
    }

    /// Who gets a gesture on an item: its extras for that, or the item itself. The second value
    /// tells whether these are extras.
    pub(super) fn goals(&self, id: &str, gesture: Gesture) -> (Vec<String>, bool) {
        let item = self.desk.now.find(id);
        let extras = item.into_iter().flat_map(|item| item.extras_for(gesture));
        let extras: Vec<_> = extras.map(|extra| extra.id.clone()).collect();
        if extras.is_empty() {
            (vec![id.to_owned()], false)
        } else {
            (extras, true)
        }
    }

    fn goals_of_pressed_turn(&self, id: &str) -> Vec<String> {
        let (items, has_extras) = self.goals(id, Gesture::TurnPressed);
        if has_extras || self.turns_pressed(id) {
            items
        } else {
            self.goals(id, Gesture::Turn).0
        }
    }

    /// The action of the item does something with turns while the dial is held down.
    fn turns_pressed(&self, id: &str) -> bool {
        let item = self.desk.now.find(id);
        let info = item.and_then(|item| self.info(&item.action));
        info.is_some_and(|info| info.turns_pressed)
    }

    /// Whether the press of its dial has to wait for the release. An action that takes pressed
    /// turns itself gets its own press at once, and sees by itself what comes after that.
    fn waits_for_turns(&self, id: &str) -> bool {
        self.goals(id, Gesture::TurnPressed).1
            || (self.turns_pressed(id) && self.goals(id, Gesture::Press).1)
    }

    /// The dial below an item.
    pub(super) fn position(&self, id: &str) -> u8 {
        let deck = self.layout_deck();
        self.desk
            .shown
            .get(id)
            .map_or(0, |shown| shown.slot.position(&deck))
    }

    pub(super) fn tap(&mut self, item: &str, (x, y): (u32, u32), long: bool) {
        let (items, has_extras) = self.goals(item, Gesture::Tap);
        if !has_extras {
            return self.send_all(items, |item| ToProvider::Tap { item, x, y, long });
        }
        let dial = self.position(item);
        self.press_and_release(items, dial);
    }

    pub(super) fn press_and_release(&mut self, items: Vec<String>, dial: u8) {
        self.send_all(items.clone(), |item| ToProvider::DialDown { item, dial });
        self.send_all(items, |item| ToProvider::DialUp { item, dial });
    }

    pub(super) fn send_all(&mut self, items: Vec<String>, message: impl Fn(String) -> ToProvider) {
        for item in items {
            self.send(&item.clone(), message(item));
        }
    }

    fn send_key_up(&mut self, key: u8, held: &Held) {
        if held.is_for_panel {
            self.tell_open_panel(PanelEvent::KeyUp { key });
        }
        for item in &held.items {
            self.send(item, held.key_up(item));
        }
    }

    /// Who gets the turns and presses of a dial: what is there itself, or an item on a key that is
    /// linked to it.
    pub(super) fn dial_item(&self, dial: u8) -> Option<String> {
        match self.desk.now.dial(dial) {
            Some(item) => Some(item.id.clone()),
            None => self.linked(Link::Dial(dial)),
        }
    }

    /// The slideshow that a press of this key changes: the one there, or that of a linked widget.
    fn show_of_key(&self, key: u8) -> Option<String> {
        let own = self.desk.base.show_on_key(key);
        let own = own.filter(|_| !self.desk.layer.covers_key(key));
        if let Some(show) = own.filter(|show| show.listens_to(Gesture::Press)) {
            return Some(show.id.clone());
        }
        self.show_of(&self.widget_of_key(key)?)
    }

    /// `item` is what gets the turns of the dial. On an empty slide there is none, but the dial
    /// still belongs to the place.
    fn show_of_dial(&self, dial: u8, item: Option<&str>) -> Option<String> {
        if let Some(item) = item {
            return self.show_of(item);
        }
        if self.desk.layer.covers_dial(dial, &self.layout_deck()) {
            return None;
        }
        let has_dial = |show: &&Show| {
            let mut widgets = show.slides.iter().flat_map(|slide| &slide.strip);
            widgets.any(|widget| widget.dials.contains(&dial))
        };
        let mut shows = self.desk.base.shows.iter().filter(has_dial);
        let show = shows.find(|show| show.listens_to(Gesture::Press))?;
        Some(show.id.clone())
    }

    /// The slideshow of a shown item, if a press changes it.
    fn show_of(&self, item: &str) -> Option<String> {
        let mut shows = self.desk.base.shows.iter();
        let show = shows.find(|show| {
            let mut items = show.slides.iter().flat_map(Slide::items);
            show.listens_to(Gesture::Press) && items.any(|own| own.id == item)
        })?;
        Some(show.id.clone())
    }

    pub(super) fn show_tapped(&self, x: u32) -> Option<String> {
        let show = self.desk.base.show_at(x);
        let show = show.filter(|_| !self.desk.layer.covers_strip(x));
        let show = show.filter(|show| show.listens_to(Gesture::Tap))?;
        Some(show.id.clone())
    }

    /// The widget that gets the presses of a key, because the key itself does nothing with them.
    pub(super) fn widget_of_key(&self, key: u8) -> Option<String> {
        let own = self.desk.item_on_key(key);
        let is_free = own.is_none_or(|item| {
            item.action.is_empty()
                || self
                    .info(&item.action)
                    .is_some_and(|info| info.ignores_press)
        });
        self.linked(Link::Key(key)).filter(|_| is_free)
    }

    /// The first one that has a place on this deck.
    fn linked(&self, link: Link) -> Option<String> {
        let mut items = self.desk.now.linked(link);
        let first = items.find(|item| self.desk.shown.contains_key(&item.id))?;
        Some(first.id.clone())
    }

    /// The item, where it starts, and its width.
    pub(super) fn widget_at(&self, x: u32) -> Option<(String, u32, u32)> {
        let widget = self.desk.now.widget_at(x)?;
        Some((widget.item.id.clone(), widget.x, widget.width))
    }

    /// Lets go of keys and dials, so that no action believes it is held forever.
    pub(super) fn release(&mut self, which: impl Fn(&Held) -> bool) {
        self.forget_waiting(&which);
        let keys: Vec<u8> = keys_of(&self.desk.keys, &which);
        for key in keys {
            if let Some(held) = self.desk.keys.remove(&key) {
                self.send_key_up(key, &held);
            }
        }
        let dials: Vec<u8> = keys_of(&self.desk.dials, &which);
        for dial in dials {
            // Nobody heard of a late press, and it does not count when it ends like this.
            if let Some(held) = self.desk.dials.remove(&dial).filter(|held| !held.is_late) {
                self.send_all(held.items, |item| ToProvider::DialUp { item, dial });
            }
        }
    }

    /// To the provider of an item that is shown.
    pub(super) fn send(&mut self, item: &str, message: ToProvider) {
        let Some(shown) = self.desk.shown.get(item).filter(|shown| shown.is_told) else {
            return;
        };
        let action = shown.slot.item.action.clone();
        let is_use = !matches!(
            message,
            ToProvider::KeyUp { .. }
                | ToProvider::DialUp { .. }
                | ToProvider::Panel {
                    event: PanelEvent::Opened { .. }
                        | PanelEvent::Refused { .. }
                        | PanelEvent::Closed,
                    ..
                }
        );
        if self.is_counting && is_use {
            self.stats.count_action(&action);
        }
        self.note_press(item, &message);
        let name = provider_of(&action);
        if let Some(worker) = self.workers.iter_mut().find(|worker| worker.name == name) {
            worker.desk = self.desk.number;
            worker.send(named(self.desk.number, message));
        }
    }

    /// About an item of the current deck.
    pub(super) fn send_to(&mut self, provider: &str, message: ToProvider) {
        let mut workers = self.workers.iter_mut();
        if let Some(worker) = workers.find(|worker| worker.name == provider) {
            worker.send(named(self.desk.number, message));
        }
    }
}
