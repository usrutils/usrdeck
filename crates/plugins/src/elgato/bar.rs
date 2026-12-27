// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Bars in the five documented shapes, as SVG.

use serde_json::{Map, Value};

use super::color::{Color, Fill};

/// Numbers can also come as text.
pub fn number(value: &Value) -> Option<f32> {
    let number = match value {
        Value::String(text) => text.trim().parse().ok(),
        value => value.as_f64(),
    }?;
    number.is_finite().then_some(number as f32)
}

/// Where the value is, from 0 to 1.
fn part(values: &Map<String, Value>) -> f32 {
    let of = |key: &str| values.get(key).and_then(number);
    let limit = |key: &str| values.get("range").and_then(|range| number(&range[key]));
    let (min, max) = (limit("min").unwrap_or(0.0), limit("max").unwrap_or(100.0));
    let value = of("value").unwrap_or(min);
    if max > min {
        ((value - min) / (max - min)).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// `is_marked` is a bar with a triangle below it that points at the value.
pub fn svg(values: &Map<String, Value>, width: f32, height: f32, is_marked: bool) -> String {
    let fill = |key: &str, usual: &str| {
        let text = values.get(key).and_then(Value::as_str).unwrap_or(usual);
        Fill::read(text).unwrap_or(Fill::Plain(Color::WHITE))
    };
    let of = |key: &str| values.get(key).and_then(number);
    let part = part(values);
    let line = of("border_w").unwrap_or(2.0).clamp(0.0, height / 2.0);
    let mark = if is_marked {
        of("bar_h").unwrap_or(10.0).clamp(0.0, height * 0.7)
    } else {
        0.0
    };
    let bottom = height - mark - line / 2.0;
    let (left, right, top) = (line / 2.0, width - line / 2.0, line / 2.0);
    let middle = width / 2.0;
    let subtype = of("subtype").unwrap_or(4.0) as i32;
    // How high a wedge is where it is lowest.
    let low = top + (bottom - top) * 0.7;
    let shape = match subtype {
        2 => format!("M{left} {low}L{right} {top}V{bottom}H{left}Z"),
        3 => format!("M{left} {top}L{middle} {low}L{right} {top}V{bottom}H{left}Z"),
        0 | 1 => format!("M{left} {top}H{right}V{bottom}H{left}Z"),
        _ => {
            let radius = ((bottom - top) / 2.0).min((right - left) / 2.0).max(0.0);
            let (from, to) = (left + radius, right - radius);
            format!(
                "M{from} {top}H{to}A{radius} {radius} 0 0 1 {to} {bottom}\
                 H{from}A{radius} {radius} 0 0 1 {from} {top}Z"
            )
        }
    };
    let at = left + (right - left) * part;
    // The double shapes grow from the middle to both sides.
    let (from, to) = match subtype {
        1 | 3 => (at.min(middle), at.max(middle)),
        _ => (left, at),
    };
    let (background, first) = fill("bar_bg_c", "darkGray").svg("a");
    let (color, second) = fill("bar_fill_c", "white").svg("b");
    let border = match fill("bar_border_c", "white") {
        Fill::Plain(color) => color,
        Fill::Gradient(stops) => stops.first().map_or(Color::WHITE, |stop| stop.1),
    };
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" width="{width}" height="{height}"><defs>{first}{second}<clipPath id="c"><rect x="{from}" y="0" width="{}" height="{height}"/></clipPath></defs><path d="{shape}" {background}/>"#,
        (to - from).max(0.0),
    );
    // A marked bar always shows its whole color, such as a gradient.
    let clip = if is_marked {
        ""
    } else {
        r##"clip-path="url(#c)""##
    };
    svg += &format!(r#"<path d="{shape}" {color} {clip}/>"#);
    if line > 0.0 {
        svg += &format!(
            r#"<path d="{shape}" fill="none" stroke="{}" stroke-opacity="{}" stroke-width="{line}"/>"#,
            border.rgb(),
            border.alpha()
        );
    }
    if is_marked {
        let (start, end) = ((at - mark / 2.0).max(0.0), (at + mark / 2.0).min(width));
        let tip = height - mark;
        svg += &format!(
            r#"<path d="M{start} {height}L{at} {tip}L{end} {height}Z" fill="{}"/>"#,
            border.rgb()
        );
    }
    svg + "</svg>"
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn values(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn values_use_the_range() {
        let of = |value: Value| part(&values(value));
        assert_eq!(of(json!({"value": 25})), 0.25);
        assert_eq!(of(json!({"value": "25"})), 0.25);
        assert_eq!(
            of(json!({"value": -30, "range": {"min": -60, "max": 0}})),
            0.5
        );
        assert_eq!(of(json!({"value": 500})), 1.0);
        assert_eq!(of(json!({"value": 5, "range": {"min": 1, "max": 1}})), 0.0);
    }

    #[test]
    fn colors_cannot_break_the_picture() {
        let bad = json!({"value": 5, "bar_fill_c": "\"/><script>", "bar_border_c": "x"});
        assert!(!svg(&values(bad), 100.0, 10.0, false).contains("script"));
    }

    #[test]
    fn double_shapes_start_in_the_middle() {
        let bar = json!({"value": 75, "subtype": 1, "border_w": 0});
        let svg = svg(&values(bar), 100.0, 10.0, false);
        assert!(svg.contains(r#"<rect x="50" y="0" width="25""#), "{svg}");
    }
}
