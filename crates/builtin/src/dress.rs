// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What the user chose about the look of a widget with a name or a level. All widgets have the
//! same settings for it, with the same words.

use serde_json::Value;
use usrdeck_core::action::Field;
use usrdeck_core::draw::{Align, Area, Fill, Shape};
use usrdeck_core::model;

use crate::fields;
use crate::pen::{
    ACCENT, MUTED, Pen, Style, TEXT, TRACK, Title, area, faded, measure, moved, size,
};
use crate::worker::{switch, text};

/// Below this nobody can read a name on the deck.
const SMALLEST: f32 = 11.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shows {
    #[default]
    Both,
    Icon,
    Text,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Long {
    #[default]
    Shorten,
    Scroll,
    Smaller,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Progress {
    #[default]
    Bar,
    Background,
    Pie,
    None,
}

#[derive(Clone, Debug, Default)]
pub struct Dress {
    pub title: Option<String>,
    /// `pack:name` or the path of a picture.
    pub icon: Option<String>,
    pub shows: Shows,
    pub long: Long,
    pub progress: Progress,
    /// None for the accent color.
    color: Option<String>,
    invert: bool,
    /// Orange and red above 100 %.
    warn: bool,
}

pub fn label_field() -> Field {
    let options = [
        ("both", "Icon and text"),
        ("icon", "Icon"),
        ("text", "Text"),
    ];
    fields::choice("label", "Name as", &options)
}

pub fn long_field() -> Field {
    let options = [
        ("shorten", "Shorten"),
        ("scroll", "Scroll"),
        ("smaller", "Smaller"),
    ];
    fields::choice("long", "Long names", &options)
}

/// For titles of songs, which are often too long.
pub fn scrolling_field() -> Field {
    let mut field = long_field();
    if let usrdeck_core::action::FieldKind::Choice { options, .. } = &mut field.kind {
        options.swap(0, 1);
        field.default = options[0].value.clone();
    }
    field
}

pub fn progress_fields() -> Vec<Field> {
    let options = [
        ("bar", "Bar"),
        ("background", "Background"),
        ("pie", "Pie"),
        ("none", "None"),
    ];
    vec![
        fields::choice("progress", "Progress", &options),
        fields::advanced(fields::note(
            fields::color("progress_color", "Progress color", ""),
            "Empty for the accent color",
        )),
        fields::advanced(fields::note(
            fields::switch("invert", "Invert text over it", false),
            "Only for progress in the background, which is brighter then",
        )),
    ]
}

pub fn warn_field() -> Field {
    let field = fields::switch("warn", "Orange and red above 100 %", true);
    fields::advanced(field)
}

impl Dress {
    pub fn new(settings: &Value, look: &model::Look) -> Self {
        let filled = |text: Option<&str>| {
            let text = text.map(str::trim).filter(|text| !text.is_empty());
            text.map(Into::into)
        };
        Self {
            title: filled(look.title.as_deref()),
            icon: filled(look.icon.as_deref()),
            shows: match text(settings, "label", "both") {
                "icon" => Shows::Icon,
                "text" => Shows::Text,
                _ => Shows::Both,
            },
            long: match text(settings, "long", "shorten") {
                "scroll" => Long::Scroll,
                "smaller" => Long::Smaller,
                _ => Long::Shorten,
            },
            progress: match text(settings, "progress", "bar") {
                "background" => Progress::Background,
                "pie" => Progress::Pie,
                "none" => Progress::None,
                _ => Progress::Bar,
            },
            color: filled(Some(text(settings, "progress_color", ""))),
            invert: switch(settings, "invert", false),
            warn: switch(settings, "warn", true),
        }
    }

    /// The color of the level, where the action would take `color`. Colors with a meaning stay.
    pub fn tone(&self, color: &str) -> String {
        let own = self.color.as_deref().filter(|_| color == ACCENT);
        own.unwrap_or(color).into()
    }

    /// For a volume above 100 %, or None when it is not or nobody wants it.
    pub fn too_loud(&self, volume: f32, most: f32) -> Option<String> {
        // 100 % may be 1.0000001.
        if !self.warn || volume < 1.005 {
            return None;
        }
        let part = ((volume - 1.0) / (most - 1.0).max(0.05)).clamp(0.0, 1.0);
        let mix = |from: f32, to: f32| (from + (to - from) * part).round() as u8;
        let (red, green, blue) = (mix(255.0, 255.0), mix(158.0, 59.0), mix(61.0, 48.0));
        Some(format!("#{red:02x}{green:02x}{blue:02x}"))
    }
}

impl Pen {
    /// The name of the widget, or what the user typed instead of it.
    pub fn name(&mut self, at: Area, name: &str, style: Style) {
        self.drawing.has_look = true;
        let name = self.dress.title.clone().unwrap_or_else(|| name.into());
        self.long_text(at, &name, style);
    }

    pub fn long_text(&mut self, at: Area, text: &str, style: Style) {
        let title = Title { text, style };
        if title.fits(at.width) || text.is_empty() {
            self.text(at, text, style);
            return;
        }
        match self.dress.long {
            Long::Shorten => self.text(at, text, style),
            Long::Scroll => {
                let (offset, next) = moved(title.round(), self.passed);
                self.wake(next);
                title.draw(self, at, offset);
            }
            Long::Smaller => self.small_text(at, text, style),
        }
    }

    /// Smaller letters, and then two lines where the area is high enough.
    pub fn small_text(&mut self, at: Area, text: &str, style: Style) {
        // A little less, because letters are measured only roughly.
        let fitting = |text: &str| at.width * 0.98 / measure(text, 1.0, style.bold).max(0.1);
        let one = fitting(text);
        let half = at.height / 2.0;
        let two = text.match_indices(' ').map(|(place, _)| {
            let (first, second) = (&text[..place], text[place..].trim());
            (fitting(first).min(fitting(second)), first, second)
        });
        let two = two.max_by(|a, b| a.0.total_cmp(&b.0));
        if one < SMALLEST
            && half >= SMALLEST
            && let Some((letters, first, second)) = two
        {
            let letters = letters.clamp(SMALLEST, style.size.min(half));
            let style = Style {
                size: letters,
                ..style
            };
            let above = area(at.x, at.y, at.width, half);
            self.text(above, first, style);
            self.text(area(at.x, at.y + half, at.width, half), second, style);
            return;
        }
        let size = one.clamp(SMALLEST, style.size);
        self.text(at, text, Style { size, ..style });
    }

    /// The icon of the widget, or the one that the user chose instead of it.
    pub fn symbol(&mut self, at: Area, icon: &str, color: &str) {
        self.drawing.has_look = true;
        match self.dress.icon.clone() {
            None => self.icon(at, icon, color),
            Some(own) if usrdeck_core::paths::is_path(&own) || own.starts_with("data:") => {
                self.image(at, own, 0.0);
            }
            Some(name) => self.drawing.shapes.push(Shape::Icon {
                area: at,
                name,
                color: color.into(),
            }),
        }
    }

    /// Fills the background up to a level.
    pub fn flood(&mut self, part: f32, color: &str) {
        let invert = self.dress.invert;
        let color = self.dress.tone(color);
        self.drawing.fill = Some(Fill {
            part: part.clamp(0.0, 1.0),
            // White letters would be hard to read on a bright color.
            color: if invert { color } else { faded(&color, 0.45) },
            invert,
        });
    }

    /// More color on a pie that is there already.
    pub fn pie_over(&mut self, at: Area, part: f32, color: &str) {
        self.drawing.shapes.push(Shape::Pie {
            area: at,
            part: part.clamp(0.0, 1.0),
            color: color.into(),
            track: "#00000000".into(),
        });
    }

    pub fn pie(&mut self, at: Area, part: f32, color: &str) {
        let color = self.dress.tone(color);
        self.drawing.shapes.push(Shape::Pie {
            area: at,
            part: part.clamp(0.0, 1.0),
            color,
            track: TRACK.into(),
        });
    }

    /// Digits with a small unit behind them, on one line.
    pub fn figure(&mut self, at: Area, value: &str, unit: &str, style: Style) {
        let digits = Style {
            align: Align::Left,
            ..style.digits()
        };
        let width = figure_width(value, "", style.size);
        let whole = figure_width(value, unit, style.size);
        let x = match style.align {
            Align::Left => at.x,
            Align::Center => at.x + (at.width - whole) / 2.0,
            Align::Right => at.x + at.width - whole,
        };
        let x = x.max(at.x);
        let end = at.x + at.width;
        let place = area(x, at.y, f32::min(width + 1.0, end - x), at.height);
        self.text(place, value, digits);
        let small = style.size * UNIT;
        // On the same line as the digits.
        let down = f32::min((style.size - small) * 0.365, (100.0 - at.height).max(0.0));
        let x = x + width + small * 0.2;
        let place = area(x, at.y + down, end - x + 1.0, at.height);
        let place = Area {
            width: place.width.min(self.width - place.x),
            height: place.height.min(self.height - place.y),
            ..place
        };
        let color = match self.drawing.fill {
            Some(_) => TEXT,
            None => MUTED,
        };
        self.text(place, unit, size(small).bold().color(color));
    }
}

/// How large a unit is beside its number.
const UNIT: f32 = 0.62;

pub fn figure_width(value: &str, unit: &str, size: f32) -> f32 {
    let digits = value.chars().count() as f32 * crate::pen::DIGIT * size;
    if unit.is_empty() {
        return digits;
    }
    digits + measure(unit, size * UNIT, true) + size * UNIT * 0.3
}

/// A name with a value between nothing and full, such as a volume.
pub struct Level<'a> {
    pub icon: &'a str,
    pub name: &'a str,
    pub value: &'a str,
    /// Small behind the value.
    pub unit: &'a str,
    pub part: f32,
    pub color: &'a str,
    /// Grey, because it is off or muted.
    pub off: bool,
    /// How loud it is now, left and right.
    pub meter: Option<(f32, f32)>,
    /// A volume and the most that it can be, for the colors above 100 %.
    pub volume: Option<(f32, f32)>,
}

impl Default for Level<'_> {
    fn default() -> Self {
        Self {
            icon: "",
            name: "",
            value: "",
            unit: "",
            part: 0.0,
            color: ACCENT,
            off: false,
            meter: None,
            volume: None,
        }
    }
}

/// The colors of a level: of the progress, the icon, the name and the value.
struct Tones {
    level: String,
    icon: &'static str,
    name: Option<&'static str>,
    value: String,
}

impl Pen {
    fn tones(&self, level: &Level) -> Tones {
        use crate::pen::{DANGER, FAINT};
        let loud = level
            .volume
            .filter(|_| !level.off)
            .and_then(|(volume, most)| self.dress.too_loud(volume, most));
        // On a background of the same color the number would be hard to read.
        let is_on_color = self.dress.progress == Progress::Background;
        Tones {
            level: match (&loud, level.off) {
                (Some(loud), _) => loud.clone(),
                (None, true) => FAINT.into(),
                (None, false) => level.color.into(),
            },
            icon: if level.off { DANGER } else { TEXT },
            name: match level.off && self.dress.shows == Shows::Text {
                // Without an icon only the name can say that it is off.
                true => Some(DANGER),
                // Grey would be hard to read there.
                false => is_on_color.then_some(TEXT),
            },
            value: loud.filter(|_| !is_on_color).unwrap_or_else(|| TEXT.into()),
        }
    }

    pub fn level(&mut self, level: &Level) {
        let tones = self.tones(level);
        if self.dress.progress == Progress::Background {
            self.flood(level.part, &tones.level);
        }
        if self.height >= 110.0 {
            self.level_on_key(level, &tones);
        } else if self.width < 150.0 {
            self.small_level(level, &tones);
        } else if self.width < 300.0 {
            self.usual_level(level, &tones);
        } else {
            self.wide_level(level, &tones);
        }
    }

    fn level_on_key(&mut self, level: &Level, tones: &Tones) {
        let (shows, progress) = (self.dress.shows, self.dress.progress);
        let has_bar = progress == Progress::Bar;
        // Without a bar everything is a little lower, so it is still in the middle.
        let down = if has_bar || level.meter.is_some() {
            0.0
        } else if shows == Shows::Text && progress != Progress::Pie {
            3.0
        } else {
            6.0
        };
        let has_pie = progress == Progress::Pie;
        let muted = tones.name.unwrap_or(MUTED);
        let value = |y, letters| (area(4.0, y + down, 112.0, letters + 6.0), letters);
        let (place, letters) = match shows {
            Shows::Both => {
                let icon = if has_pie {
                    area(14.0, 12.0 + down, 40.0, 40.0)
                } else {
                    area(38.0, 12.0 + down, 44.0, 44.0)
                };
                self.symbol(icon, level.icon, tones.icon);
                let line = area(4.0, 57.0 + down, 112.0, 22.0);
                self.name(line, level.name, size(14.0).color(muted).center());
                value(77.0, 19.0)
            }
            Shows::Icon => {
                let icon = if has_pie {
                    area(12.0, 14.0 + down, 44.0, 44.0)
                } else {
                    area(34.0, 12.0 + down, 52.0, 52.0)
                };
                self.symbol(icon, level.icon, tones.icon);
                value(70.0, 24.0)
            }
            Shows::Text => {
                let y = if has_pie { 57.0 } else { 18.0 };
                let letters = if has_pie { 14.0 } else { 17.0 };
                let line = area(4.0, y + down, 112.0, if has_pie { 20.0 } else { 34.0 });
                let color = tones.name.unwrap_or(TEXT);
                self.name(line, level.name, size(letters).bold().color(color).center());
                if has_pie {
                    value(77.0, 19.0)
                } else {
                    value(60.0, 26.0)
                }
            }
        };
        let style = size(letters).center().color(&tones.value);
        self.figure(place, level.value, level.unit, style);
        if has_pie {
            let x = if shows == Shows::Text { 36.0 } else { 62.0 };
            self.pie(area(x, 9.0 + down, 46.0, 46.0), level.part, &tones.level);
        }
        if has_bar {
            self.level_bar(area(14.0, 104.0, 92.0, 6.0), level.part, &tones.level);
        }
        if let Some(meter) = level.meter {
            self.meter(area(14.0, 112.0, 92.0, 5.0), meter);
        }
    }

    fn level_bar(&mut self, at: Area, part: f32, color: &str) {
        let color = self.dress.tone(color);
        self.bar(at, part, &color);
    }

    /// Below 150 pixels, where a name fits only instead of the icon.
    fn small_level(&mut self, level: &Level, tones: &Tones) {
        let progress = self.dress.progress;
        let edge = 8.0;
        let inner = self.width - 2.0 * edge;
        let under = if level.meter.is_some() { 0.0 } else { 9.0 };
        let has_name = self.dress.shows == Shows::Text;
        let letters = f32::min(
            17.0,
            17.0 * inner / figure_width(level.value, level.unit, 17.0),
        );
        let style = |letters| size(letters).color(&tones.value);
        if progress == Progress::Pie {
            let side = if has_name { 38.0 } else { 46.0 };
            let top = match (level.meter, has_name) {
                (Some(_), _) => 7.0,
                (None, true) => 12.0,
                (None, false) => 16.0,
            };
            let place = area((self.width - side) / 2.0, top, side, side);
            self.pie(place, level.part, &tones.level);
            let mut y = top + side + 3.0;
            if has_name {
                let line = area(edge, y, inner, 17.0);
                let color = tones.name.unwrap_or(MUTED);
                self.name(line, level.name, size(13.0).center().color(color));
                y += 17.0;
            }
            let value = area(edge, y, inner, 24.0);
            self.figure(value, level.value, level.unit, style(letters).center());
        } else {
            let has_bar = progress == Progress::Bar;
            let y = match (has_bar, level.meter) {
                (true, _) => 10.0 + under,
                (false, Some(_)) => 24.0,
                (false, None) => 35.0,
            };
            if has_name {
                let line = area(edge, y - 5.0, inner, 18.0);
                let color = tones.name.unwrap_or(MUTED);
                self.name(line, level.name, size(13.0).center().color(color));
                let value = area(edge, y + 13.0, inner, 24.0);
                self.figure(value, level.value, level.unit, style(letters).center());
            } else {
                let side = f32::min(
                    28.0,
                    inner - figure_width(level.value, level.unit, 17.0) - 4.0,
                );
                if side >= 14.0 {
                    let icon = area(edge, y + (28.0 - side) / 2.0, side, side);
                    self.symbol(icon, level.icon, tones.icon);
                }
                let value = area(edge, y, inner, 28.0);
                self.figure(value, level.value, level.unit, style(letters).right());
            }
            if has_bar {
                let bar = area(edge, 52.0 + under, inner, 10.0);
                self.level_bar(bar, level.part, &tones.level);
            }
        }
        if let Some(meter) = level.meter {
            let y = if progress == Progress::Pie {
                self.height - 5.0
            } else {
                74.0
            };
            let height = self.height - y;
            self.meter(area(edge, y, inner, height.min(11.0)), meter);
        }
    }

    /// The name has a line for itself, because most names are long.
    fn usual_level(&mut self, level: &Level, tones: &Tones) {
        let (shows, progress) = (self.dress.shows, self.dress.progress);
        let edge = 12.0;
        let inner = self.width - 2.0 * edge;
        let has_meter = level.meter.is_some();
        let has_bar = progress == Progress::Bar;
        let name_color = tones.name.unwrap_or(TEXT);
        let name = |letters: f32| size(letters).bold().color(name_color);
        let style = |letters| size(letters).color(&tones.value);
        if progress == Progress::Pie {
            let side = if has_meter { 40.0 } else { 50.0 };
            let pie = area(
                self.width - edge - side,
                if has_meter { 38.0 } else { 41.0 },
                side,
                side,
            );
            self.pie(pie, level.part, &tones.level);
            let room = inner - side - 10.0;
            if shows == Shows::Icon {
                let icon = area(edge, 9.0, 34.0, 34.0);
                self.symbol(icon, level.icon, tones.icon);
            } else {
                let left = if shows == Shows::Both { 30.0 } else { 0.0 };
                if shows == Shows::Both {
                    let icon = area(edge, 11.0, 22.0, 22.0);
                    self.symbol(icon, level.icon, tones.icon);
                }
                let line = area(edge + left, 8.0, inner - left, 28.0);
                self.name(line, level.name, name(16.0));
            }
            let line = area(edge, pie.y + (side - 34.0) / 2.0, room, 34.0);
            self.figure(line, level.value, level.unit, style(26.0));
            if let Some(meter) = level.meter {
                self.meter(area(edge, 84.0, inner, 11.0), meter);
            }
            return;
        }
        let side = 36.0;
        let left = if shows == Shows::Text {
            edge
        } else {
            edge + side + 11.0
        };
        let room = self.width - left - edge;
        let (top, block) = match (has_bar, has_meter) {
            (true, true) => (5.0, 54.0),
            (true, false) => (9.0, 58.0),
            (false, true) => (12.0, 58.0),
            (false, false) => (18.0, 64.0),
        };
        if shows != Shows::Text {
            let icon = area(edge, top + (block - side) / 2.0, side, side);
            self.symbol(icon, level.icon, tones.icon);
        }
        if shows == Shows::Icon {
            let line = area(left, top, room, block);
            self.figure(line, level.value, level.unit, style(30.0).right());
        } else {
            let line = area(left, top, room, 28.0);
            self.name(line, level.name, name(16.0));
            let line = area(left, top + 28.0, room, block - 28.0);
            let letters = if block > 60.0 { 26.0 } else { 22.0 };
            self.figure(line, level.value, level.unit, style(letters));
        }
        if has_bar {
            let (y, height) = if has_meter { (65.0, 9.0) } else { (75.0, 10.0) };
            self.level_bar(area(edge, y, inner, height), level.part, &tones.level);
        }
        if let Some(meter) = level.meter {
            self.meter(area(edge, 81.0, inner, 11.0), meter);
        }
    }

    fn wide_level(&mut self, level: &Level, tones: &Tones) {
        let (shows, progress) = (self.dress.shows, self.dress.progress);
        let edge = 14.0;
        let side = 48.0;
        let left = if shows == Shows::Text {
            edge
        } else {
            edge + side + 16.0
        };
        let has_bar = progress == Progress::Bar;
        let middle = if level.meter.is_some() && !has_bar {
            42.0
        } else {
            50.0
        };
        if shows != Shows::Text {
            let icon = area(edge, middle - side / 2.0, side, side);
            self.symbol(icon, level.icon, tones.icon);
        }
        let mut end = self.width - edge;
        if progress == Progress::Pie {
            let side = if level.meter.is_some() { 60.0 } else { 72.0 };
            end -= side;
            self.pie(
                area(end, middle - side / 2.0, side, side),
                level.part,
                &tones.level,
            );
            end -= 16.0;
        }
        let down = if level.meter.is_some() { 0.0 } else { 9.0 };
        let (y, height, letters) = if has_bar {
            (9.0 + down, 32.0, 22.0)
        } else {
            (middle - 22.0, 44.0, 28.0)
        };
        // The room of the longest value, so the name does not change with it.
        let value = figure_width(level.value, level.unit, letters);
        let value = value.max(figure_width("100%", "", letters)) + 12.0;
        let color = tones.name.unwrap_or(TEXT);
        if shows != Shows::Icon && !has_bar && end - left - value < 70.0 {
            // Next to each other there is no room for a name.
            let line = area(left, middle - 30.0, end - left, 26.0);
            self.name(line, level.name, size(16.0).bold().color(color));
            let line = area(left, middle - 4.0, end - left, 34.0);
            let style = size(26.0).color(&tones.value);
            self.figure(line, level.value, level.unit, style);
        } else {
            let line = area(left, y, end - left, height);
            let style = size(letters).right().color(&tones.value);
            self.figure(line, level.value, level.unit, style);
        }
        if shows != Shows::Icon && (has_bar || end - left - value >= 70.0) {
            let line = area(left, y, end - left - value, height);
            let letters = f32::min(letters, 24.0);
            self.name(line, level.name, size(letters).bold().color(color));
        }
        if has_bar {
            let bar = area(left, 52.0 + down, end - left, 10.0);
            self.level_bar(bar, level.part, &tones.level);
        }
        if let Some(meter) = level.meter {
            self.meter(area(left, 74.0, self.width - edge - left, 11.0), meter);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pen::tests::{check, save};
    use serde_json::json;
    use std::time::Duration;
    use usrdeck_core::draw::Drawing;

    const NAMES: [&str; 3] = [
        "G435",
        "G435 Wireless Gaming Headset",
        "Donaudampfschifffahrt",
    ];

    fn picture(settings: &Value, look: &model::Look, level: &Level, size: (u32, u32)) -> Drawing {
        let mut pen = Pen::new(size.0, size.1).dressed(Dress::new(settings, look));
        pen.passed = Duration::from_secs(4);
        pen.level(level);
        pen.finish()
    }

    #[test]
    fn every_level_fits_in_every_width() {
        for progress in ["bar", "background", "pie", "none"] {
            for label in ["both", "icon", "text"] {
                for long in ["shorten", "scroll", "smaller"] {
                    for (number, name) in NAMES.into_iter().enumerate() {
                        for meter in [None, Some((0.5, 0.95))] {
                            let settings =
                                json!({"progress": progress, "label": label, "long": long});
                            let level = Level {
                                icon: "headphones",
                                name,
                                value: "125%",
                                part: 0.7,
                                meter,
                                volume: Some((1.25, 1.5)),
                                ..Level::default()
                            };
                            for size in [
                                (120, 120),
                                (100, 100),
                                (150, 100),
                                (200, 100),
                                (299, 100),
                                (300, 100),
                                (400, 100),
                                (800, 100),
                            ] {
                                let drawing =
                                    picture(&settings, &model::Look::default(), &level, size);
                                check(&drawing, size.0, size.1);
                                let on = if meter.is_some() { "meter" } else { "plain" };
                                let file = format!("level-{progress}-{label}-{long}-{number}-{on}");
                                save(&drawing, &file, size.0, size.1);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_look_of_the_user_replaces_name_and_icon_only() {
        let look = model::Look {
            title: Some("Headset".into()),
            icon: Some("ph-bold:heart".into()),
            ..model::Look::default()
        };
        let level = Level {
            icon: "headphones",
            name: "G435",
            value: "80%",
            part: 0.8,
            off: true,
            ..Level::default()
        };
        for size in [(120, 120), (200, 100), (400, 100)] {
            let drawing = picture(&json!({}), &look, &level, size);
            assert!(drawing.has_look);
            let all = format!("{drawing:?}");
            assert!(all.contains("Headset") && all.contains("80%") && !all.contains("G435"));
            assert!(all.contains("ph-bold:heart") && !all.contains("headphones"));
            // It still says that it is muted.
            assert!(all.contains(crate::pen::DANGER));
        }
    }

    #[test]
    fn loud_volumes_go_from_orange_to_red() {
        let on = Dress::new(&json!({}), &model::Look::default());
        assert_eq!(on.too_loud(1.0, 1.5), None);
        assert_eq!(on.too_loud(1.0000001, 1.5), None);
        assert_eq!(on.too_loud(1.5, 1.5).as_deref(), Some("#ff3b30"));
        assert_eq!(on.too_loud(1.01, 1.5).as_deref(), Some("#ff9c3d"));
        let off = Dress::new(&json!({"warn": false}), &model::Look::default());
        assert_eq!(off.too_loud(1.5, 1.5), None);
    }

    #[test]
    fn small_names_take_two_lines_only_with_room() {
        let words = "G435 Wireless Gaming Headset";
        let lines = |height| {
            let dress = Dress::new(&json!({"long": "smaller"}), &model::Look::default());
            let mut pen = Pen::new(200, 100).dressed(dress);
            pen.long_text(area(0.0, 0.0, 120.0, height), words, size(16.0).bold());
            pen.finish().shapes.len()
        };
        assert_eq!((lines(28.0), lines(18.0)), (2, 1));
    }
}
