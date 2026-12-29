// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What moves while Spotify's DJ speaks: soft fields of color that drift through the dark. The
//! colors and the sign are our own. Everything is made once and small, and the renderer scales
//! it. A moment later only places are new, or it is a picture that the renderer already has.

use std::f32::consts::TAU;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use png::{BitDepth, ColorType, Encoder};

use crate::pen::{Pen, area, faded};

/// Until it starts again, without a jump.
const LOOP: Duration = Duration::from_secs(10);
/// Pictures in one loop.
const MOMENTS: u32 = 100;
pub const FRAME: Duration = Duration::from_millis(100);

const NIGHT: [f32; 3] = [6.0, 15.0, 34.0];

/// One color that wanders around its place. All numbers are parts of the picture, and the speeds
/// are whole rounds in a loop.
struct Field {
    color: [f32; 3],
    at: (f32, f32),
    way: (f32, f32),
    rounds: (f32, f32),
    start: f32,
    /// How far it reaches.
    size: f32,
    strength: f32,
}

const FIELDS: [Field; 3] = [
    Field {
        color: [38.0, 92.0, 245.0],
        at: (0.72, 0.66),
        way: (0.2, 0.24),
        rounds: (1.0, 1.0),
        start: 0.0,
        size: 0.42,
        strength: 0.95,
    },
    Field {
        color: [160.0, 70.0, 232.0],
        at: (0.5, 0.25),
        way: (0.34, 0.16),
        rounds: (-1.0, 1.0),
        start: 0.35,
        size: 0.34,
        strength: 0.8,
    },
    Field {
        color: [28.0, 214.0, 164.0],
        at: (0.26, 0.6),
        way: (0.2, 0.26),
        rounds: (1.0, -1.0),
        start: 0.6,
        size: 0.32,
        strength: 0.85,
    },
];

impl Field {
    fn place(&self, moment: u32) -> (f32, f32) {
        let part = moment as f32 / MOMENTS as f32;
        let turn = |rounds: f32| (part * rounds + self.start) * TAU;
        (
            self.at.0 + self.way.0 * turn(self.rounds.0).cos(),
            self.at.1 + self.way.1 * turn(self.rounds.1).sin(),
        )
    }

    /// How much of the color is there, this far from its middle.
    fn cover(&self, away: f32) -> f32 {
        self.strength * (-away * away / (self.size * self.size)).exp()
    }
}

/// Which of the pictures it is after this time.
pub fn moment(passed: Duration) -> u32 {
    (passed.as_millis() % LOOP.as_millis() / FRAME.as_millis()) as u32
}

/// A little noise, always the same, so that no steps are to be seen between two shades.
fn noise(x: u32, y: u32, salt: u32) -> f32 {
    let mut mixed = x.wrapping_mul(0x9e37_79b1) ^ y.wrapping_mul(0x85eb_ca77) ^ (salt << 7);
    mixed = (mixed ^ (mixed >> 15)).wrapping_mul(0x2c1b_3c6d);
    mixed = (mixed ^ (mixed >> 12)).wrapping_mul(0x297a_2d39);
    ((mixed ^ (mixed >> 15)) & 0xffff) as f32 / 65536.0
}

fn address((width, height): (u32, u32), kind: ColorType, pixels: &[u8]) -> String {
    let mut file = Vec::new();
    let mut encoder = Encoder::new(&mut file, width, height);
    encoder.set_color(kind);
    encoder.set_depth(BitDepth::Eight);
    let written = encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(pixels));
    written.expect("a picture in memory");
    format!("data:image/png;base64,{}", STANDARD.encode(file))
}

/// From left to right.
pub fn colors() -> [[u8; 3]; 3] {
    let mut fields = FIELDS.each_ref();
    fields.sort_by(|one, two| one.at.0.total_cmp(&two.at.0));
    fields.map(|field| field.color.map(|channel| channel as u8))
}

/// Pixels of a cover. The renderer makes it as large as it has to be.
const SIDE: u32 = 48;

fn picture(moment: u32) -> String {
    let places = FIELDS.each_ref().map(|field| field.place(moment));
    let mut pixels = Vec::with_capacity((SIDE * SIDE * 3) as usize);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let at = |pixel: u32| (pixel as f32 + 0.5) / SIDE as f32;
            let mut color = NIGHT;
            for (field, place) in FIELDS.iter().zip(places) {
                let part = field.cover((at(x) - place.0).hypot(at(y) - place.1));
                for (channel, new) in color.iter_mut().zip(field.color) {
                    *channel += (new - *channel) * part;
                }
            }
            let grain = noise(x, y, 0);
            pixels.extend(color.map(|channel| (channel + grain) as u8));
        }
    }
    address((SIDE, SIDE), ColorType::Rgb, &pixels)
}

/// The square cover at a moment.
pub fn cover(moment: u32) -> String {
    static MADE: Mutex<Vec<Option<String>>> = Mutex::new(Vec::new());
    let mut made = MADE.lock().unwrap_or_else(PoisonError::into_inner);
    made.resize(MOMENTS as usize, None);
    made[(moment % MOMENTS) as usize]
        .get_or_insert_with(|| picture(moment))
        .clone()
}

/// Goes over the cover and does not move.
pub static SIGN: LazyLock<String> = LazyLock::new(|| {
    let sign = STANDARD.encode(include_str!("dj-sign.svg"));
    format!("data:image/svg+xml;base64,{sign}")
});

/// How bright it is behind text.
const DIM: f32 = 0.4;
/// Between the fields, already dim.
const SHADE: &str = "#050b18";
/// Twice as wide as high, because most widgets are flat.
const SPOT: (u32, u32) = (96, 48);
/// A field ends here, counted in its size. Nothing is left of it there.
const EDGE: f32 = 2.2;

static SPOTS: LazyLock<[String; 3]> = LazyLock::new(|| {
    [0, 1, 2].map(|index| {
        let field = &FIELDS[index];
        let end = field.cover(EDGE * field.size);
        let mut pixels = Vec::with_capacity((SPOT.0 * SPOT.1 * 4) as usize);
        for y in 0..SPOT.1 {
            for x in 0..SPOT.0 {
                let at =
                    |pixel: u32, side: u32| ((pixel as f32 + 0.5) / side as f32 * 2.0 - 1.0) * EDGE;
                let away = at(x, SPOT.0).hypot(at(y, SPOT.1)) * field.size;
                let part = (field.cover(away) - end).max(0.0) * DIM * 255.0;
                // Dim already here, because the noise has to be in the last picture.
                let grain = match part > 0.0 {
                    true => noise(x, y, index as u32 + 1),
                    false => 0.0,
                };
                pixels.extend(field.color.map(|channel| channel as u8));
                pixels.push((part + grain) as u8);
            }
        }
        address(SPOT, ColorType::Rgba, &pixels)
    })
});

/// Behind the text of a widget with any width.
pub fn behind(pen: &mut Pen, moment: u32, opacity: f32) {
    let (width, height) = (pen.width, pen.height);
    pen.fill(area(0.0, 0.0, width, height), &faded(SHADE, opacity), 0.0);
    for (field, spot) in FIELDS.iter().zip(SPOTS.iter()) {
        let (x, y) = field.place(moment);
        // The fields of a wide widget are flat and lie next to each other.
        let reach = (width * 0.7).max(height * 1.6);
        let side = (reach * field.size * EDGE).round() * 2.0;
        // Up and down only a little, or the middle would leave a flat widget.
        let middle = (x * width, height * 0.5 + (y - 0.5) * height * 1.2);
        let place = area(
            middle.0 - side / 2.0,
            middle.1 - side / 4.0,
            side,
            side / 2.0,
        );
        pen.fading_image(place, spot.clone(), 0.0, opacity);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loop_has_no_jump() {
        assert_eq!(moment(Duration::ZERO), 0);
        assert_eq!(moment(Duration::from_millis(9_999)), MOMENTS - 1);
        assert_eq!(moment(LOOP), 0);
        assert_eq!(FRAME * MOMENTS, LOOP);
        for field in &FIELDS {
            let step = |from: u32, to: u32| {
                let (from, to) = (field.place(from), field.place(to));
                (from.0 - to.0).hypot(from.1 - to.1)
            };
            let largest = (1..MOMENTS).map(|to| step(to - 1, to)).fold(0.0, f32::max);
            assert!(step(MOMENTS - 1, 0) <= largest * 1.01);
            assert!(largest < 0.04, "{largest}");
        }
    }

    #[test]
    fn pictures_are_small_and_made_once() {
        assert_eq!(cover(7), cover(MOMENTS + 7));
        assert_ne!(cover(7), cover(8));
        assert!((0..MOMENTS).all(|moment| cover(moment).len() < 12_000));
        assert!(SPOTS.iter().all(|spot| spot.len() < 40_000));
    }
}
