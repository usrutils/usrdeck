// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Light and movement over a picture, where somebody presses, turns or touches the deck.
//!
//! All of it is a function of the time since the input. So a slow deck only gets fewer pictures,
//! and nothing has to be counted while no picture is drawn. Light is added as on a screen: white
//! text stays white, and the ground behind it gets the color.

use std::time::{Duration, Instant};

use image::RgbaImage;
use usrdeck_core::effect::Effect;

/// Until something that is held is all there.
const RISE: Duration = Duration::from_millis(70);
/// After the release.
const FALL: Duration = Duration::from_millis(260);
/// How long a ring, a spark or a touch lives.
const LIFE: Duration = Duration::from_millis(400);
/// How fast a turn follows the dial.
const FOLLOW: f32 = 0.07;
/// The light of a turn stays this long after the last step.
const REST: Duration = Duration::from_millis(110);
/// How many steps the light may be behind. A fast turn does not go on after its end.
const MOST_BEHIND: f32 = 4.;
/// More rings at once would be a surface.
const MOST_RINGS: usize = 3;
/// How far one step moves something, in pixels.
const STEP: f32 = 14.;
/// From one wave to the next. Fast turns move less than half of it from picture to picture, or
/// they would seem to go backwards.
const WAVE: f32 = 46.;

type Point = (f32, f32);

/// Softly from 0 to 1.
fn soft(part: f32) -> f32 {
    let part = part.clamp(0., 1.);
    part * part * (3. - 2. * part)
}

/// Fast at first.
fn quick(part: f32) -> f32 {
    1. - (1. - part.clamp(0., 1.)).powi(3)
}

fn part_of(length: Duration, since: Instant, now: Instant) -> f32 {
    now.saturating_duration_since(since).as_secs_f32() / length.as_secs_f32()
}

/// A key or dial that somebody pressed.
#[derive(Clone, Debug)]
pub struct Press {
    /// The last few presses, the newest one last.
    rings: Vec<Instant>,
    /// How much light was left from the one before.
    from: f32,
    released: Option<Instant>,
}

impl Press {
    pub fn new(now: Instant) -> Self {
        Self {
            rings: vec![now],
            from: 0.,
            released: None,
        }
    }

    /// Somebody pressed it again.
    pub fn again(&mut self, now: Instant) {
        self.from = self.level(now);
        self.released = None;
        self.rings.retain(|ring| part_of(LIFE, *ring, now) < 1.);
        self.rings.push(now);
        let old = self.rings.len().saturating_sub(MOST_RINGS);
        self.rings.drain(..old);
    }

    fn pressed(&self) -> Instant {
        self.rings.last().copied().unwrap_or_else(Instant::now)
    }

    pub fn is_held(&self) -> bool {
        self.released.is_none()
    }

    pub fn release(&mut self, now: Instant) {
        // Also a short press is seen.
        self.released = Some(now.max(self.pressed() + RISE));
    }

    fn level(&self, now: Instant) -> f32 {
        let rise = soft(part_of(RISE, self.pressed(), now));
        let level = self.from + (1. - self.from) * rise;
        let fall = self.released.map(|at| soft(part_of(FALL, at, now)));
        level * (1. - fall.unwrap_or_default())
    }

    fn rings(&self, now: Instant) -> impl Iterator<Item = f32> {
        let parts = self.rings.iter().map(move |ring| part_of(LIFE, *ring, now));
        parts.filter(|part| *part < 1.)
    }

    /// From this time on it looks the same while it is held.
    pub fn rests(&self) -> Instant {
        self.pressed() + LIFE
    }

    pub fn is_over(&self, now: Instant) -> bool {
        self.released
            .is_some_and(|at| now >= (at + FALL).max(self.rests()))
    }
}

/// A dial that somebody turns.
#[derive(Clone, Debug)]
pub struct Motion {
    /// In steps. The light follows from one to the other.
    from: f32,
    goal: f32,
    /// The last step, and how much light there was.
    at: Instant,
    level: f32,
    is_forward: bool,
}

impl Motion {
    pub fn new(steps: i32, now: Instant) -> Self {
        let mut motion = Self {
            from: 0.,
            goal: 0.,
            at: now,
            level: 0.,
            is_forward: true,
        };
        motion.turn(steps, now);
        motion
    }

    pub fn turn(&mut self, steps: i32, now: Instant) {
        // Far more than one turn at once, and small enough for exact numbers.
        let steps = steps.clamp(-60, 60) as f32;
        self.level = self.level(now);
        self.from = self.position(now);
        self.goal += steps;
        self.from = self
            .from
            .clamp(self.goal - MOST_BEHIND, self.goal + MOST_BEHIND);
        self.is_forward = if steps == 0. {
            self.is_forward
        } else {
            steps > 0.
        };
        self.at = now;
        // Everything repeats, so the numbers can start again long before they get inexact.
        if self.goal.abs() > 100_000. {
            (self.from, self.goal) = (self.from - self.goal, 0.);
        }
    }

    fn position(&self, now: Instant) -> f32 {
        let passed = now.saturating_duration_since(self.at).as_secs_f32();
        self.goal - (self.goal - self.from) * (-passed / FOLLOW).exp()
    }

    fn level(&self, now: Instant) -> f32 {
        let rise = self.level + (1. - self.level) * soft(part_of(RISE, self.at, now));
        rise * (1. - soft(part_of(FALL, self.at + REST, now)))
    }

    /// -1 or 1.
    fn way(&self) -> f32 {
        if self.is_forward { 1. } else { -1. }
    }

    /// How far it pushes, from -1 to 1. It goes back by itself.
    fn push(&self, now: Instant) -> f32 {
        let behind = (self.goal - self.position(now)) / 2.;
        let passed = now.saturating_duration_since(self.at).as_secs_f32();
        // Softly at first, or a single step would be a jump.
        behind.clamp(-1., 1.) * soft(passed / 0.03 + self.level)
    }

    pub fn is_over(&self, now: Instant) -> bool {
        now >= self.at + REST + FALL
    }
}

/// A finger on the touch strip. The deck tells about it when it is over.
#[derive(Clone, Debug)]
pub struct Stroke {
    from: Point,
    to: Point,
    at: Instant,
}

impl Stroke {
    pub fn new(from: (u32, u32), to: (u32, u32), now: Instant) -> Self {
        // No strip is that large, but an input can say so.
        let point = |(x, y): (u32, u32)| (x.min(10_000) as f32, y.min(10_000) as f32);
        Self {
            from: point(from),
            to: point(to),
            at: now,
        }
    }

    pub fn is_over(&self, now: Instant) -> bool {
        part_of(LIFE, self.at, now) >= 1.
    }
}

/// Which effect, and in which color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub effect: Effect,
    pub color: [u8; 3],
}

/// The columns and rows of a picture that something can change.
#[derive(Clone, Copy)]
struct Field {
    left: u32,
    right: u32,
    top: u32,
    bottom: u32,
}

impl Field {
    fn all(picture: &RgbaImage) -> Self {
        Self::columns(picture, 0, picture.width())
    }

    fn columns(picture: &RgbaImage, left: u32, width: u32) -> Self {
        let right = left.saturating_add(width).min(picture.width());
        Self {
            left: left.min(right),
            right,
            top: 0,
            bottom: picture.height(),
        }
    }

    /// The part of it around a point.
    fn around(self, (x, y): Point, reach: f32) -> Self {
        let low = |at: f32| (at - reach).max(0.) as u32;
        let high = |at: f32| (at + reach).max(0.).ceil() as u32;
        let right = high(x).min(self.right);
        let bottom = high(y).min(self.bottom);
        Self {
            left: low(x).max(self.left).min(right),
            right,
            top: low(y).max(self.top).min(bottom),
            bottom,
        }
    }

    fn width(self) -> f32 {
        (self.right - self.left) as f32
    }

    fn height(self) -> f32 {
        (self.bottom - self.top) as f32
    }

    fn middle(self) -> f32 {
        (self.left + self.right) as f32 / 2.
    }
}

/// Adds light. `amount` says how much there is at a point, up to 1.
fn shine(picture: &mut RgbaImage, field: Field, color: [u8; 3], amount: impl Fn(f32, f32) -> f32) {
    if field.left >= field.right {
        return;
    }
    let row = picture.width() as usize * 4;
    let columns = field.left as usize * 4..field.right as usize * 4;
    let rows = picture.chunks_exact_mut(row).enumerate();
    let rows = rows.skip(field.top as usize);
    for (y, row) in rows.take((field.bottom - field.top) as usize) {
        let pixels = row[columns.clone()].as_chunks_mut::<4>().0;
        for (x, pixel) in (field.left..).zip(pixels) {
            let amount = amount(x as f32 + 0.5, y as f32 + 0.5);
            if amount <= 0.004 {
                continue;
            }
            let amount = (amount.min(1.) * 256.) as u32;
            for (value, light) in pixel.iter_mut().zip(color) {
                let free = 255 - u32::from(*value);
                *value += (free * u32::from(light) * amount / (255 * 256)) as u8;
            }
        }
    }
}

/// Draws a part of the picture again, each point from another place. None: black.
fn bend(picture: &mut RgbaImage, field: Field, light: f32, from: impl Fn(Point) -> Option<Point>) {
    let old = picture.clone();
    let (width, height) = (old.width() as i32, old.height() as i32);
    let light = (light.clamp(0., 1.) * 256.) as u32;
    let get = |x: i32, y: i32| {
        let (x, y) = (x.clamp(0, width - 1), y.clamp(0, height - 1));
        old.get_pixel(x as u32, y as u32).0
    };
    for y in field.top..field.bottom {
        for x in field.left..field.right {
            let source = from((x as f32 + 0.5, y as f32 + 0.5));
            let color = source.map_or([0; 3], |(x, y)| {
                let (x, y) = (x - 0.5, y - 0.5);
                let (left, top) = (x.floor(), y.floor());
                let across = ((x - left) * 256.) as u32;
                let down = ((y - top) * 256.) as u32;
                let (left, top) = (left as i32, top as i32);
                let (a, b) = (get(left, top), get(left + 1, top));
                let (c, d) = (get(left, top + 1), get(left + 1, top + 1));
                [0, 1, 2].map(|at| {
                    let mix = |one: u8, other: u8, part: u32| {
                        u32::from(one) * (256 - part) + u32::from(other) * part
                    };
                    let (above, below) = (mix(a[at], b[at], across), mix(c[at], d[at], across));
                    let sum = (above * (256 - down) + below * down) >> 16;
                    (sum * light / 256) as u8
                })
            });
            let [red, green, blue] = color;
            picture.put_pixel(x, y, image::Rgba([red, green, blue, 255]));
        }
    }
}

/// 1 on the line, and less on both sides of it.
fn line(away: f32, width: f32) -> f32 {
    let part = away / width;
    (-part * part).exp()
}

fn distance((x, y): Point, (other_x, other_y): Point) -> f32 {
    (x - other_x).hypot(y - other_y)
}

/// Numbers from 0 to 1 that look random and are always the same.
fn chance(number: i32, which: u32) -> f32 {
    let mut value = (number as u32).wrapping_mul(0x9e37_79b9) ^ which.wrapping_mul(0x85eb_ca6b);
    value = (value ^ (value >> 15)).wrapping_mul(0x2c1b_3c6d);
    value = (value ^ (value >> 12)).wrapping_mul(0x297a_2d39);
    (value ^ (value >> 15)) as f32 / u32::MAX as f32
}

/// A bright point with a soft edge.
fn spark(picture: &mut RgbaImage, field: Field, at: Point, size: f32, color: [u8; 3], level: f32) {
    let near = field.around(at, size * 3.);
    // White in the middle, as something hot.
    shine(picture, near, color, |x, y| {
        level * line(distance((x, y), at), size * 1.4)
    });
    shine(picture, near, [255; 3], |x, y| {
        level * 0.9 * line(distance((x, y), at), size * 0.6)
    });
}

/// `count` sparks that fly away from a point. `angles` is the first one and how far they spread.
fn burst(
    picture: &mut RgbaImage,
    field: Field,
    (from, reach): (Point, f32),
    angles: (f32, f32),
    color: [u8; 3],
    part: f32,
) {
    const COUNT: i32 = 14;
    for number in 0..COUNT {
        let turn = (number as f32 + chance(number, 1)) / COUNT as f32;
        let angle = angles.0 + angles.1 * turn;
        let away = reach * (0.45 + 0.55 * chance(number, 2)) * quick(part);
        let at = (
            from.0 + angle.cos() * away,
            // They fall a little.
            from.1 + angle.sin() * away + 0.25 * reach * part * part,
        );
        let size = (1.6 + 1.8 * chance(number, 3)) * (1. - 0.5 * part);
        spark(picture, field, at, size, color, (1. - part).powf(0.7));
    }
}

/// How far a point is inside of a rounded square, for a light at its edge.
fn from_edge((x, y): Point, size: (f32, f32), radius: f32) -> f32 {
    let across = (x - size.0 / 2.).abs() - (size.0 / 2. - radius);
    let down = (y - size.1 / 2.).abs() - (size.1 / 2. - radius);
    let outside = across.max(0.).hypot(down.max(0.));
    radius - outside - across.max(down).min(0.)
}

/// Over a key.
pub fn press_key(picture: &mut RgbaImage, style: Style, press: &Press, now: Instant) {
    let Style { effect, color } = style;
    let field = Field::all(picture);
    let size = (field.width(), field.height());
    // Sizes are for a key of 120 pixels.
    let scale = size.0.min(size.1) / 120.;
    let middle = (size.0 / 2., size.1 / 2.);
    let level = press.level(now);
    let edge = |picture: &mut RgbaImage, strength: f32, width: f32| {
        let level = strength * level;
        if level > 0. {
            shine(picture, field, color, |x, y| {
                let away = from_edge((x, y), size, 14. * scale).max(0.);
                level * (-away / (width * scale)).exp()
            });
        }
    };
    match effect {
        Effect::Off => {}
        Effect::Glow => {
            edge(picture, 0.95, 13.);
            edge(picture, 0.5, 3.);
        }
        Effect::Ripple => {
            edge(picture, 0.5, 5.);
            for part in press.rings(now) {
                let radius = 10. * scale + quick(part) * 80. * scale;
                let width = (5. + 7. * part) * scale;
                let level = 0.75 * (1. - part);
                shine(picture, field, color, |x, y| {
                    level * line(distance((x, y), middle) - radius, width)
                });
            }
        }
        Effect::Push => {
            let size = 1. - 0.13 * level;
            if level > 0. {
                bend(picture, field, 1. - 0.2 * level, |(x, y)| {
                    let x = middle.0 + (x - middle.0) / size;
                    let y = middle.1 + (y - middle.1) / size;
                    let is_inside = x >= 0. && y >= 0. && x < middle.0 * 2. && y < middle.1 * 2.;
                    is_inside.then_some((x, y))
                });
            }
        }
        Effect::Sparks => {
            edge(picture, 0.5, 5.);
            for part in press.rings(now) {
                let around = (0., std::f32::consts::TAU);
                burst(picture, field, (middle, 72. * scale), around, color, part);
            }
        }
    }
}

/// Over the part of the touch strip above a dial, which starts at `left`. The light of a press
/// comes from the lower edge, where the dial is.
pub fn use_dial(
    picture: &mut RgbaImage,
    (left, width): (u32, u32),
    style: Style,
    press: Option<&Press>,
    motion: Option<&Motion>,
    now: Instant,
) {
    let Style { effect, color } = style;
    let field = Field::columns(picture, left, width);
    if field.width() < 1. || effect == Effect::Off {
        return;
    }
    if effect == Effect::Push {
        return push_dial(picture, field, color, (press, motion), now);
    }
    let (middle, bottom) = (field.middle(), field.height());
    let scale = bottom / 100.;
    let half = field.width() / 2.;
    // Nothing ends at the border to the next dial with a hard line.
    let inside = |x: f32| soft((half - (x - middle).abs()) / (0.3 * half));
    if let Some(press) = press {
        let level = press.level(now);
        let strength = if effect == Effect::Glow { 0.95 } else { 0.6 };
        let high = if effect == Effect::Glow { 26. } else { 9. } * scale;
        let level = level * strength;
        if level > 0. {
            shine(picture, field, color, |x, y| {
                level * inside(x) * (-(bottom - y) / high).exp()
            });
        }
        for part in press.rings(now) {
            let from = (middle, bottom);
            if effect == Effect::Ripple {
                let radius = quick(part) * half.min(110. * scale);
                let width = (5. + 6. * part) * scale;
                let level = 0.8 * (1. - part);
                shine(picture, field, color, |x, y| {
                    level * inside(x) * line(distance((x, y), from) - radius, width)
                });
            } else if effect == Effect::Sparks {
                let up = (-2.75, 2.36);
                let reach = half.min(95. * scale);
                burst(picture, field, (from, reach), up, color, part);
            }
        }
    }
    let Some(motion) = motion else { return };
    let (level, way, position) = (motion.level(now), motion.way(), motion.position(now));
    if level <= 0. {
        return;
    }
    match effect {
        // Waves that pass by.
        Effect::Ripple => shine(picture, field, color, |x, y| {
            let high = (bottom - y) / bottom;
            let bow = way * 16. * high * high;
            let place = (x + bow - middle - position * STEP) / WAVE;
            let away = (place - place.round()) * WAVE;
            let strength = 0.12 + 0.6 * (1. - high) * (1. - high);
            level * strength * inside(x) * line(away, 5.)
        }),
        // Lights that run along the lower edge, with a tail.
        Effect::Glow => {
            // So close that one of them is always there.
            let round = field.width() * 0.6;
            let head = (position * 2. * STEP).rem_euclid(round);
            let high = 20. * scale;
            shine(picture, field, color, |x, y| {
                let behind = (way * (head - (x - middle)) + 2. * round) % round;
                let tail = (-behind / 45.).exp().max(line(round - behind, 7.));
                level * 0.95 * inside(x) * tail * (-(bottom - y) / high).exp()
            });
        }
        // Thrown to the side, one for each half step.
        Effect::Sparks => {
            let newest = (position * 2. * way).floor() as i32;
            for age in 0..14 {
                let number = newest - age;
                let age = (position * 2. * way - number as f32) / 14.;
                let throw = 0.5 + 0.5 * chance(number, 4);
                let x = middle + way * half * age * throw * 1.3;
                let up = 70. * scale * (0.4 + 0.6 * chance(number, 5));
                let y = bottom - 4. - up * 4. * age * (1. - age);
                let size = 1.6 + 1.6 * chance(number, 6);
                let level = level * (1. - age) * inside(x);
                spark(picture, field, (x, y), size, color, level);
            }
        }
        Effect::Off | Effect::Push => {}
    }
}

/// What is there moves itself: with the dial, and back when it is pressed.
fn push_dial(
    picture: &mut RgbaImage,
    field: Field,
    color: [u8; 3],
    (press, motion): (Option<&Press>, Option<&Motion>),
    now: Instant,
) {
    let level = press.map_or(0., |press| press.level(now));
    let push = motion.map_or(0., |motion| motion.push(now));
    if level <= 0. && push.abs() < 0.01 {
        return;
    }
    let (middle, height) = (field.middle(), field.height());
    let size = 1. - 0.08 * level;
    let shift = push * 16.;
    let (left, right) = (field.left as f32, field.right as f32);
    bend(picture, field, 1. - 0.15 * level, |(x, y)| {
        let x = middle + (x - middle - shift) / size;
        let y = height / 2. + (y - height / 2.) / size;
        let is_inside = x >= left && x < right && y >= 0. && y < height;
        is_inside.then_some((x, y))
    });
    // The side that it leaves lights up.
    let light = (push.abs() * 1.4).min(1.);
    shine(picture, field, color, |x, _| {
        let away = if push > 0. { x - left } else { right - x };
        light * 0.8 * (-away.max(0.) / 7.).exp()
    });
}

/// Where a finger was on the strip, or along its way.
pub fn touch(picture: &mut RgbaImage, style: Style, stroke: &Stroke, now: Instant) {
    let Style { effect, color } = style;
    let part = part_of(LIFE, stroke.at, now);
    if effect == Effect::Off || part >= 1. {
        return;
    }
    let field = Field::all(picture);
    let scale = field.height() / 100.;
    let (from, to) = (stroke.from, stroke.to);
    let length = distance(from, to);
    let point = |part: f32| {
        let (x, y) = (
            from.0 + (to.0 - from.0) * part,
            from.1 + (to.1 - from.1) * part,
        );
        (x, y)
    };
    if length < 20. {
        return tap(picture, style, from, scale, part);
    }
    // It arrives after two thirds of the time.
    let head = quick(part * 1.5);
    let level = (1. - part).powf(0.7);
    match effect {
        Effect::Off => {}
        Effect::Glow => {
            let left = from.0.min(to.0) - 60.;
            let near = Field::columns(picture, left.max(0.) as u32, length as u32 + 120);
            let slope = (to.1 - from.1) / (to.0 - from.0 + 0.01);
            shine(picture, near, color, |x, y| {
                let along = (x - from.0) / (to.0 - from.0 + 0.01);
                let away = y - (from.1 + slope.clamp(-1., 1.) * (x - from.0));
                let end = (along - head).max(-along).max(0.) * length;
                let tail = 1. - 0.7 * (head - along).clamp(0., 1.);
                level * 0.85 * tail * line(away, 15. * scale) * line(end, 12.)
            });
        }
        Effect::Ripple => {
            // Rings that start one after the other.
            for ring in 0..4 {
                let start = ring as f32 / 3.;
                let own = (part * 1.5 - start * 0.5).clamp(0., 1.);
                if own > 0. && own < 1. {
                    rings(picture, field, point(start), scale * 0.7, color, own);
                }
            }
        }
        Effect::Push => {
            let way = (to.0 - from.0).signum();
            let there = (part * std::f32::consts::PI).sin() * (1. - part);
            let shift = way * 26. * there;
            let left = (from.0.min(to.0) - 40.).max(0.);
            let near = Field::columns(picture, left as u32, length as u32 + 80);
            let half = near.width() / 2.;
            bend(picture, near, 1., |(x, y)| {
                // Nothing moves at the ends, so there is no gap.
                let inside = soft((half - (x - near.middle()).abs()) / (half * 0.6));
                Some((x - shift * inside, y))
            });
        }
        Effect::Sparks => {
            const COUNT: i32 = 18;
            for number in 0..COUNT {
                let place = number as f32 / (COUNT - 1) as f32;
                let age = (head - place) / 0.9;
                if age <= 0. {
                    continue;
                }
                let (x, y) = point(place);
                let up = (chance(number, 7) - 0.5) * 70. * scale * age;
                let size = 1.6 + 1.6 * chance(number, 8);
                spark(
                    picture,
                    field,
                    (x, y + up),
                    size,
                    color,
                    level * (1. - 0.5 * age),
                );
            }
        }
    }
}

fn tap(picture: &mut RgbaImage, style: Style, at: Point, scale: f32, part: f32) {
    let field = Field::all(picture);
    let Style { effect, color } = style;
    match effect {
        Effect::Off => {}
        Effect::Glow => {
            let size = (18. + 26. * quick(part)) * scale;
            let level = 0.9 * (1. - soft(part));
            shine(picture, field.around(at, size * 2.6), color, |x, y| {
                level * line(distance((x, y), at), size)
            });
        }
        Effect::Ripple => rings(picture, field, at, scale, color, part),
        Effect::Push => {
            let reach = 62. * scale;
            let level = 0.6 * (part * std::f32::consts::PI).sin() * (1. - part);
            bend(picture, field.around(at, reach), 1., |(x, y)| {
                let away = distance((x, y), at) / reach;
                let near = (1. - away * away).max(0.);
                let far = 1. + level * near * near;
                Some((at.0 + (x - at.0) * far, at.1 + (y - at.1) * far))
            });
        }
        Effect::Sparks => {
            let around = (0., std::f32::consts::TAU);
            burst(picture, field, (at, 70. * scale), around, color, part);
        }
    }
}

/// Two circles that grow around a point.
fn rings(picture: &mut RgbaImage, field: Field, at: Point, scale: f32, color: [u8; 3], part: f32) {
    let outer = (6. + 74. * quick(part)) * scale;
    let width = (4. + 5. * part) * scale;
    let level = 0.8 * (1. - part);
    shine(
        picture,
        field.around(at, outer + 3. * width),
        color,
        |x, y| {
            let away = distance((x, y), at);
            level * (line(away - outer, width) + 0.5 * line(away - outer * 0.55, width))
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    const ALL: [Effect; 4] = [Effect::Ripple, Effect::Glow, Effect::Push, Effect::Sparks];
    const GRAY: Rgba<u8> = Rgba([70, 70, 70, 255]);

    fn style(effect: Effect) -> Style {
        let color = [70, 200, 120];
        Style { effect, color }
    }

    fn after(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    /// Not of one color, or nobody sees that it moves.
    fn picture(width: u32, height: u32) -> RgbaImage {
        RgbaImage::from_fn(width, height, |x, _| {
            if x % 40 < 20 {
                GRAY
            } else {
                Rgba([30, 30, 30, 255])
            }
        })
    }

    /// The columns that are different.
    fn changed(old: &RgbaImage, new: &RgbaImage) -> Option<(u32, u32)> {
        let columns = (0..old.width())
            .filter(|x| (0..old.height()).any(|y| old.get_pixel(*x, y) != new.get_pixel(*x, y)));
        let columns: Vec<u32> = columns.collect();
        Some((*columns.first()?, *columns.last()?))
    }

    #[test]
    fn a_key_shows_it_at_once_while_held_and_not_after_it() {
        let start = Instant::now();
        let mut press = Press::new(start);
        let key = picture(120, 120);
        let draw = |press: &Press, effect, ms| {
            let mut new = key.clone();
            press_key(&mut new, style(effect), press, after(start, ms));
            changed(&key, &new)
        };
        for effect in ALL {
            for ms in [20, 100, 5000] {
                assert!(draw(&press, effect, ms).is_some(), "{effect:?} at {ms}");
            }
        }
        assert!(press.is_held() && !press.is_over(after(start, 5000)));
        press.release(after(start, 5000));
        assert!(!press.is_over(after(start, 5200)));
        assert!(press.is_over(after(start, 5260)));
        for effect in ALL {
            assert!(draw(&press, effect, 5100).is_some());
            assert_eq!(draw(&press, effect, 5260), None, "{effect:?}");
        }
    }

    #[test]
    fn a_short_press_is_seen_and_the_next_one_goes_on_from_there() {
        let start = Instant::now();
        let mut press = Press::new(start);
        press.release(start);
        assert!(press.level(after(start, 70)) > 0.99);
        let before = press.level(after(start, 200));
        assert!(before > 0.2 && before < 0.8);
        press.again(after(start, 200));
        assert!((press.level(after(start, 200)) - before).abs() < 0.001);
        for ms in 201..240 {
            press.again(after(start, ms));
        }
        assert_eq!(press.rings.len(), MOST_RINGS);
    }

    #[test]
    fn a_turn_follows_without_piling_up() {
        let start = Instant::now();
        let mut motion = Motion::new(1, start);
        let mut last = 0.;
        // Fast: 3 steps every 10 ms.
        for ms in (10..500).step_by(10) {
            let now = after(start, ms);
            motion.turn(3, now);
            let position = motion.position(now);
            assert!(position >= last, "never back");
            assert!(motion.goal - position <= MOST_BEHIND);
            last = position;
        }
        assert!(!motion.is_over(after(start, 800)) && motion.is_over(after(start, 900)));
        assert!(motion.push(after(start, 492)) > 0.9);
        assert!(motion.push(after(start, 800)) < 0.05);
        // The other way.
        motion.turn(-1, after(start, 900));
        assert_eq!(motion.way(), -1.);
        assert!(motion.level(after(start, 900)) < 0.01);
        motion.turn(i32::MIN, after(start, 901));
    }

    #[test]
    fn a_dial_changes_only_its_own_part() {
        let start = Instant::now();
        let strip = picture(800, 100);
        for effect in ALL {
            for ms in [10, 60, 150, 300] {
                let now = after(start, ms);
                let (press, motion) = (Press::new(start), Motion::new(-3, start));
                let mut new = strip.clone();
                let dial = (Some(&press), Some(&motion));
                use_dial(&mut new, (200, 200), style(effect), dial.0, dial.1, now);
                let (first, last) = changed(&strip, &new).unwrap();
                assert!(first >= 200 && last < 400, "{effect:?}: {first} to {last}");
            }
        }
    }

    #[test]
    fn waves_run_with_the_dial() {
        let start = Instant::now();
        let brightest = |steps, ms| {
            let mut strip = RgbaImage::from_pixel(200, 100, Rgba([0, 0, 0, 255]));
            let motion = Motion::new(steps, start);
            let ripple = style(Effect::Ripple);
            use_dial(
                &mut strip,
                (0, 200),
                ripple,
                None,
                Some(&motion),
                after(start, ms),
            );
            // Around the middle, less than a wave to both sides.
            (80..120)
                .max_by_key(|x| strip.get_pixel(*x, 98)[1])
                .unwrap()
        };
        assert!(brightest(1, 90) > brightest(1, 40));
        assert!(brightest(-1, 90) < brightest(-1, 40));
    }

    #[test]
    fn text_can_be_read_through_it() {
        let start = Instant::now();
        for effect in [Effect::Ripple, Effect::Glow, Effect::Sparks] {
            let mut key = RgbaImage::from_pixel(120, 120, Rgba([255; 4]));
            let press = Press::new(start);
            press_key(&mut key, style(effect), &press, after(start, 80));
            assert!(key.pixels().all(|pixel| *pixel == Rgba([255; 4])));
        }
    }

    #[test]
    fn a_touch_works_everywhere() {
        let start = Instant::now();
        for (width, height) in [(800, 100), (248, 58), (1, 1), (0, 0)] {
            for effect in ALL {
                for (from, to) in [
                    ((0, 0), (0, 0)),
                    ((400, 50), (400, 50)),
                    ((799, 99), (0, 0)),
                    ((100, 50), (600, 50)),
                    ((50, 0), (50, 99)),
                    ((u32::MAX, u32::MAX), (0, u32::MAX)),
                ] {
                    let mut strip = picture(width, height);
                    let stroke = Stroke::new(from, to, start);
                    for ms in [0, 30, 200, 399] {
                        touch(&mut strip, style(effect), &stroke, after(start, ms));
                    }
                    let mut strip = picture(width, height);
                    let whole = strip.clone();
                    touch(&mut strip, style(effect), &stroke, after(start, 400));
                    assert_eq!(strip, whole);
                }
                let mut key = picture(width, height);
                press_key(
                    &mut key,
                    style(effect),
                    &Press::new(start),
                    after(start, 50),
                );
            }
        }
    }
}
