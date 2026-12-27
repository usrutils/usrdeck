// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! From one picture of a widget to the next, for widgets that have several.

use std::time::Duration;

use usrdeck_core::action::Field;
use usrdeck_core::draw::{Area, Drawing, Fill, Shape};
use usrdeck_core::show::ChangeKind;

use crate::fields;

/// As long as in the slideshows of a page.
pub const TIME: Duration = Duration::from_millis(300);
/// About what the daemon draws at most.
pub const FRAME: Duration = Duration::from_millis(33);

pub fn field() -> Field {
    let options = [
        ("fade", "Fade"),
        ("none", "None"),
        ("slide-left", "Slide left"),
        ("slide-right", "Slide right"),
        ("slide-up", "Slide up"),
        ("slide-down", "Slide down"),
    ];
    fields::choice("change", "Animation", &options)
}

pub fn kind(name: &str) -> ChangeKind {
    match name {
        "none" => ChangeKind::None,
        "slide-left" => ChangeKind::SlideLeft,
        "slide-right" => ChangeKind::SlideRight,
        "slide-up" => ChangeKind::SlideUp,
        "slide-down" => ChangeKind::SlideDown,
        _ => ChangeKind::Fade,
    }
}

/// Starts fast and stops softly.
pub fn soft_end(part: f32) -> f32 {
    1.0 - (1.0 - part.clamp(0.0, 1.0)).powi(3)
}

/// The picture between two of the same size. `part` is how much of the time is over, and `back`
/// turns the direction around.
pub fn between(
    old: Drawing,
    new: Drawing,
    kind: ChangeKind,
    back: bool,
    part: f32,
    (width, height): (f32, f32),
) -> Drawing {
    if part >= 1.0 || kind == ChangeKind::None {
        return new;
    }
    let done = soft_end(part);
    let fill = match (old.fill, new.fill) {
        (Some(old), Some(new)) => Some(Fill {
            part: old.part + (new.part - old.part) * done,
            ..new
        }),
        (_, new) => new,
    };
    let (mut leaves, mut comes) = (old.shapes, new.shapes);
    let way = match kind {
        ChangeKind::SlideLeft => Some((-width, 0.0)),
        ChangeKind::SlideRight => Some((width, 0.0)),
        ChangeKind::SlideUp => Some((0.0, -height)),
        ChangeKind::SlideDown => Some((0.0, height)),
        _ => None,
    };
    let shapes = if let Some((x, y)) = way {
        let turn = if back { -1.0 } else { 1.0 };
        let (x, y) = (x * turn, y * turn);
        for shape in &mut leaves {
            shift(shape, x * done, y * done);
        }
        for shape in &mut comes {
            shift(shape, x * (done - 1.0), y * (done - 1.0));
        }
        leaves.append(&mut comes);
        leaves
    } else if part < 0.5 {
        // One after the other, because two texts over each other cannot be read.
        for shape in &mut leaves {
            fade(shape, 1.0 - part * 2.0);
        }
        leaves
    } else {
        for shape in &mut comes {
            fade(shape, part * 2.0 - 1.0);
        }
        comes
    };
    Drawing {
        fill,
        shapes,
        ..new
    }
}

fn area(shape: &mut Shape) -> &mut Area {
    match shape {
        Shape::Box { area, .. }
        | Shape::Text { area, .. }
        | Shape::MovingText { area, .. }
        | Shape::Icon { area, .. }
        | Shape::Image { area, .. }
        | Shape::Bar { area, .. }
        | Shape::Pie { area, .. }
        | Shape::Group { area, .. }
        | Shape::Ring { area, .. } => area,
    }
}

pub fn shift(shape: &mut Shape, x: f32, y: f32) {
    let area = area(shape);
    area.x += x;
    area.y += y;
    if let Shape::Group { shapes, middle, .. } = shape {
        *middle += y;
        for shape in shapes {
            shift(shape, x, y);
        }
    }
}

/// `part` of a color that may be transparent already.
fn thin(color: &mut String, part: f32) {
    let start = if color.starts_with('#') { 7 } else { 6 };
    let alpha = color.get(start..).filter(|alpha| !alpha.is_empty());
    let alpha = alpha.and_then(|alpha| u8::from_str_radix(alpha, 16).ok());
    let alpha = f32::from(alpha.unwrap_or(255)) * part.clamp(0.0, 1.0);
    color.truncate(start);
    color.push_str(&format!("{:02x}", alpha.round() as u8));
}

pub fn fade(shape: &mut Shape, part: f32) {
    match shape {
        Shape::Box { color, .. }
        | Shape::Text { color, .. }
        | Shape::MovingText { color, .. }
        | Shape::Icon { color, .. } => thin(color, part),
        Shape::Bar { color, track, .. }
        | Shape::Pie { color, track, .. }
        | Shape::Ring { color, track, .. } => {
            thin(color, part);
            thin(track, part);
        }
        Shape::Image { opacity, .. } => *opacity *= part,
        Shape::Group { shapes, .. } => shapes.iter_mut().for_each(|shape| fade(shape, part)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pen::{Pen, area, size};

    fn picture(text: &str) -> Drawing {
        let mut pen = Pen::new(100, 100);
        pen.text(
            area(10.0, 10.0, 80.0, 20.0),
            text,
            size(15.0).color("#ffffff80"),
        );
        pen.finish()
    }

    fn at(kind: ChangeKind, back: bool, part: f32) -> Vec<(String, f32, f32, String)> {
        let new = between(
            picture("old"),
            picture("new"),
            kind,
            back,
            part,
            (100.0, 100.0),
        );
        let shapes = new.shapes.into_iter().map(|shape| match shape {
            Shape::Text {
                area, text, color, ..
            } => (text, area.x, area.y, color),
            _ => panic!("only texts"),
        });
        shapes.collect()
    }

    #[test]
    fn fading_shows_one_after_the_other() {
        let one = |text: &str, color: &str| vec![(text.to_string(), 10.0, 10.0, color.to_string())];
        assert_eq!(at(ChangeKind::Fade, false, 0.0), one("old", "#ffffff80"));
        assert_eq!(at(ChangeKind::Fade, false, 0.25), one("old", "#ffffff40"));
        assert_eq!(at(ChangeKind::Fade, false, 0.75), one("new", "#ffffff40"));
        assert_eq!(at(ChangeKind::Fade, false, 1.0), one("new", "#ffffff80"));
        assert_eq!(at(ChangeKind::None, false, 0.0), one("new", "#ffffff80"));
    }

    #[test]
    fn slides_push_each_other() {
        let places = |kind, back, part| -> Vec<(f32, f32)> {
            let shapes = at(kind, back, part).into_iter();
            shapes.map(|(_, x, y, _)| (x, y)).collect()
        };
        let left = ChangeKind::SlideLeft;
        assert_eq!(places(left, false, 0.0), [(10.0, 10.0), (110.0, 10.0)]);
        assert_eq!(places(left, true, 0.0), [(10.0, 10.0), (-90.0, 10.0)]);
        let down = places(ChangeKind::SlideDown, false, 0.5);
        assert_eq!(down, [(10.0, 97.5), (10.0, -2.5)]);
    }
}
