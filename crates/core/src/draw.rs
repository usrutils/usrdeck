// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Drawings. Actions describe what they show, and `usrdeck-render` turns it into pixels.

use serde::{Deserialize, Serialize};

/// The name of the color that the user chose, for progress and what is on. Two digits after it
/// make it transparent, like in `accent80`.
pub const ACCENT: &str = "accent";
/// The accent color when nobody chose another.
pub const GREEN: &str = "#3fd15f";

/// Things from back to front. The origin is the top left corner of the key or widget.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Drawing {
    /// `#rrggbb`. Without it the background is black.
    pub background: Option<String>,
    /// Progress in the background, behind all shapes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill: Option<Fill>,
    /// The family of the font for all texts. None, or one that is not installed: the one that comes
    /// with usrdeck. No text gets wider than with that one, so nobody has to measure again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    pub shapes: Vec<Shape>,
    /// The action has already placed the title and the icon of the user, so nobody adds them.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub has_look: bool,
}

/// Fills the whole height from the left, up to a level from 0 to 1.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fill {
    pub part: f32,
    pub color: String,
    /// Texts and icons are black or white over the filled part, whichever is easier to read. The
    /// change is exactly at the edge, also inside of a letter. Pictures stay as they are.
    pub invert: bool,
}

impl Drawing {
    /// Puts a real color, `#rrggbb`, where the drawing says `accent`.
    pub fn set_accent(&mut self, accent: &str) {
        let mut set = |color: &mut String| {
            if let Some(alpha) = color.strip_prefix(ACCENT) {
                *color = format!("{accent}{alpha}");
            }
        };
        self.background.iter_mut().for_each(&mut set);
        self.fill.iter_mut().for_each(|fill| set(&mut fill.color));
        for shape in &mut self.shapes {
            shape.each_color(&mut set);
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

fn opaque() -> f32 {
    1.
}

/// Colors are `#rrggbb`, `#rrggbbaa` or `accent`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Shape {
    Box {
        area: Area,
        color: String,
        #[serde(default)]
        radius: f32,
    },
    /// One line, centered from top to bottom. It is cut with an ellipsis when it is too long.
    Text {
        area: Area,
        text: String,
        size: f32,
        color: String,
        #[serde(default)]
        bold: bool,
        /// Digits of the same width, for clocks and numbers.
        #[serde(default)]
        mono: bool,
        #[serde(default)]
        align: Align,
    },
    /// One line for long titles that move. It is cut at the edges of the area, without an
    /// ellipsis, and starts `offset` pixels left of it.
    MovingText {
        area: Area,
        text: String,
        size: f32,
        color: String,
        #[serde(default)]
        bold: bool,
        offset: f32,
    },
    /// `pack:name`, in one color.
    Icon {
        area: Area,
        name: String,
        color: String,
    },
    /// A path, or a `data:` address with PNG, JPEG, WebP or SVG. It fills the area.
    Image {
        area: Area,
        source: String,
        #[serde(default)]
        radius: f32,
        /// From 0, which is not visible, to 1.
        #[serde(default = "opaque")]
        opacity: f32,
    },
    /// A level from 0 to 1.
    Bar {
        area: Area,
        part: f32,
        color: String,
        track: String,
    },
    /// Like `Bar`, but a disc that fills clockwise from the top.
    Pie {
        area: Area,
        part: f32,
        color: String,
        track: String,
    },
    /// Shapes of which only the part inside of `area` is there, for things that slide or flip. They
    /// have the same origin as all others. A group in a group is not drawn.
    Group {
        area: Area,
        shapes: Vec<Shape>,
        /// From 1, which changes nothing, to 0: makes the shapes less high, towards the line at
        /// `middle` from the top of the drawing.
        #[serde(default = "opaque")]
        stretch: f32,
        #[serde(default)]
        middle: f32,
    },
    /// Like `Bar`, but round and open at the bottom.
    Ring {
        area: Area,
        part: f32,
        width: f32,
        color: String,
        track: String,
    },
}

impl Shape {
    /// Larger or smaller, from the top left corner of the drawing.
    pub fn scale(&mut self, by: f32) {
        let area = match self {
            Self::Box { area, radius, .. } | Self::Image { area, radius, .. } => {
                *radius *= by;
                area
            }
            Self::Text { area, size, .. } => {
                *size *= by;
                area
            }
            Self::MovingText {
                area, size, offset, ..
            } => {
                *size *= by;
                *offset *= by;
                area
            }
            Self::Ring { area, width, .. } => {
                *width *= by;
                area
            }
            Self::Group {
                area,
                shapes,
                middle,
                ..
            } => {
                shapes.iter_mut().for_each(|shape| shape.scale(by));
                *middle *= by;
                area
            }
            Self::Icon { area, .. } | Self::Bar { area, .. } | Self::Pie { area, .. } => area,
        };
        area.x *= by;
        area.y *= by;
        area.width *= by;
        area.height *= by;
    }

    /// Not for pictures, which have none.
    pub fn each_color(&mut self, change: &mut impl FnMut(&mut String)) {
        match self {
            Self::Box { color, .. }
            | Self::Text { color, .. }
            | Self::MovingText { color, .. }
            | Self::Icon { color, .. } => change(color),
            Self::Bar { color, track, .. }
            | Self::Pie { color, track, .. }
            | Self::Ring { color, track, .. } => {
                change(color);
                change(track);
            }
            Self::Group { shapes, .. } => {
                for shape in shapes {
                    shape.each_color(change);
                }
            }
            Self::Image { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_accent_becomes_a_color() {
        let area = Area::default();
        let mut drawing = Drawing {
            background: Some("accent20".into()),
            fill: Some(Fill {
                color: "accent40".into(),
                ..Fill::default()
            }),
            font: None,
            shapes: vec![
                Shape::Pie {
                    area,
                    part: 0.5,
                    color: ACCENT.into(),
                    track: "accent10".into(),
                },
                Shape::Bar {
                    area,
                    part: 0.5,
                    color: ACCENT.into(),
                    track: "#112233".into(),
                },
                Shape::Group {
                    area,
                    shapes: vec![Shape::Box {
                        area,
                        color: "accent80".into(),
                        radius: 0.,
                    }],
                    stretch: 1.,
                    middle: 0.,
                },
            ],
            has_look: false,
        };
        drawing.set_accent("#ff0000");
        assert_eq!(drawing.background.as_deref(), Some("#ff000020"));
        assert_eq!(drawing.fill.as_ref().unwrap().color, "#ff000040");
        let mut colors = Vec::new();
        for shape in &mut drawing.shapes {
            shape.each_color(&mut |color| colors.push(color.clone()));
        }
        let expected = ["#ff0000", "#ff000010", "#ff0000", "#112233", "#ff000080"];
        assert_eq!(colors, expected);
    }

    #[test]
    fn a_drawing_mentions_only_what_it_uses() {
        let text = serde_json::to_string(&Drawing::default()).unwrap();
        assert_eq!(text, r#"{"background":null,"shapes":[]}"#);
        let drawing: Drawing = serde_json::from_str(&text).unwrap();
        assert_eq!(drawing, Drawing::default());
    }

    #[test]
    fn older_pictures_are_opaque() {
        let old = r#"{"type":"image","area":{"x":0,"y":0,"width":9,"height":9},"source":"/a"}"#;
        let shape: Shape = serde_json::from_str(old).unwrap();
        assert!(matches!(shape, Shape::Image { opacity: 1., .. }));
    }
}
