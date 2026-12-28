// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Pictures for the change from one slide to the next.
//!
//! All spaces of a slideshow are parts of one canvas, placed as on the deck. So a slide moves over
//! keys and strip as one piece, and what is between the keys is hidden like behind a grid.

use std::ops::Range;
use std::time::{Duration, Instant};

use crate::glide::Glide;
use image::{RgbaImage, imageops};
use usrdeck_core::ipc::Part;
use usrdeck_core::model::DeckInfo;
use usrdeck_core::show::{Change, ChangeKind, Show, Stretch};

/// The longest change.
const LONGEST: u32 = 2000;

/// Where the spaces of a slideshow, or the keys of one large item, are on their canvas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Area {
    pub width: u32,
    pub height: u32,
    /// From the top left to the bottom right.
    pub pieces: Vec<Piece>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub part: Part,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    /// For the strip, the first column.
    pub column: u32,
}

impl Area {
    /// None: this deck has none of the spaces.
    pub fn of(show: &Show, deck: &DeckInfo) -> Option<Self> {
        Self::new(&show.keys, show.strip, deck)
    }

    /// The same for keys and a part of the strip that belong together for another reason.
    pub fn new(keys: &[u8], strip: Option<Stretch>, deck: &DeckInfo) -> Option<Self> {
        let size = deck.key_size;
        let columns = u32::from(deck.columns).max(1);
        let pitch = deck
            .strip
            .map_or(size * 5 / 4, |(width, _)| width / columns);
        let pitch = pitch.max(size);
        let edge = (pitch - size) / 2;
        let mut keys = keys.to_vec();
        keys.sort_unstable();
        keys.dedup();
        keys.retain(|key| u32::from(*key) < columns * u32::from(deck.rows));
        let mut pieces: Vec<Piece> = keys
            .into_iter()
            .map(|key| Piece {
                part: Part::Key(key),
                x: u32::from(key) % columns * pitch + edge,
                y: u32::from(key) / columns * pitch + edge,
                width: size,
                height: size,
                column: 0,
            })
            .collect();
        if let (Some((width, height)), Some(strip)) = (deck.strip, strip) {
            let columns = cut(strip, width);
            if !columns.is_empty() {
                pieces.push(Piece {
                    part: Part::Strip,
                    x: columns.start,
                    y: u32::from(deck.rows) * pitch,
                    width: columns.end - columns.start,
                    height,
                    column: columns.start,
                });
            }
        }
        let left = pieces.iter().map(|piece| piece.x).min()?;
        let top = pieces.iter().map(|piece| piece.y).min()?;
        for piece in &mut pieces {
            piece.x -= left;
            piece.y -= top;
        }
        Some(Self {
            width: pieces.iter().map(|piece| piece.x + piece.width).max()?,
            height: pieces.iter().map(|piece| piece.y + piece.height).max()?,
            pieces,
        })
    }

    /// `ground` is the picture behind everything, in the size of the canvas.
    pub fn canvas(&self, ground: Option<&RgbaImage>) -> RgbaImage {
        ground.cloned().unwrap_or_else(|| {
            RgbaImage::from_pixel(self.width, self.height, image::Rgba([0, 0, 0, 255]))
        })
    }

    /// The spaces that fade one after the other: keys, and the strip in parts as wide as a key
    /// with its edge.
    fn steps(&self) -> Vec<(u32, u32, u32, u32)> {
        let mut steps = Vec::new();
        for piece in &self.pieces {
            if piece.part != Part::Strip {
                steps.push((piece.x, piece.y, piece.width, piece.height));
                continue;
            }
            let count = (piece.width / (piece.height * 2).max(1)).max(1);
            let at = |number: u32| piece.width * number / count;
            steps.extend((0..count).map(|step| {
                (
                    piece.x + at(step),
                    piece.y,
                    at(step + 1) - at(step),
                    piece.height,
                )
            }));
        }
        steps
    }
}

impl Piece {
    pub fn cut(&self, canvas: &RgbaImage) -> RgbaImage {
        imageops::crop_imm(canvas, self.x, self.y, self.width, self.height).to_image()
    }

    pub fn put(&self, canvas: &mut RgbaImage, picture: &RgbaImage) {
        imageops::replace(canvas, picture, self.x.into(), self.y.into());
    }
}

/// The columns that a deck of this width has.
fn cut(strip: Stretch, width: u32) -> Range<u32> {
    let range = strip.range();
    range.start.min(width)..range.end.min(width)
}

/// A slide on its way.
pub struct Turn {
    pub area: Area,
    from: RgbaImage,
    change: Change,
    is_back: bool,
    /// None: the new slide is not drawn yet.
    start: Option<Instant>,
    /// Only for `ChangeKind::Morph`.
    pub glide: Option<Glide>,
}

impl Turn {
    /// None: the new slide is there at once.
    pub fn new(
        show: &Show,
        index: usize,
        area: Area,
        from: RgbaImage,
        is_back: bool,
    ) -> Option<Self> {
        let mut change = show.change;
        change.ms = change.ms.min(LONGEST);
        // It must be over long before the next one.
        if let Some(time) = show.time_of(index) {
            change.ms = change.ms.min(time.saturating_mul(500));
        }
        if change.kind == ChangeKind::None || change.ms == 0 {
            return None;
        }
        Some(Self {
            area,
            from,
            change,
            is_back,
            start: None,
            glide: None,
        })
    }

    pub fn is_waiting(&self) -> bool {
        self.start.is_none()
    }

    pub fn start(&mut self, now: Instant) {
        self.start = Some(now);
    }

    fn length(&self) -> Duration {
        Duration::from_millis(self.change.ms.into())
    }

    pub fn is_over(&self, now: Instant) -> bool {
        self.start
            .is_some_and(|start| now.saturating_duration_since(start) >= self.length())
    }

    /// The canvas at this moment.
    pub fn frame(&self, to: &RgbaImage, now: Instant) -> RgbaImage {
        match self.part(now) {
            Some(part) => self.at(to, part),
            None => self.from.clone(),
        }
    }

    /// How much of the time is over, from 0 to 1. None: it is waiting.
    pub fn part(&self, now: Instant) -> Option<f32> {
        let passed = now.saturating_duration_since(self.start?);
        Some((passed.as_secs_f32() / self.length().as_secs_f32()).min(1.))
    }

    fn at(&self, to: &RgbaImage, part: f32) -> RgbaImage {
        // Fast at first, and slow at the end.
        let eased = 1. - (1. - part).powi(3);
        let (width, height) = (i64::from(self.area.width), i64::from(self.area.height));
        let x = (width as f32 * eased).round() as i64;
        let y = (height as f32 * eased).round() as i64;
        // Both move by the same, and the new one comes from the other side.
        let push = |(x, y): (i64, i64), (width, height): (i64, i64)| {
            let mut frame = self.from.clone();
            imageops::replace(&mut frame, &self.from, x, y);
            imageops::replace(&mut frame, to, x + width, y + height);
            frame
        };
        match (self.change.kind, self.is_back) {
            (ChangeKind::None, _) => to.clone(),
            (ChangeKind::Fade | ChangeKind::Morph, _) => {
                let mut frame = self.from.clone();
                blend(&mut frame, to, eased);
                frame
            }
            (ChangeKind::SlideLeft, false) | (ChangeKind::SlideRight, true) => {
                push((-x, 0), (width, 0))
            }
            (ChangeKind::SlideRight, false) | (ChangeKind::SlideLeft, true) => {
                push((x, 0), (-width, 0))
            }
            (ChangeKind::SlideUp, false) | (ChangeKind::SlideDown, true) => {
                push((0, -y), (0, height))
            }
            (ChangeKind::SlideDown, false) | (ChangeKind::SlideUp, true) => {
                push((0, y), (0, -height))
            }
            (ChangeKind::Cover, false) => {
                let mut frame = self.from.clone();
                imageops::replace(&mut frame, to, width - x, 0);
                frame
            }
            // The old slide goes away the way it came.
            (ChangeKind::Cover, true) => {
                let mut frame = to.clone();
                imageops::replace(&mut frame, &self.from, x, 0);
                frame
            }
            (ChangeKind::KeyByKey, is_back) => self.key_by_key(to, part, is_back),
        }
    }

    fn key_by_key(&self, to: &RgbaImage, part: f32, is_back: bool) -> RgbaImage {
        /// So many steps fade at the same time.
        const TOGETHER: f32 = 2.;
        if part >= 1. {
            return to.clone();
        }
        let mut steps = self.area.steps();
        if is_back {
            steps.reverse();
        }
        let mut frame = self.from.clone();
        let whole = steps.len() as f32 - 1. + TOGETHER;
        for (at, (x, y, width, height)) in steps.into_iter().enumerate() {
            let own = ((part * whole - at as f32) / TOGETHER).clamp(0., 1.);
            if own > 0. {
                let new = imageops::crop_imm(to, x, y, width, height).to_image();
                let mut old = imageops::crop_imm(&self.from, x, y, width, height).to_image();
                blend(&mut old, &new, own);
                imageops::replace(&mut frame, &old, x.into(), y.into());
            }
        }
        frame
    }
}

/// Mixes the new picture in. Both have the same size.
pub fn blend(old: &mut RgbaImage, new: &RgbaImage, part: f32) {
    let part = (part.clamp(0., 1.) * 256.) as u32;
    for (old, new) in old.iter_mut().zip(new.iter()) {
        *old = ((u32::from(*old) * (256 - part) + u32::from(*new) * part) >> 8) as u8;
    }
}

/// Puts a picture on top whose colors are multiplied by alpha.
pub fn lay_over(ground: &mut RgbaImage, picture: &RgbaImage, x: u32) {
    let width = picture.width().min(ground.width().saturating_sub(x)) as usize * 4;
    if width == 0 {
        return;
    }
    let (row, own) = (ground.width() as usize * 4, picture.width() as usize * 4);
    let start = x as usize * 4;
    for (ground, picture) in ground.chunks_exact_mut(row).zip(picture.chunks_exact(own)) {
        let ground = ground[start..start + width].as_chunks_mut::<4>().0;
        for (ground, pixel) in ground.iter_mut().zip(picture.as_chunks::<4>().0) {
            match pixel[3] {
                255 => ground.copy_from_slice(pixel),
                0 => {}
                alpha => {
                    let rest = 255 - u32::from(alpha);
                    for (ground, own) in ground.iter_mut().zip(pixel) {
                        let below = (u32::from(*ground) * rest + 127) / 255;
                        *ground = (u32::from(*own) + below).min(255) as u8;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use image::Rgba;
    use usrdeck_device::Simulated;

    use super::*;

    const OLD: Rgba<u8> = Rgba([200, 0, 0, 255]);
    const NEW: Rgba<u8> = Rgba([0, 0, 200, 255]);

    fn show(keys: &[u8], strip: Option<Stretch>, kind: ChangeKind) -> Show {
        Show {
            keys: keys.into(),
            strip,
            change: Change { kind, ms: 100 },
            ..Show::default()
        }
    }

    #[test]
    fn spaces_are_placed_as_on_the_deck() {
        let deck = Simulated::info();
        let strip = Some(Stretch { x: 200, width: 900 });
        let area = Area::of(&show(&[6, 1], strip, ChangeKind::Fade), &deck).unwrap();
        // The strip starts left of the key above it, and ends with the deck.
        assert_eq!((area.width, area.height), (600, 460));
        let places: Vec<_> = area.pieces.iter().map(|piece| (piece.x, piece.y)).collect();
        assert_eq!(places, [(40, 0), (240, 200), (0, 360)]);
        assert_eq!(area.pieces[2].column, 200);

        let nothing = Some(Stretch { x: 800, width: 50 });
        assert_eq!(
            Area::of(&show(&[8], nothing, ChangeKind::Fade), &deck),
            None
        );
    }

    /// The color in the middle of the first and the second key, at half of the time.
    fn halfway(kind: ChangeKind, is_back: bool) -> [Rgba<u8>; 2] {
        let show = show(&[0, 1], None, kind);
        let area = Area::of(&show, &Simulated::info()).unwrap();
        let picture = |color| RgbaImage::from_pixel(area.width, area.height, color);
        let turn = Turn::new(&show, 0, area.clone(), picture(OLD), is_back).unwrap();
        let to = picture(NEW);
        assert_eq!(turn.at(&to, 1.), to, "{kind:?} does not arrive");
        // Eased, this is seven eighths of the way.
        let frame = turn.at(&to, 0.5);
        [10, 310].map(|x| *frame.get_pixel(x, 60))
    }

    #[test]
    fn a_slide_goes_the_right_way() {
        assert_eq!(halfway(ChangeKind::SlideLeft, false), [OLD, NEW]);
        assert_eq!(halfway(ChangeKind::SlideLeft, true), [NEW, OLD]);
        assert_eq!(halfway(ChangeKind::SlideRight, false), [NEW, OLD]);
        assert_eq!(halfway(ChangeKind::Cover, false), [OLD, NEW]);
        assert_eq!(halfway(ChangeKind::Cover, true), [NEW, OLD]);
        let [first, second] = halfway(ChangeKind::KeyByKey, false);
        assert!(
            first[2] > second[2] && second[2] > 0,
            "{first:?} {second:?}"
        );
        let [first, second] = halfway(ChangeKind::Fade, false);
        assert!(first == second && first[0] > 0 && first[2] > first[0]);
        for kind in [ChangeKind::SlideUp, ChangeKind::SlideDown] {
            let _ = halfway(kind, false);
            let _ = halfway(kind, true);
        }
    }

    #[test]
    fn a_change_is_short() {
        let area = || Area::of(&show(&[0], None, ChangeKind::Fade), &Simulated::info()).unwrap();
        let length = |every, ms| {
            let show = Show {
                every,
                change: Change {
                    kind: ChangeKind::Fade,
                    ms,
                },
                ..Show::default()
            };
            Turn::new(&show, 0, area(), RgbaImage::new(1, 1), false).map(|turn| turn.change.ms)
        };
        assert_eq!(length(None, 9000), Some(2000));
        assert_eq!(length(Some(1), 9000), Some(500));
        assert_eq!(length(Some(10), 300), Some(300));
        assert_eq!(length(None, 0), None);
    }

    #[test]
    fn what_is_below_shows_through() {
        let mut ground = RgbaImage::from_pixel(4, 1, OLD);
        let mut top = RgbaImage::from_pixel(3, 1, Rgba([0, 0, 0, 0]));
        top.put_pixel(1, 0, NEW);
        top.put_pixel(2, 0, Rgba([0, 0, 100, 128]));
        lay_over(&mut ground, &top, 1);
        let pixels: Vec<_> = ground.pixels().copied().collect();
        assert_eq!(pixels, [OLD, OLD, NEW, Rgba([100, 0, 100, 255])]);
    }
}
