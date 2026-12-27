// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What a plugin set for a key or a dial, as a drawing.

use std::path::Path;

use serde_json::Value;
use usrdeck_core::draw::{Align, Area, Drawing, Shape};

use super::bar::{self, number};
use super::color::{Color, Fill};
use super::layout::{HEIGHT, Kind, Layout, Part, WIDTH};
use super::manifest::State;
use super::pictures;

/// Font sizes of keys are for a key of this many pixels.
const KEY: f32 = 72.0;
const FONT_SIZE: f32 = 12.0;

pub fn key(image: Option<String>, title: &str, state: Option<&State>, size: (u32, u32)) -> Drawing {
    let (width, height) = (size.0 as f32, size.1 as f32);
    let mut drawing = Drawing::default();
    if let Some(source) = image {
        drawing.shapes.push(Shape::Image {
            area: Area {
                x: 0.0,
                y: 0.0,
                width,
                height,
            },
            source,
            radius: 0.0,
        });
    }
    let is_shown = state.is_none_or(|state| state.show_title != Some(false));
    if title.trim().is_empty() || !is_shown {
        return drawing;
    }
    let size = state.and_then(|state| state.font_size.get());
    let size = size.unwrap_or(FONT_SIZE) * height / KEY;
    let line = size * 1.2;
    let lines: Vec<&str> = title.lines().take(8).collect();
    let all = line * lines.len() as f32;
    let edge = height * 0.04;
    let top = match state.map_or("", |state| state.title_alignment.as_str()) {
        "top" => edge,
        "middle" => (height - all) / 2.0,
        _ => height - edge - all,
    };
    let color = state.and_then(|state| Color::read(&state.title_color));
    for (index, text) in lines.into_iter().enumerate() {
        drawing.shapes.push(Shape::Text {
            area: Area {
                x: edge,
                y: top + line * index as f32,
                width: width - 2.0 * edge,
                height: line,
            },
            text: text.trim().into(),
            size,
            color: color.unwrap_or(Color::WHITE).with_opacity(1.0),
            bold: state.is_some_and(|state| state.font_style.contains("Bold")),
            mono: false,
            align: Align::Center,
        });
    }
    drawing
}

/// Layouts are 200 x 100 pixels. In a wider widget they are in the middle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    x: f32,
    y: f32,
    scale: f32,
}

impl Fit {
    pub fn new(width: u32, height: u32) -> Self {
        let (width, height) = (width as f32, height as f32);
        let scale = (width / WIDTH).min(height / HEIGHT);
        Self {
            x: (width - WIDTH * scale) / 2.0,
            y: (height - HEIGHT * scale) / 2.0,
            scale,
        }
    }

    fn area(self, area: Area) -> Area {
        Area {
            x: self.x + area.x * self.scale,
            y: self.y + area.y * self.scale,
            width: area.width * self.scale,
            height: area.height * self.scale,
        }
    }

    /// From a place in the widget to a place in the layout.
    pub fn back(self, x: u32, y: u32) -> (u32, u32) {
        let back = |place: u32, start: f32, limit: f32| {
            ((place as f32 - start) / self.scale).clamp(0.0, limit - 1.0) as u32
        };
        (back(x, self.x, WIDTH), back(y, self.y, HEIGHT))
    }
}

pub fn strip(layout: &Layout, background: Option<String>, fit: Fit, folder: &Path) -> Drawing {
    let mut drawing = Drawing::default();
    let all = fit.area(Area {
        x: 0.0,
        y: 0.0,
        width: WIDTH,
        height: HEIGHT,
    });
    if let Some(source) = background {
        drawing.shapes.push(Shape::Image {
            area: all,
            source,
            radius: 0.0,
        });
    }
    let mut parts: Vec<&Part> = layout.parts.iter().collect();
    parts.sort_by(|a, b| order(a).total_cmp(&order(b)));
    for part in parts {
        draw_part(&mut drawing.shapes, part, fit, folder);
    }
    drawing
}

fn order(part: &Part) -> f32 {
    part.values.get("zOrder").and_then(number).unwrap_or(0.0)
}

fn draw_part(shapes: &mut Vec<Shape>, part: &Part, fit: Fit, folder: &Path) {
    let get = |key: &str| part.values.get(key).unwrap_or(&Value::Null);
    let opacity = number(get("opacity")).unwrap_or(1.0).clamp(0.0, 1.0);
    if get("enabled") == &Value::Bool(false) || opacity == 0.0 {
        return;
    }
    let area = fit.area(part.area);
    let is_dim = opacity < 1.0;
    match get("background").as_str().and_then(Fill::read) {
        Some(Fill::Plain(color)) => shapes.push(Shape::Box {
            area,
            color: color.with_opacity(opacity),
            radius: 0.0,
        }),
        Some(fill) => {
            let (color, defined) = fill.svg("a");
            shapes.push(Shape::Image {
                area,
                source: pictures::svg(&format!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}"><defs>{defined}</defs><rect width="{w}" height="{h}" opacity="{opacity}" {color}/></svg>"#,
                    w = part.area.width,
                    h = part.area.height,
                )),
                radius: 0.0,
            });
        }
        None => {}
    }
    match part.kind {
        Kind::Text => {
            let text = match get("value") {
                Value::String(text) => text.clone(),
                Value::Number(number) => number.to_string(),
                _ => return,
            };
            let font = get("font");
            let size = number(&font["size"]).unwrap_or(16.0).clamp(1.0, HEIGHT) * fit.scale;
            let lines: Vec<&str> = text.lines().take(8).collect();
            let color = get("color").as_str().and_then(Color::read);
            let height = area.height / lines.len().max(1) as f32;
            for (index, line) in lines.iter().enumerate() {
                shapes.push(Shape::Text {
                    area: Area {
                        y: area.y + height * index as f32,
                        height,
                        ..area
                    },
                    text: (*line).into(),
                    size,
                    color: color.unwrap_or(Color::WHITE).with_opacity(opacity),
                    bold: number(&font["weight"]).is_some_and(|weight| weight >= 600.0),
                    mono: false,
                    align: match get("alignment").as_str() {
                        Some("left") => Align::Left,
                        Some("right") => Align::Right,
                        _ => Align::Center,
                    },
                });
            }
        }
        Kind::Pixmap | Kind::Bar | Kind::MarkedBar => {
            let source = if part.kind == Kind::Pixmap {
                get("value")
                    .as_str()
                    .and_then(|image| pictures::source(folder, image))
            } else {
                let is_marked = part.kind == Kind::MarkedBar;
                let (width, height) = (part.area.width, part.area.height);
                Some(pictures::svg(&bar::svg(
                    &part.values,
                    width,
                    height,
                    is_marked,
                )))
            };
            let Some(source) = source else {
                return;
            };
            shapes.push(Shape::Image {
                area,
                source,
                radius: 0.0,
            });
            // Pictures have no opacity of their own. On black this looks the same.
            if is_dim {
                shapes.push(Shape::Box {
                    area,
                    color: Color::read("black")
                        .unwrap_or(Color::WHITE)
                        .with_opacity(1.0 - opacity),
                    radius: 0.0,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_wide_widget_has_the_layout_in_the_middle() {
        let fit = Fit::new(400, 100);
        assert_eq!(fit.back(100, 40), (0, 40));
        assert_eq!(fit.back(250, 40), (150, 40));
        assert_eq!(fit.back(399, 40), (199, 40));
        let half = Fit::new(100, 100);
        assert_eq!(half.back(50, 50), (100, 50));
    }

    #[test]
    fn parts_are_in_order_and_hidden_ones_are_left_out() {
        let mut layout = Layout::load(Path::new("/"), "$A1").unwrap();
        let feedback = json!({
            "title": {"value": "Late", "zOrder": 5},
            "value": {"value": "Early\nand more", "color": "red", "opacity": 0.5},
            "icon": {"value": "<svg/>", "enabled": false},
        });
        layout.change(feedback.as_object().unwrap());
        let drawing = strip(&layout, None, Fit::new(200, 100), Path::new("/"));
        let texts: Vec<_> = drawing
            .shapes
            .iter()
            .map(|shape| match shape {
                Shape::Text { text, color, .. } => (text.as_str(), color.as_str()),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            texts,
            [
                ("Early", "#ff000080"),
                ("and more", "#ff000080"),
                ("Late", "#ffffff"),
            ]
        );
    }

    #[test]
    fn titles_have_lines_at_the_bottom() {
        let drawing = key(None, "One\nTwo", None, (120, 120));
        let Shape::Text { area, size, .. } = &drawing.shapes[1] else {
            panic!("no text");
        };
        assert_eq!(*size, 20.0);
        assert!((area.y + area.height - 115.2).abs() < 0.01);
        let hidden = State {
            show_title: Some(false),
            ..State::default()
        };
        assert!(
            key(None, "One", Some(&hidden), (120, 120))
                .shapes
                .is_empty()
        );
    }
}
