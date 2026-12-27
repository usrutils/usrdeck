// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What the daemon draws itself.

use usrdeck_core::draw::{ACCENT, Align, Area, Drawing, Shape};
use usrdeck_core::model::Item;

const DIM: &str = "#5c5c5c";

/// For an action whose provider is missing. It is dim, because there is nothing to do right now.
pub fn placeholder(item: &Item, width: u32, height: u32) -> Drawing {
    if item.action.is_empty() {
        // It only has a look.
        return Drawing::default();
    }
    let name = item.action.rsplit(['/', '.']).next().unwrap_or_default();
    quiet(item, "ph-bold:plugs", name, width, height)
}

/// It brings code that nobody has allowed.
pub fn not_allowed(item: &Item, width: u32, height: u32) -> Drawing {
    quiet(item, "ph-bold:lock", "Not allowed", width, height)
}

fn quiet(item: &Item, icon: &str, text: &str, width: u32, height: u32) -> Drawing {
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
            name: icon.into(),
            color: DIM.into(),
        });
    }
    if item.look.title.is_none() {
        shapes.push(Shape::Text {
            area: Area {
                x: 6.0,
                y: height * 0.66,
                width: (width - 12.0).max(1.0),
                height: height * 0.2,
            },
            text: text.into(),
            size: height * 0.13,
            color: DIM.into(),
            bold: false,
            mono: false,
            align: Align::Center,
        });
    }
    Drawing {
        shapes,
        ..Drawing::default()
    }
}

/// On an empty key that does something for a widget.
pub fn hint(icon: &str, size: u32) -> Drawing {
    let size = size as f32;
    let icon = Shape::Icon {
        area: Area {
            x: size * 0.33,
            y: size * 0.33,
            width: size * 0.34,
            height: size * 0.34,
        },
        name: icon.into(),
        color: DIM.into(),
    };
    Drawing {
        shapes: vec![icon],
        ..Drawing::default()
    }
}

/// A button of the menu over a widget.
pub struct Face {
    pub icon: Option<String>,
    /// Only there without an icon.
    pub title: String,
    pub color: Option<String>,
}

pub fn close() -> Face {
    Face {
        icon: Some("ph-bold:x".into()),
        title: String::new(),
        color: Some("#b0b0b0".into()),
    }
}

/// Three buttons of the same width. A place without a button stays empty.
pub fn menu(buttons: &[Option<Face>; 3], lit: Option<usize>, width: u32, height: u32) -> Drawing {
    let (width, height) = (width as f32 / 3.0, height as f32);
    let gap = height * 0.04;
    let mut shapes = Vec::new();
    for (at, face) in buttons.iter().enumerate() {
        let Some(face) = face else { continue };
        let left = width * at as f32;
        shapes.push(Shape::Box {
            area: Area {
                x: left + gap,
                y: gap,
                width: (width - gap * 2.0).max(1.0),
                height: height - gap * 2.0,
            },
            color: if lit == Some(at) { ACCENT } else { "#2a2a2a" }.into(),
            radius: height * 0.12,
        });
        let color = face.color.clone().unwrap_or_else(|| "#ffffff".into());
        if let Some(icon) = &face.icon {
            let size = (height * 0.56).min(width * 0.7);
            shapes.push(Shape::Icon {
                area: Area {
                    x: left + (width - size) / 2.0,
                    y: (height - size) / 2.0,
                    width: size,
                    height: size,
                },
                name: icon.clone(),
                color,
            });
        } else {
            let size = height * 0.22;
            shapes.push(Shape::Text {
                area: Area {
                    x: left + gap * 2.0,
                    y: (height - size * 1.3) / 2.0,
                    width: (width - gap * 4.0).max(1.0),
                    height: size * 1.3,
                },
                text: face.title.clone(),
                size,
                color,
                bold: true,
                mono: false,
                align: Align::Center,
            });
        }
    }
    Drawing {
        background: Some("#111111".into()),
        shapes,
        ..Drawing::default()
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
