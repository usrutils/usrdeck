// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Digits that change with an animation, for clocks and timers. It compares the pictures before
//! and after the change, so it needs no memory, and a slow deck only leaves out some pictures.

use std::time::Duration;

use serde_json::Value;
use usrdeck_core::action::Field;
use usrdeck_core::draw::{Area, Drawing, Shape};
use usrdeck_core::signal::DigitAnimation;

use crate::change::{FRAME, fade, shift, soft_end};
use crate::fields;
use crate::pen::{Pen, area};
use crate::worker::text;

/// From one digit to the next, with time left for the last picture before 400 ms are over.
pub const TIME: Duration = Duration::from_millis(340);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    None,
    Flip,
    RollUp,
    RollDown,
    Fade,
}

const KINDS: [(&str, &str, Kind); 5] = [
    ("none", "None", Kind::None),
    ("flip", "Flip", Kind::Flip),
    ("roll-up", "Roll up", Kind::RollUp),
    ("roll-down", "Roll down", Kind::RollDown),
    ("fade", "Fade", Kind::Fade),
];

/// The places of a time, each with a letter that marks it in `Mark::places`.
const PLACES: [(char, &str, &str); 6] = [
    ('H', "hours-tens", "Hours, tens"),
    ('h', "hours-ones", "Hours, ones"),
    ('M', "minutes-tens", "Minutes, tens"),
    ('m', "minutes-ones", "Minutes, ones"),
    ('S', "seconds-tens", "Seconds, tens"),
    ('s', "seconds-ones", "Seconds, ones"),
];

/// Says which letters of a text are which digits of the time. Other texts have none.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    /// The number of the shape.
    pub shape: usize,
    /// As long as the text.
    pub places: String,
}

#[derive(Clone, Debug, Default)]
pub struct Kinds {
    whole: Kind,
    places: [Option<Kind>; PLACES.len()],
}

pub fn field() -> Field {
    let options = KINDS.map(|(value, label, _)| (value, label));
    fields::choice("animation", "Animation", &options)
}

pub fn place_fields() -> impl Iterator<Item = Field> {
    let mut options = vec![("", "Same as above")];
    options.extend(KINDS.map(|(value, label, _)| (value, label)));
    PLACES.into_iter().map(move |(_, key, label)| {
        let field = fields::choice(&format!("animation-{key}"), label, &options);
        fields::advanced(fields::note(field, "The animation of this digit"))
    })
}

fn kind(name: &str) -> Option<Kind> {
    let found = KINDS.iter().find(|(value, ..)| *value == name);
    found.map(|(.., kind)| *kind)
}

impl From<DigitAnimation> for Kinds {
    fn from(all: DigitAnimation) -> Self {
        let whole = match all {
            DigitAnimation::None => Kind::None,
            DigitAnimation::Flip => Kind::Flip,
            DigitAnimation::RollUp => Kind::RollUp,
            DigitAnimation::RollDown => Kind::RollDown,
            DigitAnimation::Fade => Kind::Fade,
        };
        Self {
            whole,
            ..Self::default()
        }
    }
}

impl Kinds {
    pub fn new(settings: &Value) -> Self {
        let of = |key: &str| kind(text(settings, key, ""));
        Self {
            whole: of("animation").unwrap_or_default(),
            places: PLACES.map(|(_, key, _)| of(&format!("animation-{key}"))),
        }
    }

    pub fn is_on(&self) -> bool {
        let mut all = self.places.iter().flatten().chain([&self.whole]);
        all.any(|kind| *kind != Kind::None)
    }

    fn of(&self, place: Option<char>) -> Kind {
        let at = PLACES.iter().position(|(mark, ..)| Some(*mark) == place);
        at.and_then(|at| self.places[at]).unwrap_or(self.whole)
    }
}

/// Puts the animation into `pen`, which has the new picture. `passed` is the time since the
/// change.
pub fn animate(pen: &mut Pen, old: Drawing, kinds: &Kinds, passed: Duration) {
    if passed >= TIME || old.shapes.len() != pen.drawing.shapes.len() {
        return;
    }
    let part = passed.as_secs_f32() / TIME.as_secs_f32();
    let height = pen.height;
    let new = std::mem::take(&mut pen.drawing.shapes);
    let mut moves = false;
    for (number, (old, new)) in old.shapes.into_iter().zip(new).enumerate() {
        let mark = pen.marks.iter().find(|mark| mark.shape == number);
        let places = mark.map_or("", |mark| mark.places.as_str());
        match changed(&old, &new, places, kinds) {
            Some((same, groups)) => {
                moves = true;
                pen.drawing.shapes.extend(same);
                for (kind, old, new) in groups {
                    between(&mut pen.drawing.shapes, kind, &old, &new, part, height);
                }
            }
            None => pen.drawing.shapes.push(new),
        }
    }
    if moves {
        // The last one exactly when it is over.
        pen.wake(FRAME.min(TIME.saturating_sub(passed)));
    }
}

/// The letters that stay, and those that change, by animation. None if nothing can move.
type Changed = (Option<Shape>, Vec<(Kind, Shape, Shape)>);

fn changed(old: &Shape, new: &Shape, places: &str, kinds: &Kinds) -> Option<Changed> {
    let (
        Shape::Text {
            text: before, mono, ..
        },
        Shape::Text { text: after, .. },
    ) = (old, new)
    else {
        return None;
    };
    let with = |shape: &Shape, words: &str| {
        let mut shape = shape.clone();
        if let Shape::Text { text, .. } = &mut shape {
            *text = words.into();
        }
        shape
    };
    // Something with another size or color would jump, so it changes at once.
    if before == after || with(old, "") != with(new, "") {
        return None;
    }
    if !mono {
        let kind = kinds.of(None);
        let whole = (kind, old.clone(), new.clone());
        return (kind != Kind::None).then(|| (None, vec![whole]));
    }
    let pairs: Vec<(char, char)> = before.chars().zip(after.chars()).collect();
    if pairs.len() != before.chars().count() || pairs.len() != after.chars().count() {
        return None;
    }
    // All letters have the same width, so spaces keep the others in their places.
    let mut marks = places.chars();
    let found: Vec<Option<Kind>> = pairs
        .iter()
        .map(|(before, after)| {
            let kind = kinds.of(marks.next());
            (before != after && kind != Kind::None).then_some(kind)
        })
        .collect();
    let only = |letters: &dyn Fn(usize) -> Option<char>| -> String {
        let letters = (0..pairs.len()).map(|at| letters(at).unwrap_or(' '));
        letters.collect()
    };
    let mut groups = Vec::new();
    for (.., kind) in KINDS {
        if !found.contains(&Some(kind)) {
            continue;
        }
        let of = |at: usize| (found[at] == Some(kind)).then(|| pairs[at]);
        let old = with(old, &only(&|at| Some(of(at)?.0)));
        let new = with(new, &only(&|at| Some(of(at)?.1)));
        groups.push((kind, old, new));
    }
    if groups.is_empty() {
        return None;
    }
    let same = only(&|at| found[at].is_none().then(|| pairs[at].1));
    let has_same = !same.trim().is_empty();
    Some((has_same.then(|| with(new, &same)), groups))
}

fn between(to: &mut Vec<Shape>, kind: Kind, old: &Shape, new: &Shape, part: f32, height: f32) {
    let Shape::Text {
        area: at,
        size,
        mono,
        ..
    } = old
    else {
        return;
    };
    let middle = at.y + at.height / 2.0;
    // Digits, or words with letters that go below the line. The lines of a time are close to
    // each other.
    let half = size * if *mono { 0.43 } else { 0.62 };
    let (top, bottom) = ((middle - half).max(0.0), (middle + half).min(height));
    let mut group = |from: f32, end: f32, shape: Shape, stretch: f32| {
        if end - from >= 0.5 && stretch > 0.0 {
            to.push(Shape::Group {
                area: Area {
                    y: from,
                    height: end - from,
                    ..*at
                },
                shapes: vec![shape],
                stretch,
                middle,
            });
        }
    };
    match kind {
        Kind::None => {}
        Kind::Fade => {
            let (mut shape, part) = if part < 0.5 {
                (old.clone(), 1.0 - 2.0 * part)
            } else {
                (new.clone(), 2.0 * part - 1.0)
            };
            fade(&mut shape, part);
            to.push(shape);
        }
        Kind::RollUp | Kind::RollDown => {
            let way = if kind == Kind::RollUp { -1.0 } else { 1.0 } * (bottom - top);
            let done = soft_end(part);
            let (mut leaves, mut comes) = (old.clone(), new.clone());
            shift(&mut leaves, 0.0, way * done);
            shift(&mut comes, 0.0, way * (done - 1.0));
            group(top, bottom, leaves, 1.0);
            group(top, bottom, comes, 1.0);
        }
        Kind::Flip => {
            // The upper half of the old digit falls over the line in the middle, and has the
            // lower half of the new one on its back. Nothing lies over something else, so it
            // works on every background.
            let angle = (part * part * (3.0 - 2.0 * part) * std::f32::consts::PI).cos();
            let mut flap = if angle > 0.0 { old } else { new }.clone();
            let high = angle.abs();
            // Darker while it points at the viewer.
            fade(&mut flap, 0.55 + 0.45 * high);
            if angle > 0.0 {
                let edge = middle - half * high;
                group(top, edge, new.clone(), 1.0);
                group(edge.max(top), middle, flap, high);
                group(middle, bottom, old.clone(), 1.0);
            } else {
                let edge = middle + half * high;
                group(top, middle, new.clone(), 1.0);
                group(middle, edge.min(bottom), flap, high);
                group(edge, bottom, old.clone(), 1.0);
            }
        }
    }
}

/// Smaller towards the middle of the top, which leaves room below.
pub fn scale(shape: &mut Shape, by: f32, width: f32) {
    let (area, sizes): (&mut Area, [Option<&mut f32>; 2]) = match shape {
        Shape::Box { area, radius, .. } | Shape::Image { area, radius, .. } => {
            (area, [Some(radius), None])
        }
        Shape::Text { area, size, .. } => (area, [Some(size), None]),
        Shape::MovingText {
            area, size, offset, ..
        } => (area, [Some(size), Some(offset)]),
        Shape::Ring { area, width, .. } => (area, [Some(width), None]),
        Shape::Icon { area, .. }
        | Shape::Bar { area, .. }
        | Shape::Pie { area, .. }
        | Shape::Group { area, .. } => (area, [None, None]),
    };
    *area = self::area(
        (area.x - width / 2.0) * by + width / 2.0,
        area.y * by,
        area.width * by,
        area.height * by,
    );
    for size in sizes.into_iter().flatten() {
        *size *= by;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pen::size;
    use serde_json::json;

    fn picture(time: &str) -> Pen {
        let mut pen = Pen::new(200, 100);
        let style = size(40.0).digits().center();
        pen.marked(area(0.0, 20.0, 200.0, 50.0), time, "Hh:Mm:Ss", style);
        pen
    }

    /// The texts of all shapes, with the kind of place they have.
    fn texts(settings: &Value, before: &str, after: &str, passed: u64) -> Vec<(bool, String)> {
        let mut pen = picture(after);
        let old = picture(before).finish();
        animate(
            &mut pen,
            old,
            &Kinds::new(settings),
            Duration::from_millis(passed),
        );
        let shapes = pen.finish().shapes.into_iter();
        let texts = shapes.flat_map(|shape| match shape {
            Shape::Group { shapes, .. } => shapes.into_iter().map(|one| (true, one)).collect(),
            shape => vec![(false, shape)],
        });
        let texts = texts.map(|(moves, shape)| match shape {
            Shape::Text { text, .. } => (moves, text),
            _ => panic!("only texts"),
        });
        texts.collect()
    }

    #[test]
    fn only_digits_that_change_move() {
        let roll = json!({"animation": "roll-up"});
        assert_eq!(
            texts(&roll, "12:34:56", "12:34:57", 100),
            [
                (false, "12:34:5 ".into()),
                (true, "       6".into()),
                (true, "       7".into())
            ]
        );
        let all = texts(&roll, "09:59:59", "10:00:00", 100);
        assert_eq!(all[0], (false, "  :  :  ".into()));
        assert_eq!(all[1].1, "09 59 59");
        let done = [(false, "12:34:57".to_string())];
        assert_eq!(texts(&roll, "12:34:56", "12:34:57", 340), done);
        assert_eq!(texts(&json!({}), "12:34:56", "12:34:57", 0), done);
        // Other widths change at once.
        let short = texts(&roll, "9:59:59", "10:00:00", 100);
        assert_eq!(short, [(false, "10:00:00".into())]);
    }

    #[test]
    fn places_have_their_own_animation() {
        let settings = json!({
            "animation": "flip", "animation-seconds-ones": "none",
            "animation-seconds-tens": "fade",
        });
        let all = texts(&settings, "12:34:59", "12:35:00", 0);
        assert_eq!(all[0], (false, "12:3 : 0".into()));
        assert!(all.contains(&(true, "    4   ".into())));
        assert!(all.contains(&(false, "      5 ".into())));
        assert!(Kinds::new(&json!({"animation-hours-ones": "flip"})).is_on());
        assert!(!Kinds::new(&json!({"animation": "none"})).is_on());
    }

    #[test]
    fn a_flip_leaves_no_hole_and_covers_nothing() {
        let kinds = Kinds::new(&json!({"animation": "flip"}));
        for passed in (0..340).step_by(10) {
            let mut pen = picture("12:34:57");
            let old = picture("12:34:56").finish();
            animate(&mut pen, old, &kinds, Duration::from_millis(passed));
            assert!(pen.next.is_some());
            let shapes = pen.finish().shapes.into_iter();
            let groups = shapes.filter_map(|shape| match shape {
                Shape::Group { area, .. } => Some((area.y, area.y + area.height)),
                _ => None,
            });
            let mut groups: Vec<(f32, f32)> = groups.collect();
            groups.sort_by(|a, b| a.0.total_cmp(&b.0));
            for pair in groups.windows(2) {
                assert!((pair[0].1 - pair[1].0).abs() < 0.6, "{passed}: {groups:?}");
            }
        }
    }
}
