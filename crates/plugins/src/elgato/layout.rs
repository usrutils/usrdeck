// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Layouts for the touch strip: the ones with the documented names, and those of plugins.

use std::path::Path;

use serde_json::{Map, Value, json};
use usrdeck_core::draw::Area;

use crate::manifest::read_file;
use crate::plugin::inside;

pub const WIDTH: f32 = 200.0;
pub const HEIGHT: f32 = 100.0;
const MAX_ITEMS: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Text,
    Pixmap,
    Bar,
    /// A bar with a mark below it.
    MarkedBar,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub key: String,
    pub kind: Kind,
    pub area: Area,
    /// Everything else, as the layout and `setFeedback` wrote it.
    pub values: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// As the plugin named it.
    pub name: String,
    pub parts: Vec<Part>,
}

impl Layout {
    pub fn load(folder: &Path, name: &str) -> Result<Self, String> {
        let value = match known(name) {
            Some(value) => value,
            None if name.starts_with('$') => return Err(format!("There is no layout {name}")),
            None => {
                let path = inside(folder, name).ok_or_else(|| format!("{name} is missing"))?;
                let text = read_file(&path)?;
                serde_json::from_str(text.trim_start_matches('\u{feff}'))
                    .map_err(|error| format!("{name}: {error}"))?
            }
        };
        let items = value["items"]
            .as_array()
            .ok_or_else(|| format!("{name} has no items"))?;
        Ok(Self {
            name: name.into(),
            parts: items.iter().take(MAX_ITEMS).filter_map(part).collect(),
        })
    }

    pub fn has(&self, key: &str, kind: Kind) -> bool {
        self.parts
            .iter()
            .any(|part| part.key == key && part.kind == kind)
    }

    /// `setFeedback`: a value alone, or an object with whatever changes.
    pub fn change(&mut self, feedback: &Map<String, Value>) {
        for part in &mut self.parts {
            match feedback.get(&part.key) {
                Some(Value::Object(changes)) => {
                    for (key, value) in changes {
                        if !matches!(key.as_str(), "key" | "type" | "rect") {
                            part.values.insert(key.clone(), value.clone());
                        }
                    }
                }
                Some(value) => {
                    part.values.insert("value".into(), value.clone());
                }
                None => {}
            }
        }
    }
}

fn part(item: &Value) -> Option<Part> {
    let kind = match item["type"].as_str()? {
        "text" => Kind::Text,
        "pixmap" => Kind::Pixmap,
        "bar" => Kind::Bar,
        "gbar" => Kind::MarkedBar,
        _ => return None,
    };
    let rect = item["rect"].as_array()?;
    let number = |index: usize| rect.get(index)?.as_f64().map(|number| number as f32);
    let (x, y) = (number(0)?.clamp(0.0, WIDTH), number(1)?.clamp(0.0, HEIGHT));
    let area = Area {
        x,
        y,
        width: number(2)?.clamp(0.0, WIDTH - x),
        height: number(3)?.clamp(0.0, HEIGHT - y),
    };
    Some(Part {
        key: item["key"].as_str()?.into(),
        kind,
        area,
        values: item.as_object()?.clone(),
    })
}

/// The names and keys are documented. The places are our own.
fn known(name: &str) -> Option<Value> {
    let title = json!({"key": "title", "type": "text", "rect": [12, 7, 176, 22],
        "font": {"size": 16, "weight": 600}, "alignment": "left"});
    let icon = json!({"key": "icon", "type": "pixmap", "rect": [12, 38, 48, 48]});
    let value = json!({"key": "value", "type": "text", "rect": [70, 36, 118, 30],
        "font": {"size": 24, "weight": 600}, "alignment": "right"});
    let bar = |key: &str, kind: &str, rect: [u32; 4]| json!({"key": key, "type": kind, "rect": rect, "value": 0});
    let items = match name {
        "$X1" => json!([title, {"key": "icon", "type": "pixmap", "rect": [72, 36, 56, 56]}]),
        "$A0" => json!([
            {"key": "full-canvas", "type": "pixmap", "rect": [0, 0, 200, 100]},
            {"key": "title", "type": "text", "rect": [12, 7, 176, 22], "zOrder": 1,
                "font": {"size": 16, "weight": 600}, "alignment": "left"},
            {"key": "canvas", "type": "pixmap", "rect": [12, 34, 176, 58], "zOrder": 1},
        ]),
        "$A1" => json!([title, icon, {"key": "value", "type": "text", "rect": [70, 42, 118, 40],
            "font": {"size": 28, "weight": 600}, "alignment": "right"}]),
        "$B1" => json!([
            title,
            icon,
            value,
            bar("indicator", "bar", [70, 74, 118, 10])
        ]),
        "$B2" => json!([
            title,
            icon,
            value,
            bar("indicator", "gbar", [70, 70, 118, 20])
        ]),
        "$C1" => json!([
            title,
            {"key": "icon1", "type": "pixmap", "rect": [12, 36, 24, 24]},
            {"key": "icon2", "type": "pixmap", "rect": [12, 66, 24, 24]},
            bar("indicator1", "bar", [46, 43, 142, 10]),
            bar("indicator2", "bar", [46, 73, 142, 10]),
        ]),
        _ => return None,
    };
    Some(json!({ "items": items }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documented_layouts_have_their_keys() {
        let keys = |name| {
            let layout = Layout::load(Path::new("/"), name).unwrap();
            let mut keys: Vec<_> = layout.parts.into_iter().map(|part| part.key).collect();
            keys.sort();
            keys.join(" ")
        };
        assert_eq!(keys("$X1"), "icon title");
        assert_eq!(keys("$A0"), "canvas full-canvas title");
        assert_eq!(keys("$A1"), "icon title value");
        assert_eq!(keys("$B1"), "icon indicator title value");
        assert_eq!(keys("$B2"), "icon indicator title value");
        assert_eq!(keys("$C1"), "icon1 icon2 indicator1 indicator2 title");
        assert!(Layout::load(Path::new("/"), "$Z9").is_err());
    }

    #[test]
    fn feedback_changes_values_but_not_places() {
        let mut layout = Layout::load(Path::new("/"), "$B1").unwrap();
        let area = layout.parts[3].area;
        let feedback = json!({"value": "30 %", "indicator": {"value": 30, "rect": [0, 0, 1, 1]}});
        layout.change(feedback.as_object().unwrap());
        assert_eq!(layout.parts[2].values["value"], "30 %");
        assert_eq!(layout.parts[3].values["value"], 30);
        assert_eq!(layout.parts[3].area, area);
    }

    #[test]
    fn parts_stay_inside() {
        let item = json!({"key": "a", "type": "text", "rect": [150, 90, 100, 100]});
        let area = part(&item).unwrap().area;
        assert_eq!((area.width, area.height), (50.0, 10.0));
        assert!(part(&json!({"key": "a", "type": "text"})).is_none());
    }
}
