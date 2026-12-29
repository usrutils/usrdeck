// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Two or three colors of a cover, for the bars of a visualizer. They are worked out once, from a
//! small copy of the picture, on the thread that loads it. An average would be brown for most
//! covers, so these are the colors that stand out: by their share, and by how colorful they are.
//! A cover without colors gives a light gray.
//!
//! The numbers are lightness, and two axes for the color, of Oklab. In it, colors that look
//! equally bright have the same lightness, and what is between two of them looks like it, too.

use std::io::Cursor;
use std::path::Path;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use image::{ImageReader, Limits};

/// Steps from left to right. Nobody sees more in a widget.
const STEPS: usize = 64;
/// The side of the small copy.
const SIDE: u32 = 48;
/// Covers have 640 pixels or so. A file is small, but it can say anything about its size.
const MOST_PIXELS: u32 = 4096;
const MOST_BYTES: u64 = 80 * 1024 * 1024;

/// Below this it is a gray, also one with a tint, such as in an old photo.
const GRAY: f32 = 0.035;
/// So much of a picture has to have a color. Less is noise.
const SHARE: f32 = 0.004;
/// Every color can be seen on black between these. None is so bright that text over it, or over a
/// part of it, is hard to read.
const LIGHT: (f32, f32) = (0.66, 0.78);
/// More than this glares, and a color with less would look brown or gray behind text.
const VIVID: (f32, f32) = (0.08, 0.2);
/// Parts of the color wheel.
const PARTS: usize = 36;
/// Two colors are at least so many parts away from each other.
const APART: usize = 4;

/// The new colors come together with the cover.
const GLIDE: Duration = Duration::from_millis(500);

type Lab = [f32; 3];

/// The colors from left to right.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tones(Arc<[[u8; 3]; STEPS]>);

fn to_lab(color: [u8; 3]) -> Lab {
    let [r, g, b] = color.map(|channel| {
        let part = f32::from(channel) / 255.0;
        match part <= 0.04045 {
            true => part / 12.92,
            false => ((part + 0.055) / 1.055).powf(2.4),
        }
    });
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// None when no screen can show it.
fn to_rgb([light, a, b]: Lab) -> Option<[u8; 3]> {
    let l = (light + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (light - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s = (light - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    let parts = [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
        -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ];
    if parts.iter().any(|part| !(-0.002..=1.002).contains(part)) {
        return None;
    }
    Some(parts.map(|part| {
        let part = part.clamp(0.0, 1.0);
        let part = match part <= 0.003_130_8 {
            true => part * 12.92,
            false => 1.055 * part.powf(1.0 / 2.4) - 0.055,
        };
        (part * 255.0).round() as u8
    }))
}

/// The same color, only as colorful as a screen can show it.
fn shown([light, a, b]: Lab) -> [u8; 3] {
    let mut part = 1.0;
    while part > 0.0 {
        if let Some(color) = to_rgb([light, a * part, b * part]) {
            return color;
        }
        part -= 0.04;
    }
    to_rgb([light, 0.0, 0.0]).unwrap_or([200; 3])
}

fn colorful([_, a, b]: Lab) -> f32 {
    a.hypot(b)
}

/// Which part of the color wheel.
fn part_of([_, a, b]: Lab) -> usize {
    let turn = b.atan2(a) / std::f32::consts::TAU;
    (turn.rem_euclid(1.0) * PARTS as f32) as usize % PARTS
}

fn away(one: usize, two: usize) -> usize {
    let away = one.abs_diff(two);
    away.min(PARTS - away)
}

/// Lifts dark colors and calms bright ones. They get more colorful with it, or both would turn
/// gray.
fn readable(color: Lab) -> Lab {
    let light = color[0].clamp(LIGHT.0, LIGHT.1);
    let lifted = colorful(color) * (light / color[0].max(0.05)).clamp(1.0, 3.0);
    let grow = lifted.clamp(VIVID.0, VIVID.1) / colorful(color).max(0.001);
    [light, color[1] * grow, color[2] * grow]
}

/// The colors that stand out, those with the most first.
fn chosen(pixels: &[Lab]) -> Vec<Lab> {
    /// How many pixels, their weights, and the sum of their colors by weight.
    #[derive(Clone, Copy, Default)]
    struct Part {
        count: f32,
        weight: f32,
        sum: Lab,
    }
    let mut wheel = [Part::default(); PARTS];
    for pixel in pixels {
        let color = colorful(*pixel);
        if color < GRAY {
            continue;
        }
        let part = &mut wheel[part_of(*pixel)];
        part.count += 1.0;
        part.weight += color;
        for (sum, value) in part.sum.iter_mut().zip(pixel) {
            *sum += value * color;
        }
    }
    // With its neighbors, because the color of a thing is never only one.
    let near = |at: usize| {
        let mut all = Part::default();
        for step in [PARTS - 1, 0, 1] {
            let part = wheel[(at + step) % PARTS];
            all.count += part.count;
            all.weight += part.weight;
            for (sum, value) in all.sum.iter_mut().zip(part.sum) {
                *sum += value;
            }
        }
        all
    };
    let mut parts: Vec<(usize, Part)> = (0..PARTS)
        .map(|at| (at, near(at)))
        .filter(|(at, part)| wheel[*at].count > 0.0 && part.count >= SHARE * pixels.len() as f32)
        .collect();
    parts.sort_by(|one, two| two.1.weight.total_cmp(&one.1.weight));
    let most = parts.first().map_or(0.0, |(_, part)| part.weight);
    let mut found: Vec<(usize, Lab)> = Vec::new();
    for (at, part) in parts {
        let is_new = found.iter().all(|(other, _)| away(at, *other) >= APART);
        // A few pixels are enough for the only color, but not beside another one.
        if found.len() < 3 && is_new && part.weight >= most * 0.06 {
            found.push((at, part.sum.map(|sum| sum / part.weight)));
        }
    }
    found.into_iter().map(|(_, color)| color).collect()
}

/// So that neighbors are close on the wheel, and the largest step is never made.
fn in_order(mut colors: Vec<Lab>) -> Vec<Lab> {
    colors.sort_by_key(|color| part_of(*color));
    let count = colors.len();
    if count > 2 {
        let step = |at: usize| {
            let (from, to) = (part_of(colors[at]), part_of(colors[(at + 1) % count]));
            (to + PARTS - from) % PARTS
        };
        let widest = (0..count).max_by_key(|at| step(*at)).unwrap_or(0);
        colors.rotate_left((widest + 1) % count);
    }
    colors
}

impl Tones {
    /// The colors of a cover. None when it cannot be read or nothing of it is to be seen.
    pub fn of_file(path: &Path) -> Option<Self> {
        Self::of_picture(&std::fs::read(path).ok()?)
    }

    fn of_picture(file: &[u8]) -> Option<Self> {
        let mut reader = ImageReader::new(Cursor::new(file))
            .with_guessed_format()
            .ok()?;
        let mut limits = Limits::default();
        limits.max_image_width = Some(MOST_PIXELS);
        limits.max_image_height = Some(MOST_PIXELS);
        limits.max_alloc = Some(MOST_BYTES);
        reader.limits(limits);
        let small = reader.decode().ok()?.thumbnail_exact(SIDE, SIDE).to_rgba8();
        let pixels = small.pixels().filter(|pixel| pixel.0[3] >= 128);
        let pixels: Vec<Lab> = pixels
            .map(|pixel| to_lab([pixel.0[0], pixel.0[1], pixel.0[2]]))
            .collect();
        (!pixels.is_empty()).then(|| Self::of_pixels(&pixels))
    }

    fn of_pixels(pixels: &[Lab]) -> Self {
        let mut colors = in_order(chosen(pixels).into_iter().map(readable).collect());
        match colors[..] {
            [] => colors = vec![[LIGHT.1, 0.0, 0.0], [0.7, 0.0, 0.0]],
            // The same color, a little darker and lighter.
            [[light, a, b]] => {
                let light = light.clamp(LIGHT.0 + 0.04, LIGHT.1 - 0.04);
                colors = vec![[light - 0.04, a, b], [light + 0.04, a, b]];
            }
            _ => {}
        }
        Self::run(&colors)
    }

    /// Softly from one to the next. There is at least one.
    fn run(colors: &[Lab]) -> Self {
        let last = colors.len() - 1;
        Self(Arc::new(std::array::from_fn(|step| {
            let place = step as f32 / (STEPS - 1) as f32 * last as f32;
            let from = (place as usize).min(last.saturating_sub(1));
            let part = place - from as f32;
            let part = part * part * (3.0 - 2.0 * part);
            let (one, two) = (colors[from], colors[(from + 1).min(last)]);
            shown([0, 1, 2].map(|axis| one[axis] + (two[axis] - one[axis]) * part))
        })))
    }

    /// Of the cover that is there while Spotify's DJ speaks.
    pub fn of_dj() -> Self {
        static DJ: LazyLock<Tones> = LazyLock::new(|| {
            let colors = super::dj::colors().map(|color| readable(to_lab(color)));
            Tones::run(&colors)
        });
        DJ.clone()
    }

    /// At a place from 0 to 1, as `#rrggbb`.
    pub fn at(&self, place: f32) -> String {
        let step = (place.clamp(0.0, 1.0) * (STEPS - 1) as f32).round() as usize;
        let [red, green, blue] = self.0[step];
        format!("#{red:02x}{green:02x}{blue:02x}")
    }
}

/// From the colors of one cover to those of the next. None is the color of the widget.
#[derive(Default)]
pub struct Glide {
    now: Option<Tones>,
    before: Option<(Option<Tones>, Instant)>,
    is_known: bool,
}

impl Glide {
    pub fn update(&mut self, tones: Option<Tones>, now: Instant) {
        if self
            .before
            .as_ref()
            .is_some_and(|(_, since)| now >= *since + GLIDE)
        {
            self.before = None;
        }
        if self.is_known && tones == self.now {
            return;
        }
        let old = std::mem::replace(&mut self.now, tones);
        // The first colors are simply there. While somebody skips quickly, the first ones go on
        // leaving.
        let is_early = |since: Instant| now < since + GLIDE / 2;
        if self.is_known
            && self
                .before
                .as_ref()
                .is_none_or(|(_, since)| !is_early(*since))
        {
            self.before = Some((old, now));
        }
        self.is_known = true;
    }

    pub fn tones(&self) -> Option<&Tones> {
        self.now.as_ref()
    }

    /// The colors that leave, and how much of the new ones is there, from 0 to 1.
    pub fn leaving(&self, now: Instant) -> Option<(Option<&Tones>, f32)> {
        let (old, since) = self.before.as_ref()?;
        let part = now.saturating_duration_since(*since).as_secs_f32() / GLIDE.as_secs_f32();
        let soft = part * part * (3.0 - 2.0 * part);
        (part < 1.0).then_some((old.as_ref(), soft))
    }
}

#[cfg(test)]
#[path = "tones_tests.rs"]
pub mod tests;
