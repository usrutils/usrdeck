// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The menu that comes up over a widget when somebody holds a finger on it.
//!
//! The deck tells that a finger stays, but not when it goes. So the menu opens, and the next tap
//! or swipe chooses.

use usrdeck_core::draw::GREEN;
use usrdeck_core::model::Item;

use super::*;
use crate::slides::blend;

/// How long it takes to come and to go.
const FADE: Duration = Duration::from_millis(150);
/// It closes after this time without a touch.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long a chosen button is lit up.
const LIT: Duration = Duration::from_millis(200);

pub(super) struct OpenMenu {
    item: String,
    /// Where it is on the strip.
    x: u32,
    picture: RgbaImage,
    /// When it began to open or to close.
    since: Instant,
    is_closing: bool,
    /// A picture showed it as it stays. Without this, a busy computer could leave it half open.
    is_whole: bool,
    until: Instant,
    lit: Option<(Button, Instant)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Button {
    Left,
    Close,
    Right,
}

impl OpenMenu {
    pub(super) fn due(&self) -> Option<Instant> {
        let lit = self.lit.map(|(_, end)| end);
        let until = (!self.is_closing).then_some(self.until);
        lit.into_iter().chain(until).min()
    }

    pub(super) fn is_moving(&self) -> bool {
        self.is_closing || !self.is_whole
    }

    fn part(&self, now: Instant) -> f32 {
        let passed = now.saturating_duration_since(self.since).as_secs_f32() / FADE.as_secs_f32();
        let passed = passed.min(1.);
        if self.is_closing { 1. - passed } else { passed }
    }
}

/// Whether holding the item opens a menu.
fn has_menu(item: &Item) -> bool {
    let menu = item.menu.as_ref();
    menu.is_some_and(|menu| menu.items().next().is_some())
}

impl Daemon {
    /// True: the touch was for the menu. `x` counts from the start of the widget.
    pub(super) fn touch_menu(&mut self, item: &str, x: u32, width: u32, long: bool) -> bool {
        if self.is_menu_open(item) {
            self.press_button(match x * 3 / width.max(1) {
                0 => Button::Left,
                1 => Button::Close,
                _ => Button::Right,
            });
            return true;
        }
        let shown = self.desk.shown.get(item);
        let is_wanted = long && shown.is_some_and(|shown| has_menu(&shown.slot.item));
        if is_wanted {
            self.open_menu(item);
        }
        is_wanted
    }

    pub(super) fn is_menu_open(&self, item: &str) -> bool {
        let menu = self.desk.menu.as_ref();
        menu.is_some_and(|menu| menu.item == item && !menu.is_closing)
    }

    fn open_menu(&mut self, item: &str) {
        let now = Instant::now();
        if let Some((x, picture)) = self.menu_picture(item, None) {
            self.desk.menu = Some(OpenMenu {
                item: item.into(),
                x,
                picture,
                since: now,
                is_closing: false,
                is_whole: false,
                until: now + PATIENCE,
                lit: None,
            });
            self.desk.is_strip_outdated = true;
        }
    }

    fn close_menu(&mut self) {
        if let Some(menu) = self.desk.menu.as_mut().filter(|menu| !menu.is_closing) {
            menu.is_closing = true;
            menu.since = Instant::now();
            self.desk.is_strip_outdated = true;
        }
    }

    pub(super) fn press_button(&mut self, button: Button) {
        let now = Instant::now();
        let Some(menu) = &mut self.desk.menu else {
            return;
        };
        menu.until = now + PATIENCE;
        let id = menu.item.clone();
        let shown = self.desk.shown.get(&id);
        let Some(buttons) = shown.and_then(|shown| shown.slot.item.menu.as_ref()) else {
            return;
        };
        let chosen = match button {
            Button::Left => buttons.left.as_ref(),
            Button::Close => return self.close_menu(),
            Button::Right => buttons.right.as_ref(),
        };
        let Some(chosen) = chosen.map(|item| item.id.clone()) else {
            return;
        };
        menu.lit = Some((button, now + LIT));
        self.draw_menu();
        let dial = self.position(&id);
        let item = chosen.clone();
        self.send(&chosen, ToProvider::DialDown { item, dial });
        let item = chosen.clone();
        self.send(&chosen, ToProvider::DialUp { item, dial });
    }

    /// Draws it again, or takes it away when its widget is gone.
    pub(super) fn draw_menu(&mut self) {
        let Some(menu) = &self.desk.menu else { return };
        let (id, lit) = (menu.item.clone(), menu.lit.map(|(button, _)| button));
        let new = self.menu_picture(&id, lit);
        self.desk.is_strip_outdated = true;
        match (&mut self.desk.menu, new) {
            (Some(menu), Some((x, picture))) => (menu.x, menu.picture) = (x, picture),
            _ => self.desk.menu = None,
        }
    }

    fn menu_picture(&mut self, id: &str, lit: Option<Button>) -> Option<(u32, RgbaImage)> {
        let slot = &self.desk.shown.get(id)?.slot;
        let Spot::Strip(x) = slot.spot else {
            return None;
        };
        let menu = slot.item.menu.as_ref().filter(|_| has_menu(&slot.item))?;
        let face = |item: &Option<Box<Item>>| item.as_ref().map(|item| self.face(item));
        let buttons = [face(&menu.left), Some(drawings::close()), face(&menu.right)];
        let accent = slot.item.look.accent.as_ref();
        let accent = accent.or(self.settings.accent.as_ref());
        let own = self.settings.decks.get(&self.desk.id);
        let font = slot.item.look.font.as_ref();
        let font = font.or_else(|| own?.font.as_ref());
        let font = font.or(self.settings.font.as_ref()).cloned();
        let (width, height) = (slot.width, slot.height);
        let lit = lit.map(|button| button as usize);
        let mut drawing = drawings::menu(&buttons, lit, width, height);
        drawing.set_accent(accent.map_or(GREEN, String::as_str));
        drawing.font = font;
        Some((x, self.painter.paint(&drawing, width, height)))
    }

    /// What the user chose, or how the action looks in the list of actions.
    fn face(&self, item: &Item) -> drawings::Face {
        let mut actions = self
            .workers
            .iter()
            .flat_map(|worker| &worker.actions)
            .flatten();
        let info = actions.find(|info| info.id == item.action);
        let some = |text: &String| Some(text.clone()).filter(|text| !text.trim().is_empty());
        let title = item.look.title.as_ref().and_then(some);
        let icon = item.look.icon.as_ref().and_then(some);
        // Somebody who writes a title and takes no icon wants to read the title.
        let own = info.filter(|_| title.is_none());
        drawings::Face {
            icon: icon.or_else(|| some(&own?.icon)),
            title: title
                .or_else(|| Some(info?.name.clone()))
                .unwrap_or_default(),
            color: item.look.color.clone(),
        }
    }

    pub(super) fn do_what_is_due_for_menu(&mut self, now: Instant) {
        let Some(menu) = &mut self.desk.menu else {
            return;
        };
        if menu.is_closing && now.saturating_duration_since(menu.since) >= FADE {
            self.desk.menu = None;
            self.desk.is_strip_outdated = true;
            return;
        }
        let is_late = !menu.is_closing && menu.until <= now;
        if menu.lit.is_some_and(|(_, end)| end <= now) {
            menu.lit = None;
            self.draw_menu();
        }
        if is_late {
            self.close_menu();
        }
    }

    pub(super) fn lay_menu_over(&mut self, strip: &mut RgbaImage, now: Instant) {
        let Some(menu) = &mut self.desk.menu else {
            return;
        };
        let part = menu.part(now);
        menu.is_whole = part >= 1.;
        let (width, height) = menu.picture.dimensions();
        let width = width.min(strip.width().saturating_sub(menu.x));
        if width == 0 {
            return;
        }
        let mut below = imageops::crop_imm(strip, menu.x, 0, width, height).to_image();
        let above = imageops::crop_imm(&menu.picture, 0, 0, width, height).to_image();
        blend(&mut below, &above, part);
        imageops::replace(strip, &below, menu.x.into(), 0);
    }
}
