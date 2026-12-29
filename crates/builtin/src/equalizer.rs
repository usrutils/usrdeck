// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Draws the bars of the sound, for the widget and for the background of others.

use std::time::Instant;

use serde_json::Value;
use usrdeck_core::action::Field;
use usrdeck_core::draw::Area;

use crate::fields;
use crate::pen::{ACCENT, Pen, area, faded};
use crate::player::tones::{Glide, Tones};
use crate::spectrum::{BANDS, Bands};
use crate::worker::{number, text};

/// 25 pictures in a second.
pub const FRAME: std::time::Duration = std::time::Duration::from_millis(40);

/// Text over bars of any color has to stay readable, also over white ones.
const BEHIND: f32 = 0.25;
const ALONE: f32 = 0.85;
/// The same for colors of a cover. None of them is as bright as white, so there can be more of it
/// and the text is as readable as over white bars.
const TONES: (f32, f32) = (0.35, 1.0);

/// A widget as wide as the whole strip. Nobody tells whether something lies over it, but it is
/// nearly always the background then.
pub fn is_behind(width: f32, height: f32) -> bool {
    width >= if height < 90.0 { 4.0 } else { 6.0 } * height
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style {
    #[default]
    Bars,
    Mirror,
    Wave,
}

/// Where the color of the bars comes from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Coat {
    /// The accent color, or that of the widget.
    #[default]
    One,
    Cover,
    Own(String),
}

/// One color, or many from left to right.
#[derive(Clone, Copy)]
enum Ink<'a> {
    One(&'a str),
    Many(&'a Tones),
}

impl Ink<'_> {
    fn at(self, place: f32, strength: f32) -> String {
        match self {
            Self::One(color) => faded(color, strength),
            Self::Many(tones) => faded(&tones.at(place), strength),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Paint {
    pub style: Style,
    coat: Coat,
    /// From 0 to 1, how much of the color there is. None: what suits the place.
    strength: Option<f32>,
    /// From 0 to 1, for bars that come or go.
    part: f32,
}

pub fn fields() -> [Field; 2] {
    let styles = [
        ("bars", "Bars"),
        ("mirror", "Mirrored bars"),
        ("wave", "Wave"),
    ];
    let strength = fields::number("eq_strength", "Strength", 0, (0, 100, 5));
    [
        fields::choice("eq_style", "Shape of the visualizer", &styles),
        fields::note(
            strength,
            "In percent. 0 chooses it: weak behind something else, strong as a widget of its own",
        ),
    ]
}

/// `one` is the first choice, which is what the bars did before there were others. The color of
/// the user is asked for where the widget has none already.
pub fn color_fields(one: (&str, &str), has_own: bool) -> impl Iterator<Item = Field> {
    let mut options = vec![one, ("cover", "From the cover")];
    if has_own {
        options.push(("own", "Own color"));
    }
    let choice = fields::choice("eq_color", "Color of the visualizer", &options);
    let own = fields::color("eq_own", "Own color", "");
    let own = fields::only(
        fields::note(own, "Empty for the accent color"),
        "eq_color",
        "own",
    );
    [
        Some(fields::note(
            if has_own {
                fields::first(choice, "cover")
            } else {
                choice
            },
            "Up to three colors of the cover, light enough to see. They change with the song",
        )),
        has_own.then_some(own),
    ]
    .into_iter()
    .flatten()
}

impl Paint {
    pub fn new(settings: &Value) -> Self {
        Self {
            style: match text(settings, "eq_style", "bars") {
                "mirror" => Style::Mirror,
                "wave" => Style::Wave,
                _ => Style::Bars,
            },
            coat: match text(settings, "eq_color", "") {
                "cover" => Coat::Cover,
                "own" => match text(settings, "eq_own", "").trim() {
                    "" => Coat::Own(ACCENT.into()),
                    color => Coat::Own(color.into()),
                },
                _ => Coat::One,
            },
            strength: match number(settings, "eq_strength", 0.0) {
                0.0 => None,
                strength => Some((strength / 100.0).clamp(0.05, 1.0) as f32),
            },
            part: 1.0,
        }
    }

    pub fn wants_cover(&self) -> bool {
        self.coat == Coat::Cover
    }

    /// Bars that come or go, from 0 to 1.
    pub fn weaker(self, part: f32) -> Self {
        let part = self.part * part.clamp(0.0, 1.0);
        Self { part, ..self }
    }

    fn strength(&self, ink: Ink, behind: bool) -> f32 {
        let (under, alone) = match ink {
            Ink::One(_) => (BEHIND, ALONE),
            Ink::Many(_) => TONES,
        };
        let usual = if behind { under } else { alone };
        self.strength.unwrap_or(usual) * self.part
    }

    /// In the color that was chosen. While the cover changes, the old bars are under the new ones,
    /// each as strong as it takes for both together to be as strong as always.
    pub fn draw_with(
        &self,
        pen: &mut Pen,
        at: Area,
        bands: &Bands,
        glide: &Glide,
        behind: bool,
        now: Instant,
    ) {
        let one = match &self.coat {
            Coat::Own(color) => color.clone(),
            _ => pen.dress.tone(ACCENT),
        };
        if self.coat != Coat::Cover {
            let ink = Ink::One(&one);
            self.layer(pen, at, bands, ink, self.strength(ink, behind));
            return;
        }
        let ink = glide.tones().map_or(Ink::One(&one), Ink::Many);
        let mut strength = self.strength(ink, behind);
        if let Some((old, seen)) = glide.leaving(now) {
            strength *= seen;
            let old = old.map_or(Ink::One(&one), Ink::Many);
            let under = self.strength(old, behind) * (1.0 - seen) / (1.0 - strength).max(0.001);
            self.layer(pen, at, bands, old, under);
            pen.wake(FRAME);
        }
        self.layer(pen, at, bands, ink, strength);
    }

    /// In one color.
    #[cfg(test)]
    pub fn draw(&self, pen: &mut Pen, at: Area, bands: &Bands, color: &str, behind: bool) {
        let ink = Ink::One(color);
        self.layer(pen, at, bands, ink, self.strength(ink, behind));
    }

    /// Low bars stay when it is quiet, so there is always something to see.
    fn layer(&self, pen: &mut Pen, at: Area, bands: &Bands, ink: Ink, strength: f32) {
        match self.style {
            Style::Bars | Style::Mirror => {
                let count = ((at.width / 16.0).round() as usize).clamp(8, BANDS);
                let step = at.width / count as f32;
                let gap = (step * 0.28).round().max(1.0);
                for number in 0..count {
                    let (x, end) = (step * number as f32, step * (number + 1) as f32);
                    let (x, end) = ((x + gap / 2.0).round(), (end - gap / 2.0).round());
                    let height = (among(bands, number, count) * at.height).max(3.0);
                    let y = match self.style {
                        Style::Mirror => (at.height - height) / 2.0,
                        _ => at.height - height,
                    };
                    let color = ink.at((number as f32 + 0.5) / count as f32, strength);
                    pen.fill(area(at.x + x, at.y + y, end - x, height), &color, 2.0);
                }
            }
            Style::Wave => {
                // Thin columns without a gap, so it looks like one shape.
                let step = (at.width / 400.0).ceil().max(2.0);
                let count = (at.width / step).ceil() as usize;
                for number in 0..count {
                    let x = step * number as f32;
                    let place = (x + step / 2.0) / at.width * (BANDS - 1) as f32;
                    let height = (smooth(bands, place) * at.height * 0.92).max(3.0);
                    let width = step.min(at.width - x);
                    let place = area(at.x + x, at.y + at.height - height, width, height);
                    let color = ink.at((x + step / 2.0) / at.width, strength);
                    pen.fill(place, &color, 0.0);
                }
            }
        }
    }
}

/// The highest band of those that this bar stands for.
fn among(bands: &Bands, number: usize, count: usize) -> f32 {
    let (from, to) = (number * BANDS / count, (number + 1) * BANDS / count);
    bands[from..to].iter().copied().fold(0.0, f32::max)
}

/// Between the bands, without corners.
fn smooth(bands: &Bands, place: f32) -> f32 {
    let near = |at: i32| {
        let of = |at: i32| bands[at.clamp(0, BANDS as i32 - 1) as usize];
        (of(at - 1) + 2.0 * of(at) + of(at + 1)) / 4.0
    };
    let at = place.floor();
    let part = place - at;
    let part = part * part * (3.0 - 2.0 * part);
    near(at as i32) * (1.0 - part) + near(at as i32 + 1) * part
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pen::ACCENT;
    use crate::pen::tests::{check, save};
    use crate::spectrum::tests::music;
    use serde_json::json;

    #[test]
    fn every_style_fits_everywhere() {
        let music = music().bands;
        for style in ["bars", "mirror", "wave"] {
            let paint = Paint::new(&json!({"eq_style": style, "eq_strength": 100}));
            for (width, height) in [(120, 120), (100, 100), (200, 100), (400, 100), (800, 100)] {
                for (name, bands) in [
                    ("music", music),
                    ("quiet", [0.0; BANDS]),
                    ("full", [1.0; BANDS]),
                ] {
                    let mut pen = Pen::new(width, height);
                    let at = area(0.0, 0.0, pen.width, pen.height);
                    paint.draw(&mut pen, at, &bands, ACCENT, false);
                    let drawing = pen.finish();
                    check(&drawing, width, height);
                    assert!(drawing.shapes.len() <= 400);
                    save(&drawing, &format!("eq-{style}-{name}"), width, height);
                }
            }
        }
    }

    #[test]
    fn it_is_weak_only_behind_something() {
        assert!(is_behind(800.0, 100.0) && is_behind(248.0, 58.0));
        assert!(!is_behind(400.0, 100.0) && !is_behind(120.0, 120.0) && !is_behind(124.0, 58.0));
        let color = |settings: Value, behind| {
            let mut pen = Pen::new(200, 100);
            let at = area(0.0, 0.0, 200.0, 100.0);
            Paint::new(&settings).draw(&mut pen, at, &[1.0; BANDS], "#ffffff", behind);
            let text = format!("{:?}", pen.finish().shapes[0]);
            let from = text.find("#ffffff").unwrap() + 7;
            u8::from_str_radix(&text[from..from + 2], 16).unwrap()
        };
        assert!(color(json!({}), true) < 70 && color(json!({}), false) > 200);
        // What the user chose holds everywhere.
        let chosen = json!({"eq_strength": 60});
        assert_eq!(color(chosen.clone(), true), color(chosen, false));
    }
}
