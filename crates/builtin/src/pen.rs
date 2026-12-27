// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Draws what the actions show, with the colors of usrutils.

pub use usrdeck_core::draw::ACCENT;
use usrdeck_core::draw::{Align, Area, Drawing, Shape};

use crate::widths;

pub const TEXT: &str = "#e8e8e8";
pub const MUTED: &str = "#a3a3a3";
pub const FAINT: &str = "#5c5c5c";
pub const TRACK: &str = "#343434";
pub const RAISED: &str = "#1e1e1e";
pub const YELLOW: &str = "#dcc363";
pub const DANGER: &str = "#ff7a6e";

/// The width of a digit of Hack, for a text size of 1.
pub const DIGIT: f32 = 0.602;

pub fn area(x: f32, y: f32, width: f32, height: f32) -> Area {
    Area {
        x,
        y,
        width: width.max(0.0),
        height: height.max(0.0),
    }
}

/// How a line of text looks.
#[derive(Clone, Copy)]
pub struct Style<'a> {
    size: f32,
    color: &'a str,
    bold: bool,
    mono: bool,
    align: Align,
}

pub fn size<'a>(size: f32) -> Style<'a> {
    Style {
        size,
        color: TEXT,
        bold: false,
        mono: false,
        align: Align::Left,
    }
}

impl<'a> Style<'a> {
    pub fn color(self, color: &'a str) -> Self {
        Self { color, ..self }
    }

    pub fn bold(self) -> Self {
        Self { bold: true, ..self }
    }

    /// Bold digits of the same width.
    pub fn digits(self) -> Self {
        Self {
            bold: true,
            mono: true,
            ..self
        }
    }

    pub fn center(self) -> Self {
        let align = Align::Center;
        Self { align, ..self }
    }

    pub fn right(self) -> Self {
        let align = Align::Right;
        Self { align, ..self }
    }
}

/// `#rrggbb` or the accent color, only partly there.
pub fn faded(color: &str, part: f32) -> String {
    format!(
        "{color}{:02x}",
        (part.clamp(0.0, 1.0) * 255.0).round() as u8
    )
}

/// How wide a line will be. It is close, not exact, for letters outside of the Latin ones.
pub fn measure(text: &str, size: f32, bold: bool) -> f32 {
    let widths = if bold {
        &widths::BOLD
    } else {
        &widths::REGULAR
    };
    let letter = |letter: char| match letter as usize {
        code @ 0x20..0x180 => f32::from(widths[code - 0x20]) / 200.0,
        0x300..0x370 | 0x200b..0x2010 | 0xfe00..0xfe10 => 0.0,
        0x1100..0x1200 | 0x2e80.. => 1.0,
        _ => 0.68,
    };
    text.chars().map(letter).sum::<f32>() * size
}

pub struct Pen {
    pub width: f32,
    pub height: f32,
    drawing: Drawing,
}

impl Pen {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width: width as f32,
            height: height as f32,
            drawing: Drawing::default(),
        }
    }

    pub fn finish(self) -> Drawing {
        self.drawing
    }

    pub fn fill(&mut self, area: Area, color: &str, radius: f32) {
        self.drawing.shapes.push(Shape::Box {
            area,
            color: color.into(),
            radius,
        });
    }

    pub fn text(&mut self, area: Area, text: impl Into<String>, style: Style) {
        let text = text.into();
        if text.is_empty() || area.width <= 0.0 {
            return;
        }
        self.drawing.shapes.push(Shape::Text {
            area,
            text,
            size: style.size,
            color: style.color.into(),
            bold: style.bold,
            mono: style.mono,
            align: style.align,
        });
    }

    pub fn moving(&mut self, area: Area, text: String, style: Style, offset: f32) {
        self.drawing.shapes.push(Shape::MovingText {
            area,
            text,
            size: style.size,
            color: style.color.into(),
            bold: style.bold,
            offset,
        });
    }

    pub fn icon(&mut self, area: Area, name: &str, color: &str) {
        self.drawing.shapes.push(Shape::Icon {
            area,
            name: format!("ph-bold:{name}"),
            color: color.into(),
        });
    }

    pub fn image(&mut self, area: Area, source: String, radius: f32) {
        self.fading_image(area, source, radius, 1.0);
    }

    pub fn fading_image(&mut self, area: Area, source: String, radius: f32, opacity: f32) {
        self.drawing.shapes.push(Shape::Image {
            area,
            source,
            radius,
            opacity,
        });
    }

    pub fn bar(&mut self, area: Area, part: f32, color: &str) {
        self.drawing.shapes.push(Shape::Bar {
            area,
            part: rounded(part),
            color: color.into(),
            track: TRACK.into(),
        });
    }

    pub fn ring(&mut self, area: Area, part: f32, width: f32, color: &str) {
        self.drawing.shapes.push(Shape::Ring {
            area,
            part: rounded(part),
            width,
            color: color.into(),
            track: TRACK.into(),
        });
    }

    /// An icon in the middle, for things that one presses. With a name under it if there is one.
    pub fn button(&mut self, icon: &str, color: &str, name: &str) {
        let side = if name.is_empty() { 56.0 } else { 48.0 };
        let side = f32::min(side, self.width - 24.0);
        let room = if name.is_empty() { 0.0 } else { 24.0 };
        let y = (self.height - side - room) / 2.0;
        self.icon(area((self.width - side) / 2.0, y, side, side), icon, color);
        let line = area(4.0, y + side + 4.0, self.width - 8.0, 20.0);
        self.text(line, name, size(15.0).center());
    }
}

/// Steps of 1/500, so a change that nobody sees does not become a new picture.
fn rounded(part: f32) -> f32 {
    if part.is_finite() {
        (part.clamp(0.0, 1.0) * 500.0).round() / 500.0
    } else {
        0.0
    }
}

/// A name with a value between nothing and full, such as a volume.
pub struct Level<'a> {
    pub icon: &'a str,
    pub name: &'a str,
    pub value: &'a str,
    pub part: f32,
    /// Grey, because it is off or muted.
    pub off: bool,
    /// How loud it is now, left and right.
    pub meter: Option<(f32, f32)>,
}

impl Pen {
    pub fn level(&mut self, level: &Level) {
        let color = if level.off { FAINT } else { ACCENT };
        let icon = if level.off { DANGER } else { TEXT };
        if self.height >= 110.0 {
            self.icon(area(38.0, 12.0, 44.0, 44.0), level.icon, icon);
            self.text(
                area(4.0, 58.0, 112.0, 20.0),
                level.name,
                size(14.0).color(MUTED).center(),
            );
            self.text(
                area(4.0, 76.0, 112.0, 24.0),
                level.value,
                size(19.0).digits().center(),
            );
            self.bar(area(14.0, 104.0, 92.0, 6.0), level.part, color);
            if let Some(meter) = level.meter {
                self.meter(area(14.0, 112.0, 92.0, 5.0), meter);
            }
            return;
        }
        // From 100 pixels, where only the icon and the value fit next to each other, up to 800.
        let wide = self.width >= 300.0;
        let edge = if self.width < 150.0 { 8.0 } else { 14.0 };
        let side = if wide { 48.0 } else { 28.0 };
        let letters = if wide { 22.0 } else { 17.0 };
        let inner = self.width - 2.0 * edge;
        let value = measure("100%", letters, true) + 8.0;
        // Without a meter everything is a little lower, so it is still in the middle.
        let down = if level.meter.is_some() { 0.0 } else { 9.0 };
        let (left, top) = if wide {
            (edge + side + 16.0, 12.0 + down)
        } else {
            (edge, 12.0 + down)
        };
        self.icon(
            area(edge, if wide { 26.0 } else { top }, side, side),
            level.icon,
            icon,
        );
        let line = area(left, top, self.width - left - edge, 28.0);
        self.text(line, level.value, size(letters).digits().right());
        let start = if wide { left } else { edge + side + 8.0 };
        let room = self.width - edge - value - start;
        if room >= 40.0 {
            self.text(
                area(start, top, room, 28.0),
                level.name,
                size(letters).bold(),
            );
        }
        let (left, inner) = if wide {
            (left, self.width - left - edge)
        } else {
            (edge, inner)
        };
        self.bar(area(left, 52.0 + down, inner, 10.0), level.part, color);
        if let Some(meter) = level.meter {
            self.meter(area(left, 74.0, inner, 11.0), meter);
        }
    }

    /// Two thin lines, green, then yellow and red near the top.
    fn meter(&mut self, at: Area, (left, right): (f32, f32)) {
        let height = (at.height / 2.0 - 0.5).floor();
        for (line, part) in [left, right].into_iter().enumerate() {
            let y = at.y + line as f32 * (at.height - height);
            // -6 dB and -1 dB, on a scale that starts at -60 dB.
            let color = match part {
                part if part > 0.983 => DANGER,
                part if part > 0.9 => YELLOW,
                _ => ACCENT,
            };
            self.bar(area(at.x, y, at.width, height), part, color);
        }
    }
}

/// `text` for one line of the area, moved by `step` if it does not fit. The text comes in again
/// from the right after a gap. `step` is in pixels and never ends.
pub struct Title<'a> {
    pub text: &'a str,
    pub style: Style<'a>,
}

const GAP: &str = "     ";

impl Title<'_> {
    pub fn fits(&self, width: f32) -> bool {
        measure(self.text, self.style.size, self.style.bold) <= width
    }

    /// How far the text moves until it looks as in the beginning.
    pub fn round(&self) -> f32 {
        measure(self.text, self.style.size, self.style.bold)
            + measure(GAP, self.style.size, self.style.bold)
    }

    pub fn draw(&self, pen: &mut Pen, area: Area, step: f32) {
        if self.fits(area.width) || step <= 0.0 {
            pen.text(area, self.text, self.style);
            return;
        }
        let text = format!("{0}{GAP}{0}", self.text);
        pen.moving(area, text, self.style, step % self.round());
    }
}

/// `4:05`, or `1:02:09` from an hour on.
pub fn duration(seconds: u64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;

    /// Everything stays inside, and there is something to see.
    pub fn check(drawing: &Drawing, width: u32, height: u32) {
        assert!(!drawing.shapes.is_empty());
        for shape in &drawing.shapes {
            let (Shape::Box { area, .. }
            | Shape::Text { area, .. }
            | Shape::MovingText { area, .. }
            | Shape::Icon { area, .. }
            | Shape::Image { area, .. }
            | Shape::Bar { area, .. }
            | Shape::Ring { area, .. }) = shape;
            assert!(
                area.x >= 0.0
                    && area.y >= 0.0
                    && area.width > 0.0
                    && area.height > 0.0
                    && area.x + area.width <= width as f32 + 0.1
                    && area.y + area.height <= height as f32 + 0.1,
                "{shape:?} is outside of {width}x{height}"
            );
        }
        for shape in &drawing.shapes {
            if let Shape::Icon { name, .. } = shape {
                assert!(usrdeck_render::icon_svg(name).is_some(), "no icon {name}");
            }
        }
        assert_eq!(overlaps(drawing), Vec::<String>::new(), "at {width}");
        assert_eq!(fixed_green(drawing), None);
    }

    /// The accent color can be changed, so its usual green must not be in a drawing, also not in
    /// a picture that was made for it.
    fn fixed_green(drawing: &Drawing) -> Option<String> {
        let pictures = drawing.shapes.iter().filter_map(|shape| match shape {
            Shape::Image { source, .. } => source.strip_prefix("data:image/svg+xml;base64,"),
            _ => None,
        });
        let pictures = pictures.map(|picture| {
            let picture = STANDARD.decode(picture).unwrap();
            String::from_utf8(picture).unwrap()
        });
        let mut all = pictures.chain([format!("{drawing:?}")]);
        all.find(|text| text.to_lowercase().contains("3fd15f"))
    }

    /// Lines of text that are drawn over each other. Their real width counts, not their area.
    fn overlaps(drawing: &Drawing) -> Vec<String> {
        let mut lines: Vec<(Area, &str)> = Vec::new();
        let mut found = Vec::new();
        for shape in &drawing.shapes {
            let Shape::Text {
                area: place,
                text,
                size,
                bold,
                mono,
                align,
                ..
            } = shape
            else {
                continue;
            };
            let letters = if *mono {
                text.chars().count() as f32 * DIGIT * size
            } else {
                measure(text, *size, *bold)
            };
            let width = letters.min(place.width);
            let x = match align {
                Align::Left => place.x,
                Align::Center => place.x + (place.width - width) / 2.0,
                Align::Right => place.x + place.width - width,
            };
            // Letters without ascenders and descenders, the rest may touch.
            let middle = place.y + place.height / 2.0;
            let line = area(x, middle - size * 0.35, width, size * 0.7);
            for (other, words) in &lines {
                let apart = line.x + line.width <= other.x
                    || other.x + other.width <= line.x
                    || line.y + line.height <= other.y
                    || other.y + other.height <= line.y;
                if !apart {
                    found.push(format!("{text:?} is over {words:?}"));
                }
            }
            lines.push((line, text));
        }
        found
    }

    /// For looking at the pictures: with `USRDECK_PREVIEW` set to a folder they are saved there.
    pub fn save(drawing: &Drawing, name: &str, width: u32, height: u32) {
        let Some(folder) = std::env::var_os("USRDECK_PREVIEW") else {
            return;
        };
        let mut drawing = drawing.clone();
        drawing.set_accent("#3fd15f");
        let picture = usrdeck_render::Renderer::new().draw(&drawing, width, height);
        let file = format!("{name}-{width}x{height}.png");
        picture
            .save(std::path::Path::new(&folder).join(file))
            .unwrap();
    }

    #[test]
    fn the_widths_are_those_of_the_font() {
        for (bold, file) in [
            (
                false,
                &include_bytes!("../../../assets/fonts/DejaVuSans.ttf")[..],
            ),
            (
                true,
                &include_bytes!("../../../assets/fonts/DejaVuSans-Bold.ttf")[..],
            ),
        ] {
            let font = ttf_parser::Face::parse(file, 0).unwrap();
            for letter in (' '..='~').chain('ß'..='ž') {
                let glyph = font.glyph_index(letter).unwrap();
                let real = f32::from(font.glyph_hor_advance(glyph).unwrap())
                    / f32::from(font.units_per_em());
                let ours = measure(&letter.to_string(), 1.0, bold);
                assert!((real - ours).abs() < 0.004, "{letter}: {real} {ours}");
            }
        }
    }

    #[test]
    fn levels_fit_in_every_width() {
        for (width, height) in [(120, 120), (100, 100), (200, 100), (400, 100), (800, 100)] {
            let mut pen = Pen::new(width, height);
            pen.level(&Level {
                icon: "speaker-high",
                name: "A name that is much too long for this place on the strip",
                value: "100%",
                part: 1.0,
                off: false,
                meter: Some((0.5, 0.95)),
            });
            let drawing = pen.finish();
            check(&drawing, width, height);
            save(&drawing, "level", width, height);
        }
    }

    #[test]
    fn only_long_titles_move() {
        let title = |text| Title {
            text,
            style: size(20.0).bold(),
        };
        assert!(title("Short").fits(200.0));
        let long = title("A song with a name that goes on and on");
        assert!(!long.fits(200.0));
        let mut pen = Pen::new(200, 100);
        long.draw(&mut pen, area(0.0, 0.0, 200.0, 30.0), long.round() + 3.0);
        let drawing = pen.finish();
        let Shape::MovingText { offset, .. } = &drawing.shapes[0] else {
            panic!("it does not move");
        };
        assert!((offset - 3.0).abs() < 0.01);
    }

    #[test]
    fn colors_fade() {
        assert_eq!(faded("#102030", 0.5), "#10203080");
        assert_eq!(faded(ACCENT, 0.0), "accent00");
    }

    #[test]
    fn durations() {
        assert_eq!(duration(5), "0:05");
        assert_eq!(duration(3729), "1:02:09");
    }
}
