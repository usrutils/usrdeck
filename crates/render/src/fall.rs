// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Snow and rain that fall over all keys and the strip, as if the deck were one window. What is
//! between them hides a flake, and it comes out again below.
//!
//! Where a flake is depends only on the time, so a deck that gets fewer pictures shows it at the
//! same places. They are few, small and not solid, so that texts and icons stay readable.

use image::RgbaImage;
use usrdeck_core::closed::{Front, Place};
use usrdeck_core::sky::{Amount, Kind};

/// Pixels of the window for each flake of snow, with keys of `KEY` pixels.
const SPARSE: [(Amount, f32); 3] = [
    (Amount::Little, 34_000.),
    (Amount::Medium, 18_000.),
    (Amount::Much, 9_000.),
];
/// The keys that all lengths here are for.
const KEY: f32 = 120.;
/// Rain leans by this much of its length.
const LEAN: f32 = 0.1;
const WHITE: [f32; 3] = [255., 255., 255.];
const WATER: [f32; 3] = [170., 205., 245.];

/// Numbers that look like chance and are the same every time.
fn chance(seed: u64) -> f32 {
    // SplitMix64, by Sebastiano Vigna, in the public domain.
    let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
}

fn between(seed: u64, from: f32, to: f32) -> f32 {
    from + (to - from) * chance(seed)
}

/// A flake or a drop.
struct Drop {
    seed: u64,
    /// Where it is at the start, as a part of its way.
    start: f64,
    /// Pixels in a second.
    speed: f64,
    /// The radius of a flake, or half the width of a drop.
    size: f32,
    /// 0 for snow.
    length: f32,
    /// How far it moves to the sides, and how fast.
    sway: f32,
    pace: f64,
    strength: f32,
}

/// Where something is at a moment. A drop goes from there up to `length`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    x: f32,
    y: f32,
    size: f32,
    length: f32,
    strength: f32,
}

pub struct Fall {
    kind: Kind,
    width: f32,
    height: f32,
    drops: Vec<Drop>,
}

impl Fall {
    pub fn new(kind: Kind, amount: Amount, front: &Front) -> Self {
        let key = front.keys.first().map_or(KEY, |key| key.width as f32);
        let scale = (key / KEY).clamp(0.6, 1.2);
        let (width, height) = (front.width as f32, front.height as f32);
        let sparse = SPARSE.iter().find(|(one, _)| *one == amount);
        let sparse = sparse.map_or(SPARSE[1].1, |(_, sparse)| *sparse) * scale;
        let count = (width * height / sparse).ceil().clamp(1., 200.) as u64;
        let drop = |ix: u64| {
            let seed = ix * 16 + 1;
            // Those that are near are larger and faster.
            let near = chance(seed);
            let own = |least: f32, most: f32| (least + (most - least) * near) * scale;
            let start = f64::from(chance(seed + 1));
            match kind {
                Kind::Snow => Drop {
                    seed,
                    start,
                    speed: f64::from(own(34., 62.)),
                    size: own(1.6, 3.4),
                    length: 0.,
                    sway: between(seed + 2, 4., 12.) * scale,
                    pace: f64::from(between(seed + 3, 0.5, 1.1)),
                    strength: 0.45 + 0.35 * near,
                },
                Kind::Rain => Drop {
                    seed,
                    start,
                    speed: f64::from(own(300., 430.)),
                    size: own(0.7, 1.1),
                    length: own(13., 22.),
                    sway: 0.,
                    pace: 0.,
                    strength: 0.45 + 0.25 * near,
                },
            }
        };
        Self {
            kind,
            width,
            height,
            drops: (0..count).map(drop).collect(),
        }
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// `time` is in seconds since it began.
    pub fn marks(&self, time: f64) -> Vec<Mark> {
        let time = time.max(0.);
        let marks = self.drops.iter().map(|drop| {
            let room = drop.size + 1.;
            let way = f64::from(self.height + drop.length + 2. * room);
            let passed = drop.start * way + drop.speed * time;
            // Each time it comes from above again at another place.
            let lap = (passed / way).floor();
            let y = (passed - lap * way) as f32 - room;
            let place = drop.seed + 7 + (lap as u64).wrapping_mul(0x1_0000);
            let swing = (time * drop.pace + drop.start).fract() as f32;
            let sway = drop.sway * (swing * std::f32::consts::TAU).sin();
            // Rain goes to the left on its way, so it starts further to the right.
            let lean = LEAN * (self.height - y).max(0.) * f32::from(self.kind == Kind::Rain);
            Mark {
                x: chance(place) * self.width + sway + lean,
                y,
                size: drop.size,
                length: drop.length,
                strength: drop.strength,
            }
        });
        marks.collect()
    }

    /// Draws what is over this part of the deck. `level` is how much of it is there, up to 1.
    pub fn lay_over(&self, picture: &mut RgbaImage, place: Place, marks: &[Mark], level: f32) {
        let color = match self.kind {
            Kind::Snow => WHITE,
            Kind::Rain => WATER,
        };
        let level = level.clamp(0., 1.);
        for mark in marks.iter().filter(|mark| mark.is_over(place)) {
            mark.draw(picture, place, color, level);
        }
    }
}

impl Mark {
    /// Left, top, right and bottom, with the soft edge.
    fn bounds(&self) -> [f32; 4] {
        let room = self.size + 1.;
        [
            self.x - room,
            self.y - self.length - room,
            self.x + LEAN * self.length + room,
            self.y + room,
        ]
    }

    pub fn is_over(&self, place: Place) -> bool {
        let [left, top, right, bottom] = self.bounds();
        let (x, y) = (place.x as f32, place.y as f32);
        right > x && left < x + place.width as f32 && bottom > y && top < y + place.height as f32
    }

    fn draw(&self, picture: &mut RgbaImage, place: Place, color: [f32; 3], level: f32) {
        let (x, y) = (self.x - place.x as f32, self.y - place.y as f32);
        let [left, top, right, bottom] = self.bounds();
        let (left, right) = (left - place.x as f32, right - place.x as f32);
        let (top, bottom) = (top - place.y as f32, bottom - place.y as f32);
        let range =
            |from: f32, to: f32, most: u32| from.max(0.) as u32..(to.max(0.) as u32 + 1).min(most);
        for row in range(top, bottom, picture.height()) {
            let down = row as f32 + 0.5 - y;
            // A drop is thin at its end.
            let up = (-down).clamp(0., self.length);
            let thin = if self.length > 0. {
                1. - 0.85 * up / self.length
            } else {
                1.
            };
            for column in range(left, right, picture.width()) {
                let across = column as f32 + 0.5 - (x + LEAN * up);
                let away = (across * across + (down + up) * (down + up)).sqrt();
                let edge = (self.size + 0.5 - away).clamp(0., 1.);
                let part = edge * thin * self.strength * level;
                if part <= 0. {
                    continue;
                }
                let pixel = picture.get_pixel_mut(column, row);
                for (own, color) in pixel.0.iter_mut().zip(color) {
                    let ground = f32::from(*own);
                    *own = (ground + (color - ground) * part).round() as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;
    use usrdeck_core::model::DeckInfo;

    fn front() -> Front {
        Front::new(&DeckInfo {
            id: String::new(),
            name: String::new(),
            columns: 4,
            rows: 2,
            key_size: 120,
            dials: 4,
            touch_keys: 0,
            strip: Some((800, 100)),
            simulated: true,
        })
    }

    fn all_amounts(kind: Kind) -> [Fall; 3] {
        SPARSE.map(|(amount, _)| Fall::new(kind, amount, &front()))
    }

    #[test]
    fn everything_falls_and_none_gets_lost() {
        for kind in [Kind::Snow, Kind::Rain] {
            let [little, medium, much] = all_amounts(kind);
            assert!(little.drops.len() < medium.drops.len());
            assert!(medium.drops.len() < much.drops.len());
            for time in [0., 1.3, 86_400. * 30.] {
                let (old, new) = (medium.marks(time), medium.marks(time + 0.05));
                let fell = |(old, new): (&Mark, &Mark)| new.y > old.y;
                let fallen = old.iter().zip(&new).filter(|pair| fell(*pair)).count();
                // The others came from above again.
                assert!(fallen * 10 >= old.len() * 7, "{fallen} of {}", old.len());
                let is_near = |mark: &Mark| mark.x > -20. && mark.x < 870. && mark.y < 505.;
                assert!(new.iter().all(is_near));
            }
        }
    }

    #[test]
    fn a_flake_goes_behind_the_gap_and_comes_out_below() {
        let front = front();
        let fall = Fall::new(Kind::Snow, Amount::Much, &front);
        let (above, below) = (front.keys[1], front.keys[5]);
        // The gap between the rows is 40 pixels high.
        let mark = |y| Mark {
            x: above.x as f32 + 60.,
            y,
            size: 3.,
            length: 0.,
            strength: 0.8,
        };
        let edge = (above.y + above.height) as f32;
        assert!(mark(edge - 5.).is_over(above) && !mark(edge - 5.).is_over(below));
        assert!(!mark(edge + 20.).is_over(above) && !mark(edge + 20.).is_over(below));
        assert!(mark(edge + 45.).is_over(below));
        // Half of it is on the key above.
        let mut picture = RgbaImage::from_pixel(120, 120, Rgba([0, 0, 0, 255]));
        fall.lay_over(&mut picture, above, &[mark(edge)], 1.);
        assert!(picture.get_pixel(60, 119)[0] > 150);
        assert_eq!(picture.get_pixel(60, 110)[0], 0);
    }

    #[test]
    fn most_of_a_picture_stays_as_it_is() {
        for kind in [Kind::Snow, Kind::Rain] {
            let front = front();
            let [.., much] = all_amounts(kind);
            let marks = much.marks(12.);
            let (mut pixels, mut changed) = (0, 0);
            for place in front.keys.iter().chain(&front.strip) {
                let ground = Rgba([40, 90, 40, 255]);
                let mut picture = RgbaImage::from_pixel(place.width, place.height, ground);
                much.lay_over(&mut picture, *place, &marks, 0.);
                assert!(picture.pixels().all(|pixel| *pixel == ground));
                much.lay_over(&mut picture, *place, &marks, 1.);
                assert!(
                    picture
                        .pixels()
                        .all(|pixel| pixel[3] == 255 && pixel[0] < 220)
                );
                pixels += picture.pixels().len();
                changed += picture.pixels().filter(|pixel| **pixel != ground).count();
            }
            assert!(
                changed > 100 && changed * 50 < pixels,
                "{changed} of {pixels}"
            );
        }
    }

    /// `USRDECK_PREVIEW=folder cargo test -p usrdeck-render -- --ignored fall`
    #[test]
    #[ignore = "writes pictures for somebody to look at"]
    fn pictures() {
        let folder = std::env::var_os("USRDECK_PREVIEW").expect("a folder in USRDECK_PREVIEW");
        let front = front();
        for (kind, name) in [(Kind::Snow, "snow"), (Kind::Rain, "rain")] {
            for (fall, (_, sparse)) in all_amounts(kind).iter().zip(SPARSE) {
                let marks = fall.marks(3.);
                let gap = Rgba([70, 70, 74, 255]);
                let mut all = RgbaImage::from_pixel(front.width, front.height, gap);
                for place in front.keys.iter().chain(&front.strip) {
                    let ground = Rgba([18, 18, 22, 255]);
                    let mut picture = RgbaImage::from_pixel(place.width, place.height, ground);
                    fall.lay_over(&mut picture, *place, &marks, 1.);
                    let (x, y) = (place.x.into(), place.y.into());
                    image::imageops::replace(&mut all, &picture, x, y);
                }
                let path = std::path::Path::new(&folder).join(format!("{name}-{sparse}.png"));
                all.save(path).unwrap();
            }
        }
    }
}
