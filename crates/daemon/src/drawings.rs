// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What the daemon draws itself.

use usrdeck_core::draw::{Align, Area, Drawing, Shape};
use usrdeck_core::model::Item;

const DIM: &str = "#5c5c5c";

/// For an action whose provider is missing. It is dim, because there is nothing to do right now.
pub fn placeholder(item: &Item, width: u32, height: u32) -> Drawing {
    let (width, height) = (width as f32, height as f32);
    let mut shapes = Vec::new();
    if item.look.icon.is_none() {
        let size = (height * 0.3).min(width);
        shapes.push(Shape::Icon {
            area: Area {
                x: (width - size) / 2.0,
                y: height * 0.25,
                width: size,
                height: size,
            },
            name: "ph-bold:plugs".into(),
            color: DIM.into(),
        });
    }
    if item.look.title.is_none() {
        let name = item.action.rsplit(['/', '.']).next().unwrap_or_default();
        shapes.push(Shape::Text {
            area: Area {
                x: 6.0,
                y: height * 0.66,
                width: (width - 12.0).max(1.0),
                height: height * 0.2,
            },
            text: name.into(),
            size: height * 0.13,
            color: DIM.into(),
            bold: false,
            mono: false,
            align: Align::Center,
        });
    }
    Drawing {
        background: None,
        shapes,
    }
}

/// Goes over the picture for a moment.
pub fn mark(has_failed: bool, width: u32, height: u32) -> [Shape; 2] {
    let size = (height as f32 * 0.3).min(width as f32);
    let area = Area {
        x: width as f32 - size,
        y: 0.0,
        width: size,
        height: size,
    };
    let inner = Area {
        x: area.x + size * 0.18,
        y: size * 0.18,
        width: size * 0.64,
        height: size * 0.64,
    };
    let (icon, color) = if has_failed {
        ("ph-bold:warning", "#d64545")
    } else {
        ("ph-bold:check", "#3c9a5f")
    };
    [
        Shape::Box {
            area,
            color: color.into(),
            radius: size * 0.25,
        },
        Shape::Icon {
            area: inner,
            name: icon.into(),
            color: "#ffffff".into(),
        },
    ]
}
