// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! When something is due, and the pictures.

use std::borrow::Cow;

use image::{GrayImage, Luma};
use usrdeck_render::Scene;

use super::panel::Panel;
use super::*;
use crate::glide::Glide;
use crate::slides::{Piece, lay_over};

/// Until it looks again whether the deck has everything.
pub(super) const BUSY: Duration = Duration::from_millis(5);

impl Daemon {
    /// When to wake up without an event.
    pub(super) fn due(&mut self) -> Option<Instant> {
        let mut due: Vec<Instant> = self.save_at.into_iter().collect();
        due.extend(self.stats.due());
        due.extend(self.busy.due());
        due.extend(self.api.due());
        due.extend(self.look_ups.due());
        due.extend(self.routines.due());
        due.extend(self.due_for_sky());
        due.extend(self.counter.due());
        self.on_all(|daemon| due.extend(daemon.due_here()));
        due.into_iter().min()
    }

    /// On the current deck.
    fn due_here(&self) -> Option<Instant> {
        let preview = self.desk.preview.due();
        if self.is_asleep() {
            return preview;
        }
        let mut due = Vec::from_iter(preview);
        for shown in self.desk.shown.values() {
            due.extend(shown.mark.map(|(_, end)| end));
            if shown.is_waiting() {
                due.extend(shown.wait);
            }
        }
        due.extend(self.desk.shows.due());
        due.extend(self.desk.menu.as_ref().and_then(OpenMenu::due));
        due.extend(self.desk.panel.as_ref().and_then(Panel::due));
        due.extend(self.desk.flash.due());
        due.extend(self.due_for_overlay());
        due.extend(self.desk.board.due());
        due.extend(self.due_for_blocks());
        due.extend(self.due_for_flips());
        due.extend(self.due_for_standby());
        due.extend(self.desk.waiting.values().map(|first| first.until));
        if self.can_paint() || self.is_moving(Instant::now()) {
            due.push(self.desk.next_paint);
        }
        due.into_iter().min()
    }

    fn can_paint(&self) -> bool {
        !self.desk.dirty_keys.is_empty()
            || self.can_paint_strip()
            || self
                .desk
                .shown
                .values()
                .any(|shown| shown.is_outdated && !shown.is_waiting())
    }

    /// The strip waits for all of its widgets.
    fn can_paint_strip(&self) -> bool {
        self.desk.is_strip_outdated
            && !self
                .desk
                .shown
                .values()
                .any(|shown| shown.slot.part() == Some(Part::Strip) && shown.is_waiting())
    }

    /// Something needs a new picture all the time.
    pub(super) fn is_moving(&self, now: Instant) -> bool {
        self.desk.shows.is_moving() || self.is_cover_moving() || self.is_overlay_moving(now)
    }

    /// Something that comes up over the strip, or goes away.
    fn is_cover_moving(&self) -> bool {
        self.desk.menu.as_ref().is_some_and(OpenMenu::is_moving)
            || self.desk.panel.as_ref().is_some_and(Panel::is_moving)
    }

    /// The most pictures of a part in a second.
    pub(super) fn rate(&self) -> u8 {
        let wanted = self.settings.pictures_per_second;
        if self.busy.is_slow() {
            wanted.min(self.settings.slow_rate)
        } else {
            wanted
        }
    }

    /// From one picture of a part to the next one.
    pub(super) fn frame(&self) -> Duration {
        Duration::from_secs(1) / u32::from(self.rate().max(1))
    }

    pub(super) fn do_what_is_due(&mut self) {
        let now = Instant::now();
        if self.save_at.is_some_and(|at| at <= now) {
            self.save();
        }
        if self.stats.due().is_some_and(|at| at <= now) {
            self.stats.write();
        }
        self.busy.look(self.settings.busy_limit, now);
        self.do_what_is_due_for_pages(now);
        self.end_late_look_ups(now);
        self.forget_old_tickets(now);
        self.arrange_watches();
        self.do_what_is_due_for_routines(now);
        self.look_at_sky(now);
        self.on_all(|daemon| daemon.do_what_is_due_here(now));
    }

    pub(super) fn do_what_is_due_here(&mut self, now: Instant) {
        self.do_what_is_due_for_preview(now);
        self.do_what_is_due_for_standby(now);
        if self.is_asleep() {
            return;
        }
        self.use_waiting(|_, first| first.until <= now);
        for shown in self.desk.shown.values_mut() {
            if shown.mark.is_some_and(|(_, end)| end <= now) {
                shown.mark = None;
                shown.is_outdated = true;
            }
            if shown.wait.is_some_and(|wait| wait <= now) {
                shown.wait = None;
            }
        }
        self.do_what_is_due_for_flips(now);
        self.do_what_is_due_for_shows(now);
        self.do_what_is_due_for_menu(now);
        self.do_what_is_due_for_panel(now);
        self.do_what_is_due_for_flash(now);
        self.do_what_is_due_for_overlay(now);
        self.do_what_is_due_for_blocks(now);
        let is_moving = self.is_moving(now);
        if (is_moving || self.can_paint()) && self.desk.next_paint <= now {
            let screen = self.desk.screen.as_ref();
            if is_moving && screen.is_some_and(|screen| screen.is_busy()) {
                // A slow deck gets fewer pictures of a movement, and none that is late.
                self.desk.next_paint = now + BUSY;
            } else {
                self.desk.next_paint = now + self.frame();
                self.paint(now);
            }
        }
        // Last, because everything else goes first.
        self.do_what_is_due_for_notices(now);
    }

    pub(super) fn paint_all(&mut self) {
        let deck = self.layout_deck();
        self.desk.dirty_keys.extend(0..deck.keys());
        self.desk.is_strip_outdated = true;
        for shown in self.desk.shown.values_mut() {
            shown.is_outdated = true;
        }
        if let Some(panel) = &mut self.desk.panel {
            panel.repaint();
        }
        for (_, picture) in self.desk.hints.values_mut() {
            *picture = None;
        }
    }

    fn paint(&mut self, now: Instant) {
        let deck = self.layout_deck();
        let (accent, font) = style(&self.settings, &self.desk.id);
        let mut painted = Vec::new();
        for shown in self.desk.shown.values_mut() {
            if !shown.is_outdated || shown.is_waiting() {
                continue;
            }
            shown.is_outdated = false;
            let Some(part) = shown.slot.part() else {
                continue;
            };
            shown.picture = Some(paint(self.painter.as_mut(), shown, accent, font));
            painted.push(part);
            match part {
                Part::Key(_) => self.desk.dirty_keys.extend(shown.slot.keys()),
                Part::Strip => self.desk.is_strip_outdated = true,
            }
        }

        self.paint_hints(deck.key_size);
        if self.is_cover_moving() {
            self.desk.is_strip_outdated = true;
        }
        self.redraw_below_overlay(now);
        let turns = self
            .desk
            .shows
            .turns
            .values()
            .filter(|turn| !turn.is_waiting());
        for piece in turns.flat_map(|turn| &turn.area.pieces) {
            match piece.part {
                Part::Key(key) => {
                    self.desk.dirty_keys.insert(key);
                }
                Part::Strip => self.desk.is_strip_outdated = true,
            }
        }
        self.desk.shows.turns.retain(|_, turn| !turn.is_over(now));
        self.plan_glides(&painted);

        let keys_of_panel = self.paint_panel_keys(now);
        let mut strip = None;
        if self.can_paint_strip() {
            self.desk.is_strip_outdated = false;
            strip = deck.strip.map(|_| self.strip(&deck));
        }
        let mut frames: Vec<(&Piece, RgbaImage)> = Vec::new();
        for (id, turn) in &self.desk.shows.turns {
            let frame = match (&turn.glide, turn.part(now)) {
                (Some(Glide::Going(way)), Some(part)) => {
                    let painter = self.painter.as_mut();
                    way.frame(part, &mut |scene| paint_scene(painter, scene))
                }
                _ => turn.frame(&self.canvas(id, &turn.area, strip.as_ref()), now),
            };
            let pieces = turn.area.pieces.iter();
            frames.extend(pieces.map(|piece| (piece, piece.cut(&frame))));
        }

        let mut new: Vec<(Part, RgbaImage)> = Vec::new();
        for key in &self.desk.dirty_keys {
            let part = Part::Key(*key);
            let frame = frames.iter().find(|(piece, _)| piece.part == part);
            let is_painted = || {
                let shown = self.on_key(*key);
                shown.is_none_or(|shown| shown.picture.is_some())
            };
            let mut picture = if let Some((_, frame)) = frame {
                frame.clone()
            } else if keys_of_panel.is_some() || is_painted() {
                self.key(*key)
            } else {
                // The old picture stays until the new item is painted.
                continue;
            };
            if let Some(shown) = keys_of_panel {
                self.lay_panel_over_key(*key, &mut picture, shown);
            }
            new.push((part, picture));
        }
        if let Some(mut strip) = strip {
            for (piece, frame) in &frames {
                if piece.part == Part::Strip {
                    imageops::replace(&mut strip, frame, piece.column.into(), 0);
                }
            }
            self.lay_menu_over(&mut strip, now);
            self.lay_panel_over(&mut strip, now);
            new.push((Part::Strip, strip));
        }
        self.desk.dirty_keys.clear();
        for (part, mut picture) in new {
            self.lay_overlay_over(part, &mut picture, now);
            self.publish(part, picture);
        }
    }

    /// What an item shows, for the way to another slide.
    pub(super) fn scene(&self, shown: &Shown) -> Scene {
        let (accent, font) = style(&self.settings, &self.desk.id);
        Scene {
            drawing: drawing_of(self.painter.as_ref(), shown, accent, font),
            width: shown.slot.width,
            height: shown.slot.height,
            is_clear: shown.is_clear,
        }
    }

    fn on_key(&self, key: u8) -> Option<&Shown> {
        let mut shown = self.desk.shown.values();
        let owner = Spot::Key(self.desk.spread.owner(key));
        shown.find(|shown| shown.slot.spot == owner)
    }

    /// An empty key that is linked to a widget shows what it does.
    pub(super) fn arrange_hints(&mut self, deck: &DeckInfo) {
        let with_picture = deck.columns.saturating_mul(deck.rows);
        let hint = |key: u8| {
            if self.desk.item_on_key(key).is_some() {
                return None;
            }
            let widget = self.widget_of_key(key)?;
            let action = &self.desk.shown.get(&widget)?.slot.item.action;
            let icon = &self.info(action)?.icon;
            (!icon.is_empty()).then(|| (key, icon.clone()))
        };
        let new: BTreeMap<u8, String> = (0..with_picture).filter_map(hint).collect();
        let mut old = std::mem::take(&mut self.desk.hints);
        self.desk.dirty_keys.extend(old.keys());
        for (key, icon) in new {
            let known = old.remove(&key).filter(|(old, _)| *old == icon);
            let hint = known.unwrap_or((icon, None));
            self.desk.hints.insert(key, hint);
            self.desk.dirty_keys.insert(key);
        }
    }

    fn paint_hints(&mut self, size: u32) {
        for (icon, picture) in self.desk.hints.values_mut() {
            if picture.is_none() {
                let drawing = drawings::hint(icon, size);
                *picture = Some(clear(self.painter.as_mut(), drawing, size, size));
            }
        }
    }

    /// A key with its item, without a slide that moves.
    pub(super) fn key(&self, key: u8) -> RgbaImage {
        let shown = self.on_key(key);
        let part = Part::Key(key);
        let picture = shown.and_then(|shown| {
            let whole = shown.picture.as_ref()?;
            let area = shown.slot.area.as_ref();
            let piece = area.and_then(|area| area.pieces.iter().find(|piece| piece.part == part));
            let own = piece.map_or(Cow::Borrowed(whole), |piece| Cow::Owned(piece.cut(whole)));
            Some((own, shown.is_clear))
        });
        if let Some((picture, false)) = picture {
            return picture.into_owned();
        }
        let ground = self
            .desk
            .shows
            .pieces()
            .find(|(piece, _)| piece.part == part);
        let mut ground = ground.map_or_else(
            || self.desk.ground(part, &self.layout_deck()),
            |(piece, picture)| piece.cut(picture),
        );
        let hint = self.desk.hints.get(&key);
        let hint = hint.and_then(|(_, picture)| picture.as_ref());
        let picture = picture.as_ref().map(|(picture, _)| picture.as_ref());
        if let Some(picture) = picture.or(hint) {
            lay_over(&mut ground, picture, 0);
        }
        ground
    }

    /// The strip with its items, without slides that move and without the menu.
    pub(super) fn strip(&self, deck: &DeckInfo) -> RgbaImage {
        let mut shown = self.desk.shown.values();
        let behind = shown.find(|shown| shown.slot.spot == Spot::Behind);
        let behind = behind.and_then(|shown| shown.picture.clone());
        let mut strip = behind.unwrap_or_else(|| self.desk.ground(Part::Strip, deck));
        for (piece, picture) in self.desk.shows.pieces() {
            if piece.part == Part::Strip {
                imageops::replace(&mut strip, &piece.cut(picture), piece.column.into(), 0);
            }
        }
        for shown in self.desk.shown.values() {
            if let (Spot::Strip(x), Some(picture)) = (shown.slot.spot, &shown.picture) {
                if shown.is_clear {
                    lay_over(&mut strip, picture, x);
                } else {
                    imageops::replace(&mut strip, picture, x.into(), 0);
                }
            }
        }
        strip
    }

    fn publish(&mut self, part: Part, picture: RgbaImage) {
        if self
            .desk
            .pictures
            .get(&part)
            .is_some_and(|old| **old == picture)
        {
            return;
        }
        let picture = Arc::new(picture);
        self.desk.pictures.insert(part, picture.clone());
        if self.is_watched(self.desk.number)
            && let Some(line) = line(part, &picture)
        {
            for output in self.watchers(self.desk.number) {
                output.send_picture(part, line.clone());
            }
        }
        self.send_picture(part, picture);
    }
}

pub(super) fn size(part: Part, deck: &DeckInfo) -> (u32, u32) {
    match part {
        Part::Key(_) => (deck.key_size, deck.key_size),
        Part::Strip => deck.strip.unwrap_or_default(),
    }
}

pub(super) fn blank((width, height): (u32, u32)) -> RgbaImage {
    RgbaImage::from_pixel(width, height, image::Rgba([0, 0, 0, 255]))
}

/// The accent color and the font for a deck.
fn style<'a>(settings: &'a Settings, deck: &str) -> (Option<&'a String>, Option<&'a String>) {
    let own = settings.decks.get(deck);
    let font = own.and_then(|own| own.font.as_ref());
    (settings.accent.as_ref(), font.or(settings.font.as_ref()))
}

/// With what the user changed.
fn drawing_of(
    painter: &dyn Painter,
    shown: &Shown,
    accent: Option<&String>,
    font: Option<&String>,
) -> Drawing {
    let (slot, item) = (&shown.slot, &shown.slot.item);
    let (width, height) = (slot.width, slot.height);
    let drawing = match &shown.drawing {
        Some(drawing) => drawing.clone(),
        None if shown.is_told => Drawing::default(),
        None if shown
            .pass
            .as_ref()
            .is_some_and(|pass| pass.granted.is_none()) =>
        {
            drawings::not_allowed(item, width, height)
        }
        None => drawings::placeholder(item, width, height),
    };
    let mut look = item.look.clone();
    look.accent = look.accent.or_else(|| accent.cloned());
    look.font = look.font.or_else(|| font.cloned());
    painter.apply(drawing, &look, width, height)
}

fn paint(
    painter: &mut dyn Painter,
    shown: &Shown,
    accent: Option<&String>,
    font: Option<&String>,
) -> RgbaImage {
    let (width, height) = (shown.slot.width, shown.slot.height);
    let mut drawing = drawing_of(painter, shown, accent, font);
    if let Some((has_failed, _)) = shown.mark {
        drawing
            .shapes
            .extend(drawings::mark(has_failed, width, height));
    }
    if shown.is_clear {
        clear(painter, drawing, width, height)
    } else {
        painter.paint(&drawing, width, height)
    }
}

/// In the way that `Draw` wants it.
pub(super) fn paint_scene(painter: &mut dyn Painter, scene: &Scene) -> RgbaImage {
    if scene.is_clear {
        clear(painter, scene.drawing.clone(), scene.width, scene.height)
    } else {
        painter.paint(&scene.drawing, scene.width, scene.height)
    }
}

/// Without its background. The colors are multiplied by alpha, as `lay_over` wants them.
///
/// Painters know no transparent pixels. But what is brighter on white than on black is just as
/// transparent.
pub(super) fn clear(
    painter: &mut dyn Painter,
    mut drawing: Drawing,
    width: u32,
    height: u32,
) -> RgbaImage {
    drawing.background = Some("#ffffff".into());
    let white = painter.paint(&drawing, width, height);
    drawing.background = None;
    let mut picture = painter.paint(&drawing, width, height);
    for (black, white) in picture.pixels_mut().zip(white.pixels()) {
        let [red, green, blue] = [0, 1, 2].map(|at| white[at].saturating_sub(black[at]));
        // Rounding makes them differ by one.
        black[3] = 255 - red.max(green).max(blue);
    }
    add_edge(&mut picture);
    picture
}

/// A soft dark edge around everything, so that it can be read on whatever lies behind it.
fn add_edge(picture: &mut RgbaImage) {
    /// How far the edge is as dark as in the middle, in pixels.
    const WIDTH: u32 = 2;
    const SOFTNESS: f32 = 3.;
    const STRENGTH: f32 = 0.8;
    let (width, height) = picture.dimensions();
    let alpha = GrayImage::from_fn(width, height, |x, y| Luma([picture.get_pixel(x, y)[3]]));
    let widen = |from: &GrayImage, (right, down): (u32, u32)| {
        GrayImage::from_fn(width, height, |x, y| {
            let near = (0..=2 * WIDTH).filter_map(|step| {
                let x = (x + step * right).checked_sub(WIDTH * right)?;
                let y = (y + step * down).checked_sub(WIDTH * down)?;
                Some(from.get_pixel_checked(x, y)?[0])
            });
            Luma([near.max().unwrap_or_default()])
        })
    };
    let wide = widen(&widen(&alpha, (1, 0)), (0, 1));
    let edge = imageops::fast_blur(&wide, SOFTNESS);
    for (pixel, edge) in picture.pixels_mut().zip(edge.pixels()) {
        // The colors are multiplied already, and black below them changes only the alpha.
        let left = f32::from(255 - pixel[3]) * STRENGTH * f32::from(edge[0]) / 255.;
        pixel[3] = pixel[3].saturating_add(left as u8);
    }
}

pub(super) fn line(part: Part, picture: &RgbaImage) -> Option<Arc<str>> {
    use base64::Engine;
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    let mut png = Vec::new();
    let encoder =
        PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::Adaptive);
    match picture.write_with_encoder(encoder) {
        Ok(()) => {
            let text = base64::engine::general_purpose::STANDARD.encode(png);
            Some(picture_line(part, text))
        }
        Err(error) => {
            eprintln!("usrdeckd: cannot make a PNG: {error}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use image::Rgba;

    use super::*;

    #[test]
    fn an_edge_darkens_only_what_is_near() {
        let mut picture = RgbaImage::new(60, 40);
        picture.put_pixel(30, 20, Rgba([90, 90, 90, 255]));
        add_edge(&mut picture);
        assert_eq!(*picture.get_pixel(30, 20), Rgba([90, 90, 90, 255]));
        let alpha = |x| picture.get_pixel(x, 20)[3];
        assert!(alpha(31) > alpha(34) && alpha(34) > 0);
        assert_eq!((alpha(31), alpha(5)), (alpha(29), 0));
        assert_eq!(picture.get_pixel(31, 20).0[..3], [0, 0, 0]);
    }
}
