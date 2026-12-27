// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Drawings. Actions describe what they show, and `usrdeck-render` turns it into pixels.

use serde::{Deserialize, Serialize};

/// Things from back to front. The origin is the top left corner of the key or widget.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Drawing {
    /// `#rrggbb`. Without it the background is black.
    pub background: Option<String>,
    pub shapes: Vec<Shape>,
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

/// Colors are `#rrggbb` or `#rrggbbaa`.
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
    /// Like `Bar`, but round and open at the bottom.
    Ring {
        area: Area,
        part: f32,
        width: f32,
        color: String,
        track: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_pictures_are_opaque() {
        let old = r#"{"type":"image","area":{"x":0,"y":0,"width":9,"height":9},"source":"/a"}"#;
        let shape: Shape = serde_json::from_str(old).unwrap();
        assert!(matches!(shape, Shape::Image { opacity: 1., .. }));
    }
}
