// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What lies between two drawings. Shapes that both of them have move, grow and change their
//! color, and the others fade.

use usrdeck_core::draw::{Align, Area, Drawing, Fill, Shape};

use crate::MAX_SHAPES;
use crate::canvas::Color;

/// Shapes of one kind that are compared with each other. More are partners by their order.
const MOST_COMPARED: usize = 40;
/// Two shapes further apart than this are not partners, see `distance`.
const FARTHEST: f32 = 0.8;
/// Something that fades out is gone after this part, and what comes in starts that late before
/// the end. So two texts are not in the way of each other for long.
const FADE: f32 = 0.8;

/// A drawing in its size.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub drawing: Drawing,
    pub width: u32,
    pub height: u32,
    /// Something lies behind it and shows through where the drawing has nothing.
    pub is_clear: bool,
}

/// The way from one scene to another.
#[derive(Clone, Debug)]
pub struct Morph {
    from: Scene,
    to: Scene,
    steps: Vec<Step>,
    fits: bool,
}

/// What happens to a shape, by its number in the old and the new drawing.
#[derive(Clone, Debug)]
enum Step {
    Move(usize, usize),
    /// Two groups, with the shapes in them.
    Inside(usize, usize, Vec<Step>),
    Leave(usize),
    Come(usize),
}

impl Morph {
    /// None: it does not work for these two, so fade the pictures instead.
    pub fn new(from: Scene, to: Scene) -> Option<Self> {
        let (old, new) = (&from.drawing, &to.drawing);
        let count = |shapes: &[Shape]| shapes.iter().map(count).sum::<usize>();
        if count(&old.shapes) + count(&new.shapes) > MAX_SHAPES {
            return None;
        }
        // A drawing has only one font.
        if old.font != new.font && has_text(&old.shapes) && has_text(&new.shapes) {
            return None;
        }
        let steps = plan((&old.shapes, size(&from)), (&new.shapes, size(&to)));
        let partners = steps.iter().filter(|step| step.has_partner()).count();
        let fits = partners * 4 >= old.shapes.len() + new.shapes.len();
        Some(Self {
            from,
            to,
            steps,
            fits,
        })
    }

    /// At least half of the shapes have a partner.
    pub fn fits(&self) -> bool {
        self.fits
    }

    pub fn from(&self) -> &Scene {
        &self.from
    }

    pub fn to(&self) -> &Scene {
        &self.to
    }

    /// The scene after a part of the time, from 0 to 1. It starts and ends slowly, and at 0 and 1
    /// it is exactly the old or the new one.
    pub fn at(&self, part: f32) -> Scene {
        if part >= 1. {
            return self.to.clone();
        }
        if part.is_nan() || part <= 0. {
            return self.from.clone();
        }
        let part = ease(part);
        let (from, to) = (&self.from, &self.to);
        let (old, new) = (&from.drawing, &to.drawing);
        let side = |old: u32, new: u32| mix(old as f32, new as f32, part).round() as u32;
        let (width, height) = (side(from.width, to.width), side(from.height, to.height));
        let mut shapes = Vec::with_capacity(self.steps.len() + 1);
        let is_clear = from.is_clear || to.is_clear;
        if from.is_clear != to.is_clear {
            let (ground, alpha) = if to.is_clear {
                (old, 1. - part)
            } else {
                (new, part)
            };
            let color = ground.background.as_deref().and_then(Color::parse);
            shapes.push(Shape::Box {
                area: Area {
                    x: 0.,
                    y: 0.,
                    width: width as f32,
                    height: height as f32,
                },
                color: write(faded(color.unwrap_or(Color::BLACK), alpha)),
                radius: 0.,
            });
        }
        walk(&self.steps, &old.shapes, &new.shapes, part, &mut shapes);
        let background = if is_clear || (old.background.is_none() && new.background.is_none()) {
            None
        } else {
            let color = |drawing: &Drawing| {
                let color = drawing.background.as_deref().and_then(Color::parse);
                color.unwrap_or(Color::BLACK)
            };
            Some(write(mix_colors(color(old), color(new), part)))
        };
        let font = if has_text(&old.shapes) { old } else { new };
        Scene {
            drawing: Drawing {
                background,
                fill: mix_fills(old.fill.as_ref(), new.fill.as_ref(), part),
                font: font.font.clone(),
                shapes,
                has_look: new.has_look,
            },
            width,
            height,
            is_clear,
        }
    }
}

/// Slow, fast, slow.
pub fn ease(part: f32) -> f32 {
    part * part * (3. - 2. * part)
}

impl Step {
    fn has_partner(&self) -> bool {
        matches!(self, Self::Move(..) | Self::Inside(..))
    }
}

fn size(scene: &Scene) -> (f32, f32) {
    (scene.width.max(1) as f32, scene.height.max(1) as f32)
}

fn count(shape: &Shape) -> usize {
    match shape {
        Shape::Group { shapes, .. } => 1 + shapes.len(),
        _ => 1,
    }
}

fn has_text(shapes: &[Shape]) -> bool {
    shapes.iter().any(|shape| match shape {
        Shape::Group { shapes, .. } => has_text(shapes),
        _ => kind(shape) == 1,
    })
}

/// Only shapes of the same kind can be partners.
fn kind(shape: &Shape) -> u8 {
    match shape {
        Shape::Box { .. } => 0,
        Shape::Text { .. } | Shape::MovingText { .. } => 1,
        Shape::Icon { .. } => 2,
        Shape::Image { .. } => 3,
        Shape::Bar { .. } => 4,
        Shape::Pie { .. } => 5,
        Shape::Ring { .. } => 6,
        Shape::Group { .. } => 7,
    }
}

/// What it shows, for shapes that show something of their own.
fn content(shape: &Shape) -> Option<&str> {
    match shape {
        Shape::Text { text, .. } | Shape::MovingText { text, .. } => Some(text),
        Shape::Icon { name, .. } => Some(name),
        Shape::Image { source, .. } => Some(source),
        _ => None,
    }
}

fn area(shape: &Shape) -> &Area {
    let (Shape::Box { area, .. }
    | Shape::Text { area, .. }
    | Shape::MovingText { area, .. }
    | Shape::Icon { area, .. }
    | Shape::Image { area, .. }
    | Shape::Bar { area, .. }
    | Shape::Pie { area, .. }
    | Shape::Group { area, .. }
    | Shape::Ring { area, .. }) = shape;
    area
}

/// How different the places and sizes are, as parts of the whole drawing.
fn distance(old: &Shape, new: &Shape, from: (f32, f32), to: (f32, f32)) -> f32 {
    let place = |area: &Area, size: (f32, f32)| {
        let (width, height) = (area.width / size.0, area.height / size.1);
        let (x, y) = (area.x / size.0, area.y / size.1);
        (x + width / 2., y + height / 2., width, height)
    };
    let (old, new) = (place(area(old), from), place(area(new), to));
    let way = (old.0 - new.0).abs() + (old.1 - new.1).abs();
    way + ((old.2 - new.2).abs() + (old.3 - new.3).abs()) / 2.
}

/// Finds the partners. The steps are in the order in which the shapes are drawn.
fn plan((old, from): (&[Shape], (f32, f32)), (new, to): (&[Shape], (f32, f32))) -> Vec<Step> {
    let mut partners: Vec<Option<usize>> = vec![None; old.len()];
    let mut is_taken = vec![false; new.len()];
    for with_content in [true, false] {
        for wanted in 0..=7 {
            let of_kind = |shapes: &[Shape], is_free: &dyn Fn(usize) -> bool| -> Vec<usize> {
                let shapes = shapes.iter().enumerate();
                let own = shapes.filter(|(at, shape)| {
                    kind(shape) == wanted
                        && is_free(*at)
                        && (!with_content || content(shape).is_some())
                });
                own.map(|(at, _)| at).collect()
            };
            let ours = of_kind(old, &|at| partners[at].is_none());
            let theirs = of_kind(new, &|at| !is_taken[at]);
            if ours.len().max(theirs.len()) > MOST_COMPARED {
                if !with_content {
                    for (ours, theirs) in ours.into_iter().zip(theirs) {
                        partners[ours] = Some(theirs);
                        is_taken[theirs] = true;
                    }
                }
                continue;
            }
            let mut pairs = Vec::new();
            for (first, &ours) in ours.iter().enumerate() {
                for (second, &theirs) in theirs.iter().enumerate() {
                    if with_content && content(&old[ours]) != content(&new[theirs]) {
                        continue;
                    }
                    let order = first.abs_diff(second) as f32 / MOST_COMPARED as f32;
                    let distance = distance(&old[ours], &new[theirs], from, to) + order;
                    if with_content || distance <= FARTHEST {
                        pairs.push((distance, ours, theirs));
                    }
                }
            }
            pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (_, ours, theirs) in pairs {
                if partners[ours].is_none() && !is_taken[theirs] {
                    partners[ours] = Some(theirs);
                    is_taken[theirs] = true;
                }
            }
        }
    }

    // As in the new drawing. What leaves stays on top of what it was on top of.
    let mut steps: Vec<(usize, Step)> = Vec::new();
    let mut below = 0;
    for (ours, partner) in partners.into_iter().enumerate() {
        let Some(theirs) = partner else {
            steps.push((below, Step::Leave(ours)));
            continue;
        };
        below = theirs * 2 + 2;
        let step = match (&old[ours], &new[theirs]) {
            (Shape::Group { shapes: old, .. }, Shape::Group { shapes: new, .. }) => {
                Step::Inside(ours, theirs, plan((old, from), (new, to)))
            }
            _ => Step::Move(ours, theirs),
        };
        steps.push((theirs * 2 + 1, step));
    }
    let new = is_taken.iter().enumerate().filter(|(_, taken)| !**taken);
    steps.extend(new.map(|(theirs, _)| (theirs * 2 + 1, Step::Come(theirs))));
    steps.sort_by_key(|(place, _)| *place);
    steps.into_iter().map(|(_, step)| step).collect()
}

fn walk(steps: &[Step], old: &[Shape], new: &[Shape], part: f32, shapes: &mut Vec<Shape>) {
    for step in steps {
        match step {
            Step::Leave(ours) => shapes.push(fade(&old[*ours], leaving(part))),
            Step::Come(theirs) => shapes.push(fade(&new[*theirs], coming(part))),
            Step::Move(ours, theirs) => between(&old[*ours], &new[*theirs], part, shapes),
            Step::Inside(ours, theirs, steps) => {
                if let (
                    Shape::Group {
                        area: from,
                        shapes: old,
                        stretch: old_stretch,
                        middle: old_middle,
                    },
                    Shape::Group {
                        area: to,
                        shapes: new,
                        stretch: new_stretch,
                        middle: new_middle,
                    },
                ) = (&old[*ours], &new[*theirs])
                {
                    let mut inside = Vec::with_capacity(steps.len());
                    walk(steps, old, new, part, &mut inside);
                    shapes.push(Shape::Group {
                        area: mix_areas(from, to, part),
                        shapes: inside,
                        stretch: mix(*old_stretch, *new_stretch, part),
                        middle: mix(*old_middle, *new_middle, part),
                    });
                }
            }
        }
    }
}

fn leaving(part: f32) -> f32 {
    (1. - part / FADE).max(0.)
}

fn coming(part: f32) -> f32 {
    ((part - 1. + FADE) / FADE).max(0.)
}

fn between(old: &Shape, new: &Shape, part: f32, shapes: &mut Vec<Shape>) {
    if old == new {
        shapes.push(old.clone());
        return;
    }
    let place = mix_areas(area(old), area(new), part);
    let color = |old: &str, new: &str| mix_names(old, new, part);
    let one = match (old, new) {
        (
            Shape::Box {
                color: old,
                radius: from,
                ..
            },
            Shape::Box {
                color: new,
                radius: to,
                ..
            },
        ) => Shape::Box {
            area: place,
            color: color(old, new),
            radius: mix(*from, *to, part),
        },
        (Shape::Text { .. }, Shape::Text { .. }) => match same_text(old, new, part) {
            Some(text) => text,
            None => return cross(old, new, place, part, shapes),
        },
        (
            Shape::MovingText {
                text: old,
                size: from,
                color: from_color,
                bold,
                offset: from_offset,
                ..
            },
            Shape::MovingText {
                text: new,
                size: to,
                color: to_color,
                bold: new_bold,
                offset: to_offset,
                ..
            },
        ) if old == new && bold == new_bold => Shape::MovingText {
            area: place,
            text: old.clone(),
            size: mix(*from, *to, part),
            color: color(from_color, to_color),
            bold: *bold,
            offset: mix(*from_offset, *to_offset, part),
        },
        (
            Shape::Icon {
                name: old,
                color: from,
                ..
            },
            Shape::Icon {
                name: new,
                color: to,
                ..
            },
        ) if old == new => Shape::Icon {
            area: place,
            name: old.clone(),
            color: color(from, to),
        },
        (
            Shape::Image {
                source: old,
                radius: from,
                opacity: from_opacity,
                ..
            },
            Shape::Image {
                source: new,
                radius: to,
                opacity: to_opacity,
                ..
            },
        ) if old == new => Shape::Image {
            area: place,
            source: old.clone(),
            radius: mix(*from, *to, part),
            opacity: mix(*from_opacity, *to_opacity, part),
        },
        (
            Shape::Bar {
                part: from,
                color: from_color,
                track: from_track,
                ..
            },
            Shape::Bar {
                part: to,
                color: to_color,
                track: to_track,
                ..
            },
        ) => Shape::Bar {
            area: place,
            part: mix(*from, *to, part),
            color: color(from_color, to_color),
            track: color(from_track, to_track),
        },
        (
            Shape::Pie {
                part: from,
                color: from_color,
                track: from_track,
                ..
            },
            Shape::Pie {
                part: to,
                color: to_color,
                track: to_track,
                ..
            },
        ) => Shape::Pie {
            area: place,
            part: mix(*from, *to, part),
            color: color(from_color, to_color),
            track: color(from_track, to_track),
        },
        (
            Shape::Ring {
                part: from,
                width: from_width,
                color: from_color,
                track: from_track,
                ..
            },
            Shape::Ring {
                part: to,
                width: to_width,
                color: to_color,
                track: to_track,
                ..
            },
        ) => Shape::Ring {
            area: place,
            part: mix(*from, *to, part),
            width: mix(*from_width, *to_width, part),
            color: color(from_color, to_color),
            track: color(from_track, to_track),
        },
        _ => return cross(old, new, place, part, shapes),
    };
    shapes.push(one);
}

/// One text that moves, or a number that counts. None: the texts are different.
fn same_text(old: &Shape, new: &Shape, part: f32) -> Option<Shape> {
    let (
        Shape::Text {
            area: from,
            text: old,
            size: from_size,
            color: from_color,
            bold,
            mono,
            align,
        },
        Shape::Text {
            area: to,
            text: new,
            size: to_size,
            color: to_color,
            bold: new_bold,
            mono: new_mono,
            align: new_align,
        },
    ) = (old, new)
    else {
        return None;
    };
    if (bold, mono) != (new_bold, new_mono) {
        return None;
    }
    let text = if old == new {
        old.clone()
    } else {
        counted(old, new, part)?
    };
    let (area, align) = if align == new_align {
        (mix_areas(from, to, part), *align)
    } else {
        // Both start where the text really is, and the area is around its middle.
        let around = |area: &Area, text: &str, size: f32, align: Align| {
            let free = area.width - crate::text_width(text, size, *bold, *mono).min(area.width);
            let shift = match align {
                Align::Left => -free / 2.,
                Align::Center => 0.,
                Align::Right => free / 2.,
            };
            Area {
                x: area.x + shift,
                ..*area
            }
        };
        let from = around(from, old, *from_size, *align);
        let to = around(to, new, *to_size, *new_align);
        (mix_areas(&from, &to, part), Align::Center)
    };
    Some(Shape::Text {
        area,
        text,
        size: mix(*from_size, *to_size, part),
        color: mix_names(from_color, to_color, part),
        bold: *bold,
        mono: *mono,
        align,
    })
}

/// The old shape fades into the new one while both take the same way.
fn cross(old: &Shape, new: &Shape, place: Area, part: f32, shapes: &mut Vec<Shape>) {
    let (out, into) = if kind(old) == 3 {
        // The new picture lies on the old one, so nothing behind them shines through.
        (((1. - part) * 5.).min(1.), part)
    } else if content(old) == content(new) {
        // The same words in another way, which hardly show that there are two.
        (((1. - part) * 2.).min(1.), (part * 2.).min(1.))
    } else {
        (leaving(part), coming(part))
    };
    let size = |shape: &Shape| match shape {
        Shape::Text { size, .. } | Shape::MovingText { size, .. } => Some(*size),
        _ => None,
    };
    let sizes = size(old).zip(size(new));
    let size = sizes.map(|(old, new)| mix(old, new, part));
    for (source, alpha) in [(old, out), (new, into)] {
        if alpha <= 0. {
            continue;
        }
        let mut shape = fade(source, alpha);
        match &mut shape {
            Shape::Text {
                area, size: own, ..
            }
            | Shape::MovingText {
                area, size: own, ..
            } => {
                *area = place;
                *own = size.unwrap_or(*own);
            }
            Shape::Icon { area, .. } | Shape::Image { area, .. } => *area = place,
            _ => {}
        }
        if let Some(size) = size {
            widen(&mut shape, source, size);
        }
        shapes.push(shape);
    }
}

/// Makes room for a text that was whole, so that it does not get an ellipsis on its way.
fn widen(shape: &mut Shape, source: &Shape, now: f32) {
    let (
        Shape::Text { area, align, .. },
        Shape::Text {
            area: own,
            text,
            size,
            bold,
            mono,
            ..
        },
    ) = (shape, source)
    else {
        return;
    };
    let width = crate::text_width(text, *size, *bold, *mono);
    // The writer has the same tolerance.
    if width > own.width + 0.5 || *size <= 0. {
        return;
    }
    let more = width * now / *size + 1. - area.width;
    if more > 0. {
        area.width += more;
        area.x -= match align {
            Align::Left => 0.,
            Align::Center => more / 2.,
            Align::Right => more,
        };
    }
}

/// The number between two texts that differ in nothing but one number.
fn counted(old: &str, new: &str, part: f32) -> Option<String> {
    let (start, old, end) = number(old)?;
    let (new_start, new, new_end) = number(new)?;
    if (start, end) != (new_start, new_end) {
        return None;
    }
    let split = |number: &str| match number.find(['.', ',']) {
        Some(at) => (at, Some(number.as_bytes()[at])),
        None => (number.len(), None),
    };
    let ((old_whole, point), (new_whole, new_point)) = (split(old), split(new));
    let decimals = old.len() - old_whole;
    if point != new_point || decimals != new.len() - new_whole {
        return None;
    }
    // With a zero at the start it always has as many digits.
    let is_even = |number: &str, whole: usize| whole > 1 && number.starts_with('0');
    let is_padded = is_even(old, old_whole) || is_even(new, new_whole);
    if is_padded && old_whole != new_whole {
        return None;
    }
    let value = |number: &str| number.replace(',', ".").parse::<f64>().ok();
    let (from, to) = (value(old)?, value(new)?);
    let value = from + (to - from) * f64::from(part);
    let decimals = decimals.saturating_sub(1);
    let digits = if is_padded { old.len() } else { 0 };
    let mut text = format!("{value:0digits$.decimals$}");
    if point == Some(b',') {
        text = text.replace('.', ",");
    }
    Some(format!("{start}{text}{end}"))
}

/// The only number in a text, and what is around it.
fn number(text: &str) -> Option<(&str, &str, &str)> {
    let start = text.find(|letter: char| letter.is_ascii_digit())?;
    let rest = &text[start..];
    let is_part = |letter: char| letter.is_ascii_digit() || letter == '.' || letter == ',';
    let end = rest.find(|letter| !is_part(letter)).unwrap_or(rest.len());
    let own = rest[..end].trim_end_matches(['.', ',']);
    let end = &rest[own.len()..];
    // More digits are more numbers, such as in a time, and further points are a version or a date.
    let is_one = own.len() <= 12 && own.matches(['.', ',']).count() <= 1;
    (is_one && !end.contains(|letter: char| letter.is_ascii_digit()))
        .then(|| (&text[..start], own, end))
}

fn mix(from: f32, to: f32, part: f32) -> f32 {
    if from == to {
        from
    } else {
        from + (to - from) * part
    }
}

fn mix_areas(from: &Area, to: &Area, part: f32) -> Area {
    Area {
        x: mix(from.x, to.x, part),
        y: mix(from.y, to.y, part),
        width: mix(from.width, to.width, part),
        height: mix(from.height, to.height, part),
    }
}

fn mix_fills(from: Option<&Fill>, to: Option<&Fill>, part: f32) -> Option<Fill> {
    let faded = |fill: &Fill, alpha: f32| {
        let color = Color::parse(&fill.color)?;
        Some(Fill {
            color: write(faded(color, alpha)),
            ..fill.clone()
        })
    };
    match (from, to) {
        (Some(from), Some(to)) => Some(Fill {
            part: mix(from.part, to.part, part),
            color: mix_names(&from.color, &to.color, part),
            invert: if part < 0.5 { from.invert } else { to.invert },
        }),
        (Some(from), None) => faded(from, 1. - part),
        (None, Some(to)) => faded(to, part),
        (None, None) => None,
    }
}

/// With all of its colors that much less visible.
fn fade(shape: &Shape, alpha: f32) -> Shape {
    let mut shape = shape.clone();
    if let Shape::Image { opacity, .. } = &mut shape {
        *opacity *= alpha;
        return shape;
    }
    if let Shape::Group { shapes, .. } = &mut shape {
        for shape in shapes {
            *shape = fade(shape, alpha);
        }
        return shape;
    }
    // Broken colors of these are drawn in white.
    let is_readable = matches!(kind(&shape), 1 | 2);
    shape.each_color(&mut |color| {
        let own = Color::parse(color).or(is_readable.then_some(Color::WHITE));
        if let Some(own) = own {
            *color = write(faded(own, alpha));
        }
    });
    shape
}

fn faded(color: Color, alpha: f32) -> Color {
    Color {
        alpha: (f32::from(color.alpha) * alpha).round() as u8,
        ..color
    }
}

fn write(color: Color) -> String {
    let [red, green, blue] = color.rgb;
    match color.alpha {
        255 => format!("#{red:02x}{green:02x}{blue:02x}"),
        alpha => format!("#{red:02x}{green:02x}{blue:02x}{alpha:02x}"),
    }
}

/// A broken color stays, and changes in the middle.
fn mix_names(old: &str, new: &str, part: f32) -> String {
    match (Color::parse(old), Color::parse(new)) {
        (Some(from), Some(to)) if old != new => write(mix_colors(from, to, part)),
        _ if part < 0.5 => old.into(),
        _ => new.into(),
    }
}

/// Mixes lightness, colorfulness and hue in Oklch, because red and green mixed in RGB are a muddy
/// gray in the middle.
fn mix_colors(from: Color, to: Color, part: f32) -> Color {
    /// Less colorful than this, the hue says nothing.
    const GRAY: f32 = 0.02;
    let alpha = mix(from.alpha.into(), to.alpha.into(), part).round() as u8;
    if from.rgb == to.rgb || to.alpha == 0 {
        return Color { alpha, ..from };
    }
    if from.alpha == 0 {
        return Color { alpha, ..to };
    }
    let (old, new) = (to_oklch(from.rgb), to_oklch(to.rgb));
    let hue = if old[1] < GRAY {
        new[2]
    } else if new[1] < GRAY {
        old[2]
    } else {
        let turn = std::f32::consts::TAU;
        let way = (new[2] - old[2]).rem_euclid(turn);
        // The short way around.
        let way = if way > turn / 2. { way - turn } else { way };
        old[2] + way * part
    };
    let (light, mut chroma) = (mix(old[0], new[0], part), mix(old[1], new[1], part));
    // Some of these colors do not exist on a screen. A less colorful one does.
    let mut rgb = to_linear([light, chroma, hue]);
    for _ in 0..20 {
        if rgb.iter().all(|channel| (-0.001..=1.001).contains(channel)) {
            break;
        }
        chroma *= 0.9;
        rgb = to_linear([light, chroma, hue]);
    }
    let rgb = rgb.map(|channel| {
        let channel = if channel <= 0.003_130_8 {
            channel * 12.92
        } else {
            1.055 * channel.powf(1. / 2.4) - 0.055
        };
        (channel * 255.).round() as u8
    });
    Color { rgb, alpha }
}

/// The numbers are those of Björn Ottosson, <https://bottosson.github.io/posts/oklab/>.
fn to_oklch(rgb: [u8; 3]) -> [f32; 3] {
    let [red, green, blue] = rgb.map(|channel| {
        let channel = f32::from(channel) / 255.;
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    });
    let long = (0.412_221_46 * red + 0.536_332_55 * green + 0.051_445_995 * blue).cbrt();
    let medium = (0.211_903_5 * red + 0.680_699_5 * green + 0.107_396_96 * blue).cbrt();
    let short = (0.088_302_46 * red + 0.281_718_85 * green + 0.629_978_7 * blue).cbrt();
    let light = 0.210_454_26 * long + 0.793_617_8 * medium - 0.004_072_047 * short;
    let a = 1.977_998_5 * long - 2.428_592_2 * medium + 0.450_593_7 * short;
    let b = 0.025_904_037 * long + 0.782_771_77 * medium - 0.808_675_77 * short;
    [light, a.hypot(b), b.atan2(a)]
}

fn to_linear([light, chroma, hue]: [f32; 3]) -> [f32; 3] {
    let (a, b) = (chroma * hue.cos(), chroma * hue.sin());
    let long = (light + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let medium = (light - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let short = (light - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * long - 3.307_711_6 * medium + 0.230_969_94 * short,
        -1.268_438 * long + 2.609_757_4 * medium - 0.341_319_4 * short,
        -0.004_196_086 * long - 0.703_418_6 * medium + 1.707_614_7 * short,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: f32, y: f32, width: f32, height: f32) -> Area {
        Area {
            x,
            y,
            width,
            height,
        }
    }

    fn text(area: Area, text: &str, size: f32, align: Align) -> Shape {
        Shape::Text {
            area,
            text: text.into(),
            size,
            color: "#ffffff".into(),
            bold: false,
            mono: false,
            align,
        }
    }

    fn scene(shapes: Vec<Shape>) -> Scene {
        Scene {
            drawing: Drawing {
                shapes,
                ..Drawing::default()
            },
            width: 200,
            height: 100,
            is_clear: false,
        }
    }

    fn halfway(from: Vec<Shape>, to: Vec<Shape>) -> Vec<Shape> {
        let morph = Morph::new(scene(from), scene(to)).unwrap();
        morph.at(0.5).drawing.shapes
    }

    #[test]
    fn it_starts_and_ends_with_the_real_ones() {
        let from = scene(vec![text(area(0., 0., 90., 20.), "10 %", 20., Align::Left)]);
        let mut to = scene(vec![text(
            area(50., 9., 90., 20.),
            "90 %",
            30.,
            Align::Right,
        )]);
        to.width = 400;
        let morph = Morph::new(from.clone(), to.clone()).unwrap();
        assert!(morph.fits());
        assert_eq!((morph.at(0.), morph.at(1.)), (from.clone(), to.clone()));
        assert_eq!((morph.at(-1.), morph.at(7.)), (from.clone(), to));
        assert_eq!(morph.at(f32::NAN), from);
        assert_eq!(morph.at(0.5).width, 300);
        // Slowly at first.
        assert!(morph.at(0.1).width < 210);
    }

    #[test]
    fn the_same_things_find_each_other() {
        let icon = |x, name: &str| Shape::Icon {
            area: area(x, 0., 20., 20.),
            name: name.into(),
            color: "#ffffff".into(),
        };
        // They have changed places.
        let shapes = halfway(
            vec![icon(0., "ph:a"), icon(180., "ph:b")],
            vec![icon(0., "ph:b"), icon(180., "ph:a")],
        );
        assert_eq!(shapes, [icon(90., "ph:b"), icon(90., "ph:a")]);
    }

    #[test]
    fn everything_about_a_shape_changes() {
        let bar = |x, part, color: &str| Shape::Bar {
            area: area(x, 0., 100., 10.),
            part,
            color: color.into(),
            track: "#000000".into(),
        };
        let shapes = halfway(vec![bar(0., 0., "#ff0000")], vec![bar(40., 1., "#ff0000")]);
        assert_eq!(shapes, [bar(20., 0.5, "#ff0000")]);
    }

    #[test]
    fn what_has_no_partner_fades() {
        let shape = |color: &str| Shape::Box {
            area: area(0., 0., 200., 100.),
            color: color.into(),
            radius: 0.,
        };
        let morph = Morph::new(scene(Vec::new()), scene(vec![shape("#ff0000")])).unwrap();
        assert!(!morph.fits());
        assert_eq!(morph.at(0.1).drawing.shapes, [shape("#ff000000")]);
        let Shape::Box { color, .. } = &morph.at(0.7).drawing.shapes[0] else {
            panic!("no box");
        };
        assert!(color.starts_with("#ff0000") && color.len() == 9, "{color}");
    }

    #[test]
    fn other_words_take_the_same_way() {
        let shapes = halfway(
            vec![text(area(0., 0., 100., 20.), "Monday", 20., Align::Left)],
            vec![text(area(0., 40., 100., 20.), "Friday", 30., Align::Left)],
        );
        let place = area(0., 20., 100., 20.);
        assert_eq!(shapes.len(), 2);
        for shape in &shapes {
            assert!(
                matches!(shape, Shape::Text { area, size: 25., .. } if *area == place),
                "{shape:?}"
            );
        }
    }

    #[test]
    fn a_whole_text_stays_whole() {
        let width = crate::text_width("Wednesday", 20., false, false);
        let old = text(area(0., 0., width, 20.), "Wednesday", 20., Align::Center);
        let new = text(area(0., 0., 30., 20.), "Sun", 40., Align::Center);
        let morph = Morph::new(scene(vec![old]), scene(vec![new])).unwrap();
        let Shape::Text { area, size, .. } = &morph.at(0.3).drawing.shapes[0] else {
            panic!("no text");
        };
        assert!(crate::text_width("Wednesday", *size, false, false) <= area.width);
        // Its middle takes the same way as before.
        let middle = mix(width / 2., 15., ease(0.3));
        assert!((area.x + area.width / 2. - middle).abs() < 0.01);
    }

    #[test]
    fn a_text_moves_from_where_it_is() {
        let whole = area(0., 0., 200., 20.);
        let from = vec![text(whole, "Hello", 20., Align::Left)];
        let to = vec![text(whole, "Hello", 20., Align::Right)];
        let morph = Morph::new(scene(from), scene(to)).unwrap();
        let width = crate::text_width("Hello", 20., false, false);
        let left = |part| match &morph.at(part).drawing.shapes[0] {
            Shape::Text { area, .. } => area.x + (area.width - width) / 2.,
            _ => panic!("no text"),
        };
        assert!(left(0.001).abs() < 0.1, "{}", left(0.001));
        assert!((left(0.999) - (200. - width)).abs() < 0.1);
    }

    #[test]
    fn numbers_count() {
        let half = |old, new| counted(old, new, 0.5);
        assert_eq!(half("10 %", "90 %").as_deref(), Some("50 %"));
        assert_eq!(half("CPU 9", "CPU 101").as_deref(), Some("CPU 55"));
        assert_eq!(half("1.5 GB", "2.5 GB").as_deref(), Some("2.0 GB"));
        assert_eq!(half("20,5 °C", "30,5 °C").as_deref(), Some("25,5 °C"));
        assert_eq!(half("01", "09").as_deref(), Some("05"));
        assert_eq!(half("-10", "-20").as_deref(), Some("-15"));
        for (old, new) in [
            ("1.5 GB", "800 MB"),
            ("12:30", "13:30"),
            ("1.2.3", "1.2.4"),
            ("9.5", "10"),
            ("Monday", "Friday"),
            ("", "7"),
        ] {
            assert_eq!(half(old, new), None, "{old} {new}");
        }
    }

    #[test]
    fn colors_have_no_gray_middle() {
        let color = |text| Color::parse(text).unwrap();
        for (from, to) in [("#ff0000", "#00ff00"), ("#0000ff", "#ffff00")] {
            let middle = mix_colors(color(from), color(to), 0.5);
            let (low, high) = (middle.rgb.iter().min(), middle.rgb.iter().max());
            assert!(high.unwrap() - low.unwrap() > 120, "{middle:?}");
            assert_eq!(mix_colors(color(from), color(to), 0.), color(from));
            assert_eq!(mix_colors(color(from), color(to), 1.), color(to));
        }
        // From black it only gets lighter, and what cannot be seen has no color.
        let dark = mix_colors(Color::BLACK, color("#ff0000"), 0.5);
        assert!(dark.rgb[0] > 60 && dark.rgb[1] < 30, "{dark:?}");
        let clear = mix_colors(color("#00ff0000"), color("#ff0000"), 0.5);
        assert_eq!((clear.rgb, clear.alpha), ([255, 0, 0], 128));
    }

    #[test]
    fn groups_and_grounds() {
        let group = |x, own: Shape| Shape::Group {
            area: area(x, 0., 50., 50.),
            shapes: vec![own],
            stretch: 1.,
            middle: 0.,
        };
        let own = |x| text(area(x, 0., 50., 20.), "a", 20., Align::Left);
        let shapes = halfway(vec![group(0., own(0.))], vec![group(100., own(100.))]);
        assert_eq!(shapes, [group(50., own(50.))]);

        let mut from = scene(Vec::new());
        from.drawing.background = Some("#ff0000".into());
        let to = Scene {
            is_clear: true,
            ..scene(Vec::new())
        };
        let middle = Morph::new(from, to).unwrap().at(0.5);
        assert!(middle.is_clear && middle.drawing.background.is_none());
        let ground = Shape::Box {
            area: area(0., 0., 200., 100.),
            color: "#ff000080".into(),
            radius: 0.,
        };
        assert_eq!(middle.drawing.shapes, [ground]);
    }

    #[test]
    fn it_gives_up_when_it_cannot_be_right() {
        let with_font = |font: &str| {
            let whole = area(0., 0., 200., 20.);
            let mut scene = scene(vec![text(whole, "a", 20., Align::Left)]);
            scene.drawing.font = Some(font.into());
            scene
        };
        assert!(Morph::new(with_font("A"), with_font("A")).is_some());
        assert!(Morph::new(with_font("A"), with_font("B")).is_none());
        let many = vec![text(area(0., 0., 9., 9.), "a", 9., Align::Left); 300];
        assert!(Morph::new(scene(many.clone()), scene(many)).is_none());
    }

    #[test]
    fn strange_numbers_do_not_panic() {
        let strange = |number: f32| {
            let area = area(number, number, number, number);
            vec![
                Shape::Bar {
                    area,
                    part: number,
                    color: "red".into(),
                    track: String::new(),
                },
                text(area, "1", number, Align::Center),
                text(area, "99999999999", number, Align::Left),
            ]
        };
        let mut renderer = crate::Renderer::new();
        let all = [f32::NAN, f32::INFINITY, f32::MIN, -1., 50.];
        for (from, to) in all.iter().flat_map(|from| all.map(|to| (*from, to))) {
            let morph = Morph::new(scene(strange(from)), scene(strange(to))).unwrap();
            for part in [0.2, 0.5, 0.9] {
                let scene = morph.at(part);
                renderer.draw(&scene.drawing, scene.width, scene.height);
            }
        }
    }
}
