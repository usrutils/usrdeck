// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A large control over the whole touch strip, which an item can open when somebody presses it.

use usrdeck_core::provider::{PanelChange, PanelEvent};

use super::menu::Fade;
use super::*;
use crate::slides::blend;

/// It closes after this time without a touch.
const PATIENCE: Duration = Duration::from_secs(15);
/// How long the first drawing may take. Until then nobody sees where the touches go.
const FIRST: Duration = Duration::from_secs(1);
/// How long after a press an item may open one. A plugin must not take the strip by itself.
const PRESS: Duration = Duration::from_secs(2);

pub(super) struct Panel {
    item: String,
    size: (u32, u32),
    drawing: Option<Drawing>,
    picture: Option<RgbaImage>,
    is_outdated: bool,
    fade: Fade,
    until: Instant,
}

impl Panel {
    fn new(item: String, size: (u32, u32), now: Instant) -> Self {
        Self {
            item,
            size,
            drawing: None,
            picture: None,
            is_outdated: false,
            fade: Fade::new(now),
            until: now + FIRST,
        }
    }

    /// It gets the touches. While it fades out, it does not.
    pub(super) fn is_open(&self) -> bool {
        !self.fade.is_closing
    }

    pub(super) fn due(&self) -> Option<Instant> {
        self.is_open().then_some(self.until)
    }

    pub(super) fn is_moving(&self) -> bool {
        self.picture.is_some() && self.fade.is_moving()
    }

    pub(super) fn repaint(&mut self) {
        self.is_outdated = self.drawing.is_some();
    }

    fn touched(&mut self, now: Instant) {
        if self.drawing.is_some() {
            self.until = now + PATIENCE;
        }
    }

    fn draw(&mut self, drawing: Drawing, now: Instant) {
        if self.drawing.is_none() {
            self.until = now + PATIENCE;
        }
        self.drawing = Some(drawing);
        self.is_outdated = true;
    }
}

impl Daemon {
    fn open_panel(&self) -> Option<&Panel> {
        self.desk.panel.as_ref().filter(|panel| panel.is_open())
    }

    pub(super) fn is_panel_open(&self) -> bool {
        self.open_panel().is_some()
    }

    /// Remembers who may open one. For each message to an item that is shown.
    pub(super) fn note_press(&mut self, item: &str, message: &ToProvider) {
        let now = Instant::now();
        let last = self.desk.pressed.as_mut().filter(|(id, _)| id == item);
        match message {
            ToProvider::KeyDown { .. } | ToProvider::DialDown { .. } | ToProvider::Tap { .. } => {
                self.desk.pressed = Some((item.to_owned(), now));
                if let Some(panel) = self.desk.panel.as_mut().filter(|panel| panel.item == item) {
                    panel.touched(now);
                }
            }
            ToProvider::KeyUp { .. } | ToProvider::DialUp { .. } => {
                if let Some((_, at)) = last {
                    *at = now;
                }
            }
            _ => {}
        }
    }

    fn was_pressed(&self, item: &str) -> bool {
        let last = self.desk.pressed.as_ref().filter(|(id, _)| id == item);
        let mut held = self.desk.keys.values().chain(self.desk.dials.values());
        last.is_some_and(|(_, at)| {
            at.elapsed() <= PRESS || held.any(|held| held.items.iter().any(|id| id == item))
        })
    }

    pub(super) fn panel_from(&mut self, provider: &str, name: &str, change: PanelChange) {
        let Some(id) = self.turn_to_item(name) else {
            return;
        };
        let shown = self.desk.shown.get(&id).filter(|shown| shown.is_told);
        if shown.is_none_or(|shown| provider_of(&shown.slot.item.action) != provider) {
            return;
        }
        let is_open = self.open_panel().is_some_and(|panel| panel.item == id);
        match change {
            PanelChange::Open if !is_open => {
                if let Err(message) = self.try_to_open(&id) {
                    self.tell_panel(&id, PanelEvent::Refused { message });
                }
            }
            PanelChange::Close if is_open => self.end_panel(),
            PanelChange::Draw { drawing } if is_open => {
                if let Some(panel) = &mut self.desk.panel
                    && panel.drawing.as_ref() != Some(&drawing)
                {
                    panel.draw(drawing, Instant::now());
                    self.desk.is_strip_outdated = true;
                }
            }
            // It went away a moment ago, or is there already.
            _ => {}
        }
    }

    fn try_to_open(&mut self, id: &str) -> Result<(), String> {
        let deck = self.layout_deck();
        let size = deck.strip.ok_or("this deck has no touch strip")?;
        if !self.was_pressed(id) {
            return Err("only a press of the item can open its panel".into());
        }
        // One press, one panel.
        self.desk.pressed = None;
        self.close_panel();
        self.close_menu();
        self.desk.panel = Some(Panel::new(id.to_owned(), size, Instant::now()));
        self.desk.is_strip_outdated = true;
        let (width, height) = size;
        let dials = deck.dials;
        self.tell_panel(
            id,
            PanelEvent::Opened {
                width,
                height,
                dials,
            },
        );
        // The slideshows wait.
        self.arrange();
        Ok(())
    }

    fn tell_panel(&mut self, id: &str, event: PanelEvent) {
        let item = id.to_owned();
        self.send(id, ToProvider::Panel { item, event });
    }

    /// `arrange` has to follow.
    pub(super) fn close_panel(&mut self) {
        if let Some(item) = self.open_panel().map(|panel| panel.item.clone()) {
            self.fade_panel_out();
            self.tell_panel(&item, PanelEvent::Closed);
        }
    }

    fn end_panel(&mut self) {
        self.close_panel();
        self.arrange();
    }

    fn fade_panel_out(&mut self) {
        if let Some(panel) = &mut self.desk.panel {
            panel.fade.close(Instant::now());
            if panel.picture.is_none() {
                self.desk.panel = None;
            }
            self.desk.is_strip_outdated = true;
        }
    }

    /// Before the items: the panel does not stay on another page or another deck.
    pub(super) fn check_panel(&mut self, is_other_page: bool, deck: &DeckInfo) {
        let mut open = self.open_panel().into_iter();
        if open.any(|panel| is_other_page || deck.strip != Some(panel.size)) {
            self.close_panel();
        }
    }

    /// After the items. `hidden` are those whose providers got `ToProvider::Hide`.
    pub(super) fn drop_panel_of(&mut self, hidden: &[String]) {
        let Some(panel) = self.open_panel() else {
            return;
        };
        let shown = self.desk.shown.get(&panel.item);
        if hidden.contains(&panel.item) || !shown.is_some_and(|shown| shown.is_told) {
            self.fade_panel_out();
            // For the slideshows.
            self.arrange();
        }
    }

    /// True: it was for the panel.
    pub(super) fn panel_input(&mut self, input: Input, connection: Option<u64>) -> bool {
        let Some(panel) = self.open_panel() else {
            return false;
        };
        let (width, height) = panel.size;
        let event = match input {
            // The release goes to whoever got the press.
            Input::KeyDown { .. } | Input::KeyUp { .. } | Input::DialUp { .. } => return false,
            Input::DialDown { dial } => {
                if self.desk.dials.contains_key(&dial) {
                    return true;
                }
                let held = Held {
                    items: Vec::new(),
                    connection,
                };
                self.desk.dials.insert(dial, held);
                PanelEvent::Press { dial }
            }
            Input::DialTurn { dial, steps } => PanelEvent::Turn {
                dial,
                steps,
                pressed: self.desk.dials.contains_key(&dial),
            },
            Input::Tap { x, y, long } => PanelEvent::Tap { x, y, long },
            // A finger that slipped a little.
            Input::Swipe { from, to }
                if from.0.abs_diff(to.0) < SWIPE && from.1.abs_diff(to.1) < SWIPE =>
            {
                let ((x, y), long) = (from, false);
                PanelEvent::Tap { x, y, long }
            }
            Input::Swipe { from, to } => PanelEvent::Swipe {
                from,
                to: (
                    to.0.min(width.saturating_sub(1)),
                    to.1.min(height.saturating_sub(1)),
                ),
            },
        };
        if let Some(panel) = &mut self.desk.panel {
            panel.touched(Instant::now());
            let item = panel.item.clone();
            self.tell_panel(&item, event);
        }
        true
    }

    pub(super) fn do_what_is_due_for_panel(&mut self, now: Instant) {
        let Some(panel) = &self.desk.panel else {
            return;
        };
        if panel.fade.is_over(now) {
            self.desk.panel = None;
            self.desk.is_strip_outdated = true;
        } else if panel.due().is_some_and(|until| until <= now) {
            self.end_panel();
        }
    }

    pub(super) fn lay_panel_over(&mut self, strip: &mut RgbaImage, now: Instant) {
        let Some(panel) = &self.desk.panel else {
            return;
        };
        let look = self.desk.shown.get(&panel.item);
        let look = look.map(|shown| shown.slot.item.look.clone());
        let (accent, font) = self.accent_and_font(&look.unwrap_or_default());
        let Some(panel) = &mut self.desk.panel else {
            return;
        };
        if std::mem::take(&mut panel.is_outdated)
            && let Some(mut drawing) = panel.drawing.clone()
        {
            drawing.set_accent(&accent);
            drawing.font = drawing.font.or(font);
            let (width, height) = panel.size;
            if panel.picture.is_none() {
                panel.fade = Fade::new(now);
            }
            panel.picture = Some(self.painter.paint(&drawing, width, height));
        }
        if let Some(picture) = &panel.picture
            && picture.dimensions() == strip.dimensions()
        {
            blend(strip, picture, panel.fade.part(now));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_waits_shortly_for_a_drawing_and_longer_for_a_touch() {
        let start = Instant::now();
        let later = |seconds| start + Duration::from_secs(seconds);
        let mut panel = Panel::new("a".into(), (800, 100), start);
        // Nobody sees it yet, so a touch does not keep it.
        panel.touched(start);
        assert_eq!(panel.due(), Some(later(1)));
        panel.draw(Drawing::default(), start);
        assert_eq!(panel.due(), Some(later(15)));
        panel.draw(Drawing::default(), later(5));
        assert_eq!(panel.due(), Some(later(15)));
        panel.touched(later(10));
        assert_eq!(panel.due(), Some(later(25)));
        panel.fade.close(later(12));
        assert_eq!(panel.due(), None);
    }
}
