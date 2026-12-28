// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A large control over the whole touch strip, which an item can open when somebody presses it.

use usrdeck_core::provider::{PanelChange, PanelEvent};
use usrdeck_core::show::{Show, Slide};

use super::menu::Fade;
use super::*;
use crate::slides::blend;

/// It closes after this time without a touch.
const PATIENCE: Duration = Duration::from_secs(15);
/// How long the first drawing may take. Until then nobody sees where the touches go.
const FIRST: Duration = Duration::from_secs(1);
/// Without a touch for this long, it goes away softly.
const CALM: Duration = Duration::from_millis(300);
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
    touched: Option<Instant>,
    keys: Option<Keys>,
    /// See `PanelChange::View`.
    only_shows: bool,
}

/// The keys while a panel has them.
struct Keys {
    /// Those that are not here are black.
    drawings: BTreeMap<u8, Drawing>,
    /// Of all keys. One that is missing has to be painted.
    pictures: BTreeMap<u8, RgbaImage>,
    fade: Fade,
    is_seen: bool,
}

impl Panel {
    fn new(item: String, size: (u32, u32), only_shows: bool, now: Instant) -> Self {
        Self {
            item,
            size,
            drawing: None,
            picture: None,
            is_outdated: false,
            fade: Fade::new(now),
            until: now + FIRST,
            touched: None,
            keys: None,
            only_shows,
        }
    }

    /// It gets the touches. While it fades out, it does not.
    pub(super) fn is_open(&self) -> bool {
        !self.fade.is_closing
    }

    pub(super) fn due(&self) -> Option<Instant> {
        let stays = self.only_shows && self.drawing.is_some();
        (self.is_open() && !stays).then_some(self.until)
    }

    pub(super) fn is_moving(&self) -> bool {
        (self.picture.is_some() && self.fade.is_moving()) || self.are_keys_moving()
    }

    pub(super) fn repaint(&mut self) {
        self.is_outdated = self.drawing.is_some();
        if let Some(keys) = &mut self.keys {
            keys.pictures.clear();
        }
    }

    fn touched(&mut self, now: Instant) {
        self.touched = Some(now);
        if self.drawing.is_some() {
            self.until = now + PATIENCE;
        }
    }

    pub(super) fn are_keys_moving(&self) -> bool {
        self.keys.as_ref().is_some_and(|keys| keys.fade.is_moving())
    }

    /// The keys belong to the panel, and are not on their way back.
    fn has_keys(&self) -> bool {
        self.keys.as_ref().is_some_and(|keys| !keys.fade.is_closing)
    }

    fn take_keys(&mut self, drawings: BTreeMap<u8, Drawing>, now: Instant) {
        match self.keys.as_mut().filter(|keys| !keys.fade.is_closing) {
            Some(keys) => {
                let old = std::mem::replace(&mut keys.drawings, drawings);
                let new = &keys.drawings;
                keys.pictures.retain(|key, _| old.get(key) == new.get(key));
            }
            None => {
                self.keys = Some(Keys {
                    drawings,
                    pictures: BTreeMap::new(),
                    fade: Fade::new(now),
                    is_seen: false,
                });
            }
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

    /// None: nobody can see one.
    pub(super) fn item_of_panel(&self) -> Option<String> {
        let panel = self.open_panel()?;
        panel.drawing.as_ref()?;
        Some(panel.item.clone())
    }

    /// Also while they go away.
    pub(super) fn has_panel_keys(&self) -> bool {
        let panel = self.desk.panel.as_ref();
        panel.is_some_and(|panel| panel.keys.is_some())
    }

    /// A panel that somebody uses stops all slideshows, and one that only shows something stops
    /// the one that has its item.
    pub(super) fn panel_stops(&self, show: &Show) -> bool {
        self.open_panel().is_some_and(|panel| {
            let mut items = show.slides.iter().flat_map(Slide::items);
            !panel.only_shows || items.any(|item| item.id == panel.item)
        })
    }

    /// Remembers who may open one. For each message to an item that is shown.
    pub(super) fn note_press(&mut self, item: &str, message: &ToProvider) {
        let now = Instant::now();
        let last = self.desk.pressed.as_mut().filter(|(id, _)| id == item);
        match message {
            ToProvider::KeyDown { .. }
            | ToProvider::DialDown { .. }
            | ToProvider::PressedTwice { .. }
            | ToProvider::Tap { .. } => {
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
            PanelChange::Open | PanelChange::View if !is_open => {
                let only_shows = change == PanelChange::View;
                if let Err(message) = self.try_to_open(&id, only_shows) {
                    self.tell_panel(&id, PanelEvent::Refused { message });
                }
            }
            PanelChange::Close if is_open => self.end_panel(),
            PanelChange::Draw { drawing } if is_open => {
                if let Some(panel) = &mut self.desk.panel
                    && panel.drawing.as_ref() != Some(&drawing)
                {
                    let is_first = panel.drawing.is_none();
                    panel.draw(drawing, Instant::now());
                    self.desk.is_strip_outdated = true;
                    if is_first {
                        self.tell_here(&Told::Panel { item: Some(id) });
                    }
                }
            }
            PanelChange::Keys { keys: Some(keys) } if is_open => {
                if let Some(panel) = self.desk.panel.as_mut().filter(|panel| !panel.only_shows) {
                    let new = keys.into_iter().map(|key| (key.key, key.drawing));
                    panel.take_keys(new.collect(), Instant::now());
                    self.redraw_keys();
                }
            }
            PanelChange::Keys { keys: None } if is_open => self.give_keys_back(false),
            // It went away a moment ago, or is there already.
            _ => {}
        }
    }

    fn try_to_open(&mut self, id: &str, only_shows: bool) -> Result<(), String> {
        let deck = self.layout_deck();
        let strip = deck.strip.filter(|_| deck.can_have_panel());
        let size = strip.ok_or("this deck has no touch strip")?;
        if !self.was_pressed(id) {
            return Err("only a press of the item can open its panel".into());
        }
        // One press, one panel.
        self.desk.pressed = None;
        self.close_panel();
        self.close_menu();
        self.desk.panel = Some(Panel::new(id.to_owned(), size, only_shows, Instant::now()));
        self.desk.is_strip_outdated = true;
        let (width, height) = size;
        let opened = PanelEvent::Opened {
            width,
            height,
            dials: deck.dials,
            columns: deck.columns,
            rows: deck.rows,
            key_size: deck.key_size,
        };
        self.tell_panel(id, opened);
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
        self.shut_panel(false);
    }

    fn shut_panel(&mut self, is_slow: bool) {
        if let Some(item) = self.open_panel().map(|panel| panel.item.clone()) {
            self.fade_panel_out(is_slow);
            self.tell_panel(&item, PanelEvent::Closed);
        }
    }

    /// Because its provider wants it, or after a while.
    fn end_panel(&mut self) {
        let now = Instant::now();
        let touched = self.open_panel().and_then(|panel| panel.touched);
        self.shut_panel(touched.is_none_or(|at| now >= at + CALM));
        self.arrange();
    }

    /// To the panel that has the keys now.
    pub(super) fn tell_open_panel(&mut self, event: PanelEvent) {
        if let Some(panel) = self.desk.panel.as_mut().filter(|panel| panel.is_open()) {
            panel.touched(Instant::now());
            let item = panel.item.clone();
            self.tell_panel(&item, event);
        }
    }

    fn redraw_keys(&mut self) {
        let deck = self.layout_deck();
        self.desk.dirty_keys.extend(0..deck.keys());
    }

    fn give_keys_back(&mut self, is_slow: bool) {
        // Whoever comes next does not know about them.
        for held in self.desk.keys.values_mut() {
            held.is_for_panel = false;
        }
        let panel = self.desk.panel.as_mut();
        if let Some(keys) = panel.and_then(|panel| panel.keys.as_mut()) {
            keys.fade.end(Instant::now(), is_slow);
            self.redraw_keys();
        }
    }

    fn fade_panel_out(&mut self, is_slow: bool) {
        self.give_keys_back(is_slow);
        if let Some(panel) = &mut self.desk.panel {
            panel.fade.end(Instant::now(), is_slow);
            if panel.picture.is_none() {
                self.desk.panel = None;
            }
            self.desk.is_strip_outdated = true;
            self.tell_here(&Told::Panel { item: None });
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
            self.fade_panel_out(false);
            // For the slideshows.
            self.arrange();
        }
    }

    /// True: it was for the panel.
    pub(super) fn panel_input(&mut self, input: Input, connection: Option<u64>) -> bool {
        let Some(panel) = self.open_panel() else {
            return false;
        };
        if panel.only_shows {
            let is_touch = matches!(input, Input::Tap { .. } | Input::Swipe { .. });
            if is_touch {
                self.close_panel();
                self.arrange();
            }
            return is_touch;
        }
        let (width, height) = panel.size;
        let has_keys = panel.has_keys();
        let event = match input {
            Input::KeyDown { key } if has_keys => {
                let deck = self.layout_deck();
                let has_picture = key < deck.columns.saturating_mul(deck.rows);
                if self.desk.keys.contains_key(&key) || !has_picture {
                    return true;
                }
                let held = Held {
                    is_for_panel: true,
                    ..Held::new(Vec::new(), connection)
                };
                self.desk.keys.insert(key, held);
                PanelEvent::KeyDown { key }
            }
            // The release goes to whoever got the press.
            Input::KeyDown { .. } | Input::KeyUp { .. } | Input::DialUp { .. } => return false,
            Input::DialDown { dial } => {
                if self.desk.dials.contains_key(&dial) {
                    return true;
                }
                let held = Held::new(Vec::new(), connection);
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
        self.tell_open_panel(event);
        true
    }

    pub(super) fn do_what_is_due_for_panel(&mut self, now: Instant) {
        let Some(panel) = &mut self.desk.panel else {
            return;
        };
        if panel.fade.is_over(now) {
            self.desk.panel = None;
            self.desk.is_strip_outdated = true;
            return self.redraw_keys();
        }
        if panel.due().is_some_and(|until| until <= now) {
            // Somebody holds a key, for example to count faster.
            if self.desk.keys.values().any(|held| held.is_for_panel) {
                panel.touched(now);
            } else {
                return self.end_panel();
            }
        }
        let keys = panel.keys.as_ref();
        if keys.is_some_and(|keys| keys.fade.is_over(now)) {
            panel.keys = None;
            self.redraw_keys();
        }
    }

    /// How much of the keys of the panel to show in this picture. None: they are the usual ones.
    pub(super) fn paint_panel_keys(&mut self, now: Instant) -> Option<f32> {
        let panel = self.desk.panel.as_ref()?;
        panel.keys.as_ref()?;
        let look = self.desk.shown.get(&panel.item);
        let look = look.map(|shown| shown.slot.item.look.clone());
        let (accent, font) = self.accent_and_font(&look.unwrap_or_default());
        let deck = self.layout_deck();
        let keys = self.desk.panel.as_mut()?.keys.as_mut()?;
        for key in 0..deck.keys() {
            keys.pictures.entry(key).or_insert_with(|| {
                let (width, height) = size(Part::Key(key), &deck);
                let Some(mut drawing) = keys.drawings.get(&key).cloned() else {
                    return blank((width, height));
                };
                drawing.set_accent(&accent);
                drawing.font = drawing.font.or_else(|| font.clone());
                self.painter.paint(&drawing, width, height)
            });
        }
        if !std::mem::replace(&mut keys.is_seen, true) && !keys.fade.is_closing {
            keys.fade = Fade::new(now);
        }
        if keys.fade.is_moving() {
            self.desk.dirty_keys.extend(0..deck.keys());
        }
        Some(keys.fade.part(now))
    }

    /// `part` is from `paint_panel_keys`.
    pub(super) fn lay_panel_over_key(&self, key: u8, picture: &mut RgbaImage, part: f32) {
        let keys = self
            .desk
            .panel
            .as_ref()
            .and_then(|panel| panel.keys.as_ref());
        if let Some(above) = keys.and_then(|keys| keys.pictures.get(&key))
            && above.dimensions() == picture.dimensions()
        {
            blend(picture, above, part);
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
        let mut panel = Panel::new("a".into(), (800, 100), false, start);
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
