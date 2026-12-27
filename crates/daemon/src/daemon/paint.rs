// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! When something is due, and the pictures.

use super::*;

impl Daemon {
    /// When to wake up without an event.
    pub(super) fn due(&self) -> Option<Instant> {
        let mut due: Vec<Instant> = self.save_at.into_iter().collect();
        for shown in self.shown.values() {
            due.extend(shown.mark.map(|(_, end)| end));
            if shown.is_waiting() {
                due.extend(shown.wait);
            }
        }
        if self.can_paint() {
            due.push(self.next_paint);
        }
        due.into_iter().min()
    }

    pub(super) fn can_paint(&self) -> bool {
        !self.empty_keys.is_empty()
            || self.can_paint_strip()
            || self
                .shown
                .values()
                .any(|shown| shown.is_outdated && !shown.is_waiting())
    }

    /// The strip waits for all of its widgets.
    pub(super) fn can_paint_strip(&self) -> bool {
        self.is_strip_outdated
            && !self
                .shown
                .values()
                .any(|shown| matches!(shown.slot.spot, Spot::Strip(_)) && shown.is_waiting())
    }

    pub(super) fn do_what_is_due(&mut self) {
        let now = Instant::now();
        if self.save_at.is_some_and(|at| at <= now) {
            self.save();
        }
        for shown in self.shown.values_mut() {
            if shown.mark.is_some_and(|(_, end)| end <= now) {
                shown.mark = None;
                shown.is_outdated = true;
            }
            if shown.wait.is_some_and(|wait| wait <= now) {
                shown.wait = None;
            }
        }
        if self.can_paint() && self.next_paint <= now {
            self.next_paint = now + FRAME;
            self.paint();
        }
    }

    pub(super) fn paint_all(&mut self) {
        let deck = self.layout_deck();
        self.empty_keys.extend(0..layout::keys(&deck));
        self.is_strip_outdated = true;
        for shown in self.shown.values_mut() {
            shown.is_outdated = true;
        }
    }

    pub(super) fn paint(&mut self) {
        let deck = self.layout_deck();
        let mut new: Vec<(Part, RgbaImage)> = Vec::new();
        for shown in self.shown.values_mut() {
            if let Spot::Key(key) = shown.slot.spot {
                self.empty_keys.remove(&key);
            }
            if !shown.is_outdated || shown.is_waiting() {
                continue;
            }
            shown.is_outdated = false;
            let Some(part) = shown.slot.part() else {
                continue;
            };
            let picture = paint(self.painter.as_mut(), shown);
            if part == Part::Strip {
                shown.picture = Some(picture);
                self.is_strip_outdated = true;
            } else {
                new.push((part, picture));
            }
        }
        for key in std::mem::take(&mut self.empty_keys) {
            let part = Part::Key(key);
            new.push((part, blank(size(part, &deck))));
        }
        if self.can_paint_strip() {
            self.is_strip_outdated = false;
            if deck.strip.is_some() {
                new.push((Part::Strip, self.strip(&deck)));
            }
        }
        for (part, picture) in new {
            self.publish(part, picture);
        }
    }

    pub(super) fn strip(&self, deck: &DeckInfo) -> RgbaImage {
        let mut strip = blank(size(Part::Strip, deck));
        for shown in self.shown.values() {
            if let (Spot::Strip(x), Some(picture)) = (shown.slot.spot, &shown.picture) {
                imageops::replace(&mut strip, picture, x.into(), 0);
            }
        }
        strip
    }

    pub(super) fn publish(&mut self, part: Part, picture: RgbaImage) {
        if self.pictures.get(&part).is_some_and(|old| **old == picture) {
            return;
        }
        let picture = Arc::new(picture);
        self.pictures.insert(part, picture.clone());
        if self.is_watched()
            && let Some(line) = line(part, &picture)
        {
            for connection in self.connections.values() {
                if connection.is_subscribed {
                    connection.output.send_picture(part, line.clone());
                }
            }
        }
        match part {
            Part::Key(key) => self.screen.set_key(key, picture),
            Part::Strip => self.screen.set_strip(picture),
        }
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

fn paint(painter: &mut dyn Painter, shown: &Shown) -> RgbaImage {
    let (slot, item) = (&shown.slot, &shown.slot.item);
    let (width, height) = (slot.width, slot.height);
    let drawing = match &shown.drawing {
        Some(drawing) => drawing.clone(),
        None if shown.is_told => Drawing::default(),
        None => drawings::placeholder(item, width, height),
    };
    let mut drawing = painter.apply(drawing, &item.look, width, height);
    if let Some((has_failed, _)) = shown.mark {
        drawing
            .shapes
            .extend(drawings::mark(has_failed, width, height));
    }
    painter.paint(&drawing, width, height)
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
