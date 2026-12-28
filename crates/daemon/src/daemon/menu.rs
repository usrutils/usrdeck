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
const SLOW_FADE: Duration = Duration::from_millis(500);
/// It closes after this time without a touch.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long a chosen button is lit up.
const LIT: Duration = Duration::from_millis(200);

pub(super) struct OpenMenu {
    item: String,
    /// Where it is on the strip.
    x: u32,
    picture: RgbaImage,
    fade: Fade,
    until: Instant,
    lit: Option<(Button, Instant)>,
}

/// How something comes up over the strip, and goes away again.
pub(super) struct Fade {
    /// When it began to open or to close.
    since: Instant,
    pub(super) is_closing: bool,
    /// A picture showed it as it stays. Without this, a busy computer could leave it half open.
    is_whole: bool,
    /// It goes slowly, with a soft start and end.
    is_slow: bool,
}

impl Fade {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            since: now,
            is_closing: false,
            is_whole: false,
            is_slow: false,
        }
    }

    /// As `close`, for something that goes away by itself. Somebody who touched it does not want
    /// to wait.
    pub(super) fn close_slowly(&mut self, now: Instant) {
        // When it is still coming, it only goes back.
        let is_there = !self.is_closing && self.part_at(now) >= 1.;
        self.close(now);
        if is_there {
            (self.is_slow, self.since) = (true, now);
        }
    }

    pub(super) fn end(&mut self, now: Instant, is_slow: bool) {
        if is_slow {
            self.close_slowly(now);
        } else {
            self.close(now);
        }
    }

    fn length(&self) -> Duration {
        if self.is_slow { SLOW_FADE } else { FADE }
    }

    /// Goes back from where it is now.
    pub(super) fn close(&mut self, now: Instant) {
        if !self.is_closing {
            let missing = 1. - self.part_at(now);
            self.is_closing = true;
            self.since = now.checked_sub(FADE.mul_f32(missing)).unwrap_or(now);
        }
    }

    pub(super) fn is_moving(&self) -> bool {
        self.is_closing || !self.is_whole
    }

    pub(super) fn is_over(&self, now: Instant) -> bool {
        self.is_closing && now.saturating_duration_since(self.since) >= self.length()
    }

    /// How much of it to show in the next picture.
    pub(super) fn part(&mut self, now: Instant) -> f32 {
        let part = self.part_at(now);
        self.is_whole = part >= 1.;
        part
    }

    fn part_at(&self, now: Instant) -> f32 {
        let passed = now.saturating_duration_since(self.since).as_secs_f32();
        let mut passed = (passed / self.length().as_secs_f32()).min(1.);
        if self.is_slow {
            passed = passed * passed * (3. - 2. * passed);
        }
        if self.is_closing { 1. - passed } else { passed }
    }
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
        let until = (!self.fade.is_closing).then_some(self.until);
        lit.into_iter().chain(until).min()
    }

    pub(super) fn is_moving(&self) -> bool {
        self.fade.is_moving()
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
        menu.is_some_and(|menu| menu.item == item && !menu.fade.is_closing)
    }

    fn open_menu(&mut self, item: &str) {
        let now = Instant::now();
        if let Some((x, picture)) = self.menu_picture(item, None) {
            self.desk.menu = Some(OpenMenu {
                item: item.into(),
                x,
                picture,
                fade: Fade::new(now),
                until: now + PATIENCE,
                lit: None,
            });
            self.desk.is_strip_outdated = true;
        }
    }

    pub(super) fn close_menu(&mut self) {
        if let Some(menu) = &mut self.desk.menu {
            menu.fade.close(Instant::now());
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
        let (accent, font) = self.accent_and_font(&slot.item.look);
        let (width, height) = (slot.width, slot.height);
        let lit = lit.map(|button| button as usize);
        let mut drawing = drawings::menu(&buttons, lit, width, height);
        drawing.set_accent(&accent);
        drawing.font = font;
        Some((x, self.painter.paint(&drawing, width, height)))
    }

    /// For something that belongs to an item with this look.
    pub(super) fn accent_and_font(&self, look: &Look) -> (String, Option<String>) {
        let accent = look.accent.as_ref().or(self.settings.accent.as_ref());
        let own = self.settings.decks.get(&self.desk.id);
        let font = look.font.as_ref().or_else(|| own?.font.as_ref());
        let font = font.or(self.settings.font.as_ref()).cloned();
        (accent.map_or(GREEN, String::as_str).to_owned(), font)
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
            color: item.look.icon_color.clone().or(item.look.color.clone()),
        }
    }

    pub(super) fn do_what_is_due_for_menu(&mut self, now: Instant) {
        let Some(menu) = &mut self.desk.menu else {
            return;
        };
        if menu.fade.is_over(now) {
            self.desk.menu = None;
            self.desk.is_strip_outdated = true;
            return;
        }
        let is_late = !menu.fade.is_closing && menu.until <= now;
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
        let part = menu.fade.part(now);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_goes_quickly_or_softly() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut fade = Fade::new(start);
        // Back from where it is.
        fade.close_slowly(at(75));
        assert!((fade.part_at(at(75)) - 0.5).abs() < 0.02);
        assert!(!fade.is_over(at(140)) && fade.is_over(at(151)));

        let mut fade = Fade::new(start);
        fade.close_slowly(at(1000));
        let part = |ms: u64| fade.part_at(at(1000 + ms));
        assert!(part(50) > 0.96 && part(450) < 0.04);
        assert!((part(250) - 0.5).abs() < 0.01);
        assert!(!fade.is_over(at(1490)) && fade.is_over(at(1500)));
    }
}
