// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The pixels and the simple shapes. A canvas has no holes, which keeps the mixing cheap.

use std::ops::Range;

use image::RgbaImage;
use usrdeck_core::draw::Area;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub rgb: [u8; 3],
    pub alpha: u8,
}

impl Color {
    pub const BLACK: Self = Self::solid([0; 3]);
    pub const WHITE: Self = Self::solid([255; 3]);

    const fn solid(rgb: [u8; 3]) -> Self {
        Self { rgb, alpha: 255 }
    }

    /// `#rrggbb`, `#rrggbbaa` and the short `#rgb`.
    pub fn parse(text: &str) -> Option<Self> {
        let digits = text.trim().strip_prefix('#')?.as_bytes();
        let digit = |at: usize| Some(char::from(digits[at]).to_digit(16)? as u8);
        let pair = |at: usize| Some(digit(at)? * 16 + digit(at + 1)?);
        match digits.len() {
            3 => Some(Self::solid([
                digit(0)? * 17,
                digit(1)? * 17,
                digit(2)? * 17,
            ])),
            6 => Some(Self::solid([pair(0)?, pair(2)?, pair(4)?])),
            8 => Some(Self {
                rgb: [pair(0)?, pair(2)?, pair(4)?],
                alpha: pair(6)?,
            }),
            _ => None,
        }
    }
}

/// RGBA, with the colors multiplied by alpha.
#[derive(Debug)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

pub struct Canvas {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    /// Columns and rows that can be drawn on.
    open: (Range<u32>, Range<u32>),
    /// Left of this edge, texts and icons have the color.
    inverted: Option<(f32, [u8; 3])>,
}

/// `a * b / 255`, rounded.
fn times(a: u8, b: u8) -> u8 {
    let product = u32::from(a) * u32::from(b) + 128;
    ((product + (product >> 8)) >> 8) as u8
}

fn to_alpha(part: f32) -> u8 {
    (part * 255. + 0.5) as u8
}

/// Black or white, whichever has more contrast to a color.
fn readable_on(rgb: [u8; 3]) -> [u8; 3] {
    let [red, green, blue] = rgb.map(|channel| {
        let channel = f32::from(channel) / 255.;
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    });
    let light = 0.2126 * red + 0.7152 * green + 0.0722 * blue + 0.05;
    // The contrast to black and to white, after WCAG.
    if light / 0.05 >= 1.05 / light {
        Color::BLACK.rgb
    } else {
        Color::WHITE.rgb
    }
}

impl Canvas {
    pub fn new(width: u32, height: u32, background: Color) -> Self {
        let color = background.rgb.map(|c| times(c, background.alpha));
        let pixel = [color[0], color[1], color[2], 255];
        Self {
            width,
            height,
            pixels: pixel.repeat(width as usize * height as usize),
            open: (0..width, 0..height),
            inverted: None,
        }
    }

    /// An empty one of the same kind.
    pub fn layer(&self, background: Color) -> Self {
        Self {
            inverted: self.inverted,
            ..Self::new(self.width, self.height, background)
        }
    }

    /// Only the whole pixels of the area can be drawn on until the next call. None: all.
    pub fn clip(&mut self, area: Option<&Area>) {
        let range = |start: f32, length: f32, end: u32| {
            // `as` keeps numbers in the range of u32.
            let from = (start.round() as u32).min(end);
            from..((start + length).round() as u32).clamp(from, end)
        };
        self.open = match area {
            Some(area) => (
                range(area.x, area.width, self.width),
                range(area.y, area.height, self.height),
            ),
            None => (0..self.width, 0..self.height),
        };
    }

    /// Only for an empty canvas, because all rows become the same.
    pub fn fill_background(&mut self, part: f32, color: Color, invert: bool) {
        let edge = self.width as f32 * part;
        if self.pixels.is_empty() || edge <= 0. {
            return;
        }
        let old = [self.pixels[0], self.pixels[1], self.pixels[2]];
        for x in 0..(edge.ceil() as u32).min(self.width) {
            self.mix(x, 0, color, to_alpha((edge - x as f32).min(1.)));
        }
        let row = self.width as usize * 4;
        let (first, others) = self.pixels.split_at_mut(row);
        for other in others.chunks_exact_mut(row) {
            other.copy_from_slice(first);
        }
        if invert {
            let filled = [0, 1, 2].map(|channel| {
                times(color.rgb[channel], color.alpha) + times(old[channel], 255 - color.alpha)
            });
            self.inverted = Some((edge, readable_on(filled)));
        }
    }

    /// The color of a text or icon in a column.
    fn ink(&self, x: u32, color: Color) -> Color {
        let Some((edge, inverted)) = self.inverted else {
            return color;
        };
        let share = to_alpha((edge - x as f32).clamp(0., 1.));
        let mut rgb = color.rgb;
        for (old, new) in rgb.iter_mut().zip(inverted) {
            *old = times(new, share) + times(*old, 255 - share);
        }
        Color { rgb, ..color }
    }

    /// Draws what is on two layers, a black and a white one, less high around a line.
    pub fn squeezed(&mut self, black: &Self, white: &Self, stretch: f32, middle: f32) {
        let (columns, rows) = self.open.clone();
        let height = self.height as f32;
        let source = |y: u32| (middle + (y as f32 - middle) / stretch).clamp(0., height);
        for y in rows {
            // The rows of the layers that end up in this one.
            let (from, to) = (source(y), source(y + 1));
            if to <= from {
                continue;
            }
            for x in columns.clone() {
                let mut sum = [0.; 4];
                for row in from as u32..(to.ceil() as u32).min(self.height) {
                    let share = (to.min(row as f32 + 1.) - from.max(row as f32)) * stretch;
                    let start = (row as usize * self.width as usize + x as usize) * 4;
                    let (black, white) = (&black.pixels[start..], &white.pixels[start..]);
                    let light = white[1].saturating_sub(black[1]);
                    for channel in 0..3 {
                        sum[channel] += f32::from(black[channel]) * share;
                    }
                    sum[3] += f32::from(255 - light) * share;
                }
                let sum = sum.map(|channel| (channel + 0.5) as u8);
                if sum[3] > 0 {
                    for (old, new) in self.at(x, y).iter_mut().zip(&sum[..3]) {
                        *old = new.saturating_add(times(*old, 255 - sum[3]));
                    }
                }
            }
        }
    }

    pub fn finish(self) -> RgbaImage {
        RgbaImage::from_raw(self.width, self.height, self.pixels).unwrap_or_default()
    }

    /// The pixels that an area touches, as far as they are on the canvas.
    fn touched(&self, area: &Area) -> (Range<u32>, Range<u32>) {
        let range = |start: f32, length: f32, open: &Range<u32>| {
            // `as` keeps numbers in the range of u32.
            let end = (start + length).ceil() as u32;
            (start.floor() as u32).max(open.start)..end.min(open.end)
        };
        (
            range(area.x, area.width, &self.open.0),
            range(area.y, area.height, &self.open.1),
        )
    }

    fn at(&mut self, x: u32, y: u32) -> &mut [u8] {
        let start = (y as usize * self.width as usize + x as usize) * 4;
        &mut self.pixels[start..start + 4]
    }

    fn mix(&mut self, x: u32, y: u32, color: Color, coverage: u8) {
        let alpha = times(color.alpha, coverage);
        if alpha == 0 {
            return;
        }
        let pixel = self.at(x, y);
        for (old, new) in pixel.iter_mut().zip(color.rgb) {
            *old = times(new, alpha) + times(*old, 255 - alpha);
        }
    }

    /// Fills where `coverage` says so. It gets the middle of each pixel.
    fn fill(&mut self, area: &Area, color: Color, coverage: impl Fn(f32, f32) -> f32) {
        let (columns, rows) = self.touched(area);
        for y in rows {
            for x in columns.clone() {
                let part = coverage(x as f32 + 0.5, y as f32 + 0.5);
                self.mix(x, y, color, to_alpha(part));
            }
        }
    }

    pub fn rounded(&mut self, area: &Area, radius: f32, color: Color) {
        let shape = Rounded::new(area, radius);
        self.fill(area, color, |x, y| shape.coverage(x, y));
    }

    /// Fills from the left, or from below when the area is higher than wide.
    pub fn bar(&mut self, area: &Area, part: f32, color: Option<Color>, track: Option<Color>) {
        let whole = Rounded::new(area, f32::MAX);
        if let Some(track) = track {
            self.fill(area, track, |x, y| whole.coverage(x, y));
        }
        let Some(color) = color.filter(|_| part > 0.) else {
            return;
        };
        let mut level = *area;
        // Never shorter than its round end. What is left of the bar is cut off.
        if area.width >= area.height {
            level.width = (area.width * part).max(area.height);
            level.x += area.width * part - level.width;
        } else {
            level.height = (area.height * part).max(area.width);
            level.y += area.height * (1. - part);
        }
        let level = Rounded::new(&level, f32::MAX);
        self.fill(area, color, |x, y| {
            whole.coverage(x, y).min(level.coverage(x, y))
        });
    }

    /// A disc that fills clockwise from the top.
    pub fn pie(&mut self, area: &Area, part: f32, color: Option<Color>, track: Option<Color>) {
        let radius = area.width.min(area.height) / 2.;
        let middle = (area.x + area.width / 2., area.y + area.height / 2.);
        let disc = |x: f32, y: f32| (0.5 + radius - (x * x + y * y).sqrt()).clamp(0., 1.);
        if let Some(track) = track {
            self.fill(area, track, |x, y| disc(x - middle.0, y - middle.1));
        }
        let Some(color) = color.filter(|_| part > 0.) else {
            return;
        };
        // More than half is everything but a slice on the other side.
        let is_small = part <= 0.5;
        let slice = Slice::new(if is_small { part } else { 1. - part });
        self.fill(area, color, |x, y| {
            let (x, y) = (x - middle.0, y - middle.1);
            let inside = if is_small {
                slice.coverage(x, y)
            } else {
                1. - slice.coverage(-x, y)
            };
            disc(x, y) * inside
        });
    }

    /// Three quarters of a circle with round ends, from the bottom left to the bottom right.
    pub fn ring(&mut self, area: &Area, part: f32, width: f32, color: Color) {
        use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, TAU};

        let side = area.width.min(area.height);
        let half = width.clamp(1., (side / 2.).max(1.)) / 2.;
        let radius = side / 2. - half;
        let middle = (area.x + area.width / 2., area.y + area.height / 2.);
        let start = FRAC_PI_2 + FRAC_PI_4;
        let sweep = 3. * FRAC_PI_2 * part;
        let end = |angle: f32| (radius * angle.cos(), radius * angle.sin());
        let ends = [end(start), end(start + sweep)];
        self.fill(area, color, |x, y| {
            let (x, y) = (x - middle.0, y - middle.1);
            let from_line = (x.hypot(y) - radius).abs() - half;
            if from_line >= 0.5 {
                return 0.;
            }
            let distance = if (y.atan2(x) - start).rem_euclid(TAU) <= sweep {
                from_line
            } else {
                let [a, b] = ends.map(|end| (x - end.0).hypot(y - end.1));
                a.min(b) - half
            };
            (0.5 - distance).clamp(0., 1.)
        });
    }

    /// Draws a picture with its corner at a pixel. `tint` replaces its colors, and only what is
    /// inside `clip` is drawn.
    pub fn picture(
        &mut self,
        picture: &Picture,
        (left, top): (i32, i32),
        tint: Option<Color>,
        clip: Option<&Rounded>,
        opacity: u8,
    ) {
        let columns = visible(left, picture.width, &self.open.0);
        for row in visible(top, picture.height, &self.open.1) {
            let y = (i64::from(top) + i64::from(row)) as u32;
            for column in columns.clone() {
                let x = (i64::from(left) + i64::from(column)) as u32;
                let from = (row as usize * picture.width as usize + column as usize) * 4;
                let pixel = &picture.pixels[from..from + 4];
                if pixel[3] == 0 {
                    continue;
                }
                let part = clip.map_or(opacity, |clip| {
                    let part = clip.coverage(x as f32 + 0.5, y as f32 + 0.5);
                    times(to_alpha(part), opacity)
                });
                if let Some(color) = tint {
                    let color = self.ink(x, color);
                    self.mix(x, y, color, times(pixel[3], part));
                    continue;
                }
                let rest = 255 - times(pixel[3], part);
                let old = self.at(x, y);
                for channel in 0..3 {
                    old[channel] =
                        times(pixel[channel], part).saturating_add(times(old[channel], rest));
                }
            }
        }
    }

    /// Draws a mask with one byte for each pixel, such as a letter, between two columns.
    pub fn mask(
        &mut self,
        mask: &[u8],
        (width, height): (u32, u32),
        (left, top): (i32, i32),
        color: Color,
        clip: &Range<i32>,
    ) {
        for row in visible(top, height, &self.open.1) {
            let y = (i64::from(top) + i64::from(row)) as u32;
            for column in visible(left, width, &self.open.0) {
                let x = left + column as i32;
                let part = mask[row as usize * width as usize + column as usize];
                if part > 0 && clip.contains(&x) {
                    let color = self.ink(x as u32, color);
                    self.mix(x as u32, y, color, part);
                }
            }
        }
    }
}

/// Which rows or columns of something can be drawn.
fn visible(start: i32, length: u32, open: &Range<u32>) -> Range<u32> {
    let start = i64::from(start);
    let from = (i64::from(open.start) - start).clamp(0, i64::from(length));
    let to = (i64::from(open.end) - start).clamp(from, i64::from(length));
    from as u32..to as u32
}

/// Up to half of a disc around 0, 0, clockwise from the top.
struct Slice {
    /// Where it ends, as a direction.
    end: (f32, f32),
    /// Its middle, also as a direction.
    middle: (f32, f32),
}

impl Slice {
    fn new(part: f32) -> Self {
        let direction = |angle: f32| (angle.sin(), -angle.cos());
        let angle = std::f32::consts::TAU * part;
        Self {
            end: direction(angle),
            middle: direction(angle / 2.),
        }
    }

    /// How much of the pixel around a point is inside, from 0 to 1.
    fn coverage(&self, x: f32, y: f32) -> f32 {
        let inside = |distance: f32| (0.5 + distance).clamp(0., 1.);
        let (after_start, before_end) = (inside(x), inside(x * self.end.1 - y * self.end.0));
        // In a thin slice both edges go through the same pixel, and what is between them counts.
        let between = (after_start + before_end - 1.).max(0.);
        // Without this it would go on behind the middle of the disc.
        between.min(inside(x * self.middle.0 + y * self.middle.1))
    }
}

/// A box with round corners and smooth edges.
pub struct Rounded {
    middle: (f32, f32),
    half: (f32, f32),
    radius: f32,
}

impl Rounded {
    pub fn new(area: &Area, radius: f32) -> Self {
        let half = (area.width / 2., area.height / 2.);
        Self {
            middle: (area.x + half.0, area.y + half.1),
            half,
            radius: radius.clamp(0., half.0.min(half.1)),
        }
    }

    /// How much of the pixel around a point is inside, from 0 to 1.
    pub fn coverage(&self, x: f32, y: f32) -> f32 {
        let x = (x - self.middle.0).abs() - self.half.0;
        let y = (y - self.middle.1).abs() - self.half.1;
        let corner = (x + self.radius, y + self.radius);
        if corner.0 > 0. && corner.1 > 0. {
            return (0.5 + self.radius - corner.0.hypot(corner.1)).clamp(0., 1.);
        }
        // Boxes thinner than a pixel get paler instead of vanishing.
        let along = |distance: f32, half: f32| (0.5 - distance).clamp(0., (2. * half).min(1.));
        along(x, self.half.0) * along(y, self.half.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors() {
        let color = |text| Color::parse(text).map(|color| (color.rgb, color.alpha));
        assert_eq!(color("#ff8000"), Some(([255, 128, 0], 255)));
        assert_eq!(color("#FF800080"), Some(([255, 128, 0], 128)));
        assert_eq!(color("#f80"), Some(([255, 136, 0], 255)));
        for bad in [
            "", "#", "red", "#12345", "#gggggg", "#ä€", "ff8000", "#+1+1+1",
        ] {
            assert_eq!(color(bad), None, "{bad}");
        }
    }

    #[test]
    fn mixing_keeps_full_colors() {
        assert_eq!(times(255, 255), 255);
        assert_eq!(times(255, 0), 0);
        for alpha in 0..=255 {
            assert_eq!(
                times(255, alpha) as u16 + times(255, 255 - alpha) as u16,
                255
            );
            for color in 0..=255 {
                // Must not overflow for any old color.
                let _ = times(color, alpha) + times(255, 255 - alpha);
            }
        }
    }
}
