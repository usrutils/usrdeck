// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The title, icon and colors of the user, on top of what the action drew.

use usrdeck_core::draw::{ACCENT, Align, Area, Drawing, GREEN, Shape};
use usrdeck_core::model::Look;

use crate::text_width;

/// Sizes below are for a key of this size. Others are scaled.
const KEY: f32 = 120.;
const WHITE: &str = "#ffffff";
const MAX_LINES: usize = 3;

/// Puts the user's title, icon, color and background over what the action drew.
///
/// On a key the icon is in the middle with the title below it. A title alone is in the middle
/// and may have three lines. On the strip the title replaces the first text of the widget, and
/// the icon replaces its icon.
pub fn apply_look(drawing: Drawing, look: &Look, width: u32, height: u32) -> Drawing {
    let mut drawing = apply_most(drawing, look, width, height);
    if let Some(color) = &look.icon_color {
        let shapes = drawing.shapes.iter_mut();
        shapes.for_each(|shape| tint_icons(shape, color));
    }
    drawing
}

fn apply_most(mut drawing: Drawing, look: &Look, width: u32, height: u32) -> Drawing {
    if width == 0 || height == 0 {
        return drawing;
    }
    let accent = look.accent.as_deref().unwrap_or(GREEN);
    drawing.set_accent(accent);
    let own = look.color.as_deref();
    let own = own.map(|color| if color == ACCENT { accent } else { color });
    if let Some(background) = &look.background {
        drawing.background = Some(background.clone());
    }
    if look.font.is_some() {
        drawing.font.clone_from(&look.font);
    }
    if look.hide_title && !drawing.has_look {
        drawing.shapes.retain(|shape| !is_text(shape));
        for shape in &mut drawing.shapes {
            if let Shape::Group { shapes, .. } = shape {
                shapes.retain(|shape| !is_text(shape));
            }
        }
    }
    if let Some(color) = own {
        drawing
            .shapes
            .iter_mut()
            .for_each(|shape| tint(shape, color));
    }
    if drawing.has_look {
        return drawing;
    }
    let title = look.title.as_deref().map(str::trim);
    let title = title.filter(|title| !title.is_empty() && !look.hide_title);
    let icon = look.icon.as_deref().filter(|icon| !icon.is_empty());
    let color = own.unwrap_or(WHITE);
    // The color of an icon can be the only sign of what is on, so another icon gets it too.
    let replaced = drawing.shapes.iter().find_map(|shape| match shape {
        Shape::Icon { color, .. } => Some(color.clone()),
        _ => None,
    });
    let tone = replaced.filter(|_| look.color.is_none());
    let icon = icon.map(|icon| (icon, tone.as_deref().unwrap_or(color)));
    let size = (width as f32, height as f32);
    if width == height {
        on_key(&mut drawing.shapes, title, icon, color, size.0);
    } else {
        on_strip(&mut drawing.shapes, title, icon, color, size);
    }
    drawing
}

fn is_text(shape: &Shape) -> bool {
    matches!(shape, Shape::Text { .. } | Shape::MovingText { .. })
}

/// Backgrounds, boxes and tracks keep their colors, and all keep their transparency.
fn tint(shape: &mut Shape, new: &str) {
    let color = match shape {
        Shape::Text { color, .. }
        | Shape::MovingText { color, .. }
        | Shape::Icon { color, .. }
        | Shape::Bar { color, .. }
        | Shape::Pie { color, .. }
        | Shape::Ring { color, .. } => color,
        Shape::Group { shapes, .. } => {
            shapes.iter_mut().for_each(|shape| tint(shape, new));
            return;
        }
        Shape::Box { .. } | Shape::Image { .. } => return,
    };
    let alpha = color.get(7..9).filter(|_| new.len() == 7);
    *color = format!("{new}{}", alpha.unwrap_or_default());
}

fn tint_icons(shape: &mut Shape, new: &str) {
    match shape {
        Shape::Icon { .. } => tint(shape, new),
        Shape::Group { shapes, .. } => {
            shapes.iter_mut().for_each(|shape| tint_icons(shape, new));
        }
        _ => {}
    }
}

fn icon_shape(icon: &str, area: Area, color: &str) -> Shape {
    if is_picture(icon) {
        return Shape::Image {
            area,
            source: icon.into(),
            radius: 0.,
            opacity: 1.,
        };
    }
    Shape::Icon {
        area,
        name: icon.into(),
        color: color.into(),
    }
}

fn is_picture(icon: &str) -> bool {
    usrdeck_core::paths::is_path(icon) || icon.starts_with("data:") || icon.starts_with("image:")
}

fn text_shape(text: &str, area: Area, size: f32, color: &str, align: Align) -> Shape {
    Shape::Text {
        area,
        text: text.into(),
        size,
        color: color.into(),
        bold: true,
        mono: false,
        align,
    }
}

/// Where the letters of a line are, from top to bottom.
fn rows(shape: &Shape) -> Option<(f32, f32)> {
    match shape {
        Shape::Text { area, size, .. } | Shape::MovingText { area, size, .. } => {
            let middle = area.y + area.height / 2.;
            Some((middle - size * 0.4, middle + size * 0.4))
        }
        _ => None,
    }
}

fn on_key(
    shapes: &mut Vec<Shape>,
    title: Option<&str>,
    icon: Option<(&str, &str)>,
    color: &str,
    side: f32,
) {
    if title.is_none() && icon.is_none() {
        return;
    }
    let scale = side / KEY;
    let whole = Area {
        x: 0.,
        y: 0.,
        width: side,
        height: side,
    };
    let mut own_icon = None;
    if let Some(icon) = icon {
        // A picture of the action would hide the icon, or be hidden by it.
        shapes.retain(|shape| !matches!(shape, Shape::Icon { .. } | Shape::Image { .. }));
        own_icon = Some(icon);
    }
    let Some(title) = title else {
        // A text of the action in the middle would be under the icon, so it moves down.
        let middle = side * 0.25..side * 0.75;
        let hidden = |shape: &Shape| {
            rows(shape).is_some_and(|(top, bottom)| top < middle.end && bottom > middle.start)
        };
        let texts = shapes.iter().filter(|shape| is_text(shape)).count();
        let label = shapes.iter().position(hidden).filter(|_| texts == 1);
        let label = label.map(|at| shapes.remove(at));
        let (icon, tone) = own_icon.unwrap_or_default();
        let (area, text) = match &label {
            Some(Shape::Text { text, .. } | Shape::MovingText { text, .. }) => {
                let label = Label::new(text, side);
                (label.icon_area(side), Some(label))
            }
            _ => (centered(side, 68. * scale), None),
        };
        let area = if is_picture(icon) { whole } else { area };
        // Behind the texts and levels that the action drew.
        let at = after_boxes(shapes);
        shapes.insert(at, icon_shape(icon, area, tone));
        if let Some(text) = text {
            text.draw(shapes, color, side);
        }
        return;
    };

    if own_icon.is_none()
        && !shapes
            .iter()
            .any(|shape| !matches!(shape, Shape::Box { .. }))
    {
        alone(shapes, title, color, side);
        return;
    }
    let label = Label::new(title, side);
    let top = label.top(side);
    shapes.retain(|shape| rows(shape).is_none_or(|(_, bottom)| bottom <= top));
    let has_text = shapes.iter().any(is_text);
    if let Some((icon, tone)) = own_icon {
        let area = if is_picture(icon) {
            whole
        } else {
            label.icon_area(side)
        };
        let at = after_boxes(shapes);
        shapes.insert(at, icon_shape(icon, area, tone));
    } else if !has_text {
        // The icon of the action makes room.
        let mut icons = shapes.iter_mut().filter_map(|shape| match shape {
            Shape::Icon { area, .. } => Some(area),
            _ => None,
        });
        if let (Some(area), None) = (icons.next(), icons.next())
            && area.y + area.height > top
        {
            *area = label.icon_area(side);
        }
    }
    label.draw(shapes, color, side);
}

/// Boxes at the back belong to the background.
fn after_boxes(shapes: &[Shape]) -> usize {
    let is_box = |shape: &&Shape| matches!(shape, Shape::Box { .. });
    shapes.iter().take_while(is_box).count()
}

fn centered(side: f32, size: f32) -> Area {
    let start = (side - size) / 2.;
    Area {
        x: start,
        y: start,
        width: size,
        height: size,
    }
}

/// A title at the bottom of a key, in one or two lines.
struct Label {
    lines: Vec<String>,
    size: f32,
}

impl Label {
    fn new(title: &str, side: f32) -> Self {
        let scale = side / KEY;
        let width = side - 8. * scale;
        let one_line = !title.contains('\n');
        for size in [18., 17., 16., 15.] {
            let size = size * scale;
            if one_line && text_width(title, size, true, false) <= width {
                return Self {
                    lines: vec![title.into()],
                    size,
                };
            }
        }
        let size = 15. * scale;
        let mut lines = wrap(title, size, width);
        if lines.len() > 2 {
            // The ellipsis comes when it is drawn.
            let rest = lines.split_off(1).join(" ");
            lines.push(rest);
        }
        Self { lines, size }
    }

    fn line_height(&self) -> f32 {
        (self.size * 1.2).round()
    }

    fn top(&self, side: f32) -> f32 {
        side - 8. * side / KEY - self.line_height() * self.lines.len() as f32
    }

    /// The space above the title.
    fn icon_area(&self, side: f32) -> Area {
        let scale = side / KEY;
        let top = self.top(side);
        let size = (56. * scale).min(top - 14. * scale).max(1.);
        Area {
            x: (side - size) / 2.,
            y: ((top - size) / 2. + 3. * scale).round(),
            width: size,
            height: size,
        }
    }

    fn draw(&self, shapes: &mut Vec<Shape>, color: &str, side: f32) {
        let area = Area {
            x: 0.,
            y: self.top(side),
            width: side,
            height: side - self.top(side),
        };
        lines(shapes, &self.lines, area, self, color);
    }
}

fn lines(shapes: &mut Vec<Shape>, texts: &[String], area: Area, label: &Label, color: &str) {
    let margin = area.width * 4. / KEY;
    let height = label.line_height();
    for (at, line) in texts.iter().enumerate() {
        let area = Area {
            x: margin,
            y: area.y + at as f32 * height,
            width: area.width - 2. * margin,
            height,
        };
        shapes.push(text_shape(line, area, label.size, color, Align::Center));
    }
}

/// A title in the middle of an empty key, as large as it fits.
fn alone(shapes: &mut Vec<Shape>, title: &str, color: &str, side: f32) {
    let scale = side / KEY;
    let width = side - 12. * scale;
    let mut size = 0.;
    let mut wrapped = Vec::new();
    for try_size in [26., 24., 22., 20., 18., 16., 15.] {
        size = try_size * scale;
        wrapped = wrap(title, size, width);
        let fits = |line: &String| text_width(line, size, true, false) <= width;
        if wrapped.len() <= MAX_LINES && wrapped.iter().all(fits) {
            break;
        }
    }
    if wrapped.len() > MAX_LINES {
        let rest = wrapped.split_off(MAX_LINES - 1).join(" ");
        wrapped.push(rest);
    }
    let label = Label {
        lines: Vec::new(),
        size,
    };
    let height = label.line_height() * wrapped.len() as f32;
    let area = Area {
        x: 0.,
        y: ((side - height) / 2.).round(),
        width: side,
        height,
    };
    lines(shapes, &wrapped, area, &label, color);
}

/// Breaks between words. A word that is too long keeps a line for itself.
fn wrap(text: &str, size: f32, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    // Nobody can read more than this on a key.
    let short: String = text.chars().take(200).collect();
    for paragraph in short.lines() {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            let longer = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            if !line.is_empty() && text_width(&longer, size, true, false) > width {
                lines.push(std::mem::replace(&mut line, word.to_string()));
            } else {
                line = longer;
            }
        }
        lines.push(line);
    }
    lines
}

fn on_strip(
    shapes: &mut Vec<Shape>,
    title: Option<&str>,
    icon: Option<(&str, &str)>,
    color: &str,
    (width, height): (f32, f32),
) {
    let is_empty = !shapes
        .iter()
        .any(|shape| !matches!(shape, Shape::Box { .. }));
    if is_empty {
        with_icon_left(shapes, title, icon, color, (width, height));
        return;
    }
    if let Some((icon, tone)) = icon {
        let old = shapes
            .iter()
            .position(|shape| matches!(shape, Shape::Icon { .. }));
        let old = old.or_else(|| {
            shapes
                .iter()
                .position(|shape| matches!(shape, Shape::Image { .. }))
        });
        // A widget without an icon has no room for one.
        if let Some(at) = old
            && let Shape::Icon { area, .. } | Shape::Image { area, .. } = shapes[at]
        {
            shapes[at] = icon_shape(icon, area, tone);
        }
    }
    let Some(title) = title else {
        return;
    };
    // Digits of the same width are a clock or a level, not a name.
    let name = shapes.iter_mut().find_map(|shape| match shape {
        Shape::Text { text, mono, .. } if !*mono => Some(text),
        Shape::MovingText { text, .. } => Some(text),
        _ => None,
    });
    if let Some(name) = name {
        *name = title.into();
        return;
    }
    let area = Area {
        x: 8.,
        y: height * 0.04,
        width: (width - 16.).max(0.),
        height: height * 0.2,
    };
    let size = height * 0.15;
    shapes.push(text_shape(title, area, size, color, Align::Center));
}

/// For widgets that draw nothing, such as one that only starts a program.
fn with_icon_left(
    shapes: &mut Vec<Shape>,
    title: Option<&str>,
    icon: Option<(&str, &str)>,
    color: &str,
    (width, height): (f32, f32),
) {
    let size = height * 0.24;
    let side = (height * 0.56).min(width);
    let gap = height * 0.14;
    let title_width = title.map_or(0., |title| text_width(title, size, true, false));
    let icon_width = match (icon, title) {
        (None, _) => 0.,
        (Some(_), None) => side,
        (Some(_), Some(_)) => side + gap,
    };
    let start = ((width - icon_width - title_width) / 2.).max(gap.min((width - side) / 2.));
    if let Some((icon, tone)) = icon {
        let area = Area {
            x: start.round(),
            y: ((height - side) / 2.).round(),
            width: side,
            height: side,
        };
        shapes.push(icon_shape(icon, area, tone));
    }
    if let Some(title) = title {
        let area = Area {
            x: start + icon_width,
            y: 0.,
            width: (width - start - icon_width - 4.).max(0.),
            height,
        };
        shapes.push(text_shape(title, area, size, color, Align::Left));
    }
}

#[cfg(test)]
mod tests {
    use usrdeck_core::draw::Fill;

    use super::*;

    fn look(title: &str, icon: &str) -> Look {
        let some = |text: &str| (!text.is_empty()).then(|| text.to_string());
        Look {
            title: some(title),
            icon: some(icon),
            ..Look::default()
        }
    }

    fn text(text: &str, y: f32, mono: bool) -> Shape {
        let area = Area {
            x: 0.,
            y,
            width: 120.,
            height: 24.,
        };
        Shape::Text {
            area,
            text: text.into(),
            size: 20.,
            color: "#80808080".into(),
            bold: false,
            mono,
            align: Align::Center,
        }
    }

    fn icon(size: f32) -> Shape {
        icon_shape("ph:play", centered(120., size), WHITE)
    }

    fn drawing(shapes: Vec<Shape>) -> Drawing {
        Drawing {
            shapes,
            ..Drawing::default()
        }
    }

    fn texts(drawing: &Drawing) -> Vec<&str> {
        let texts = drawing.shapes.iter().filter_map(|shape| match shape {
            Shape::Text { text, .. } => Some(text.as_str()),
            _ => None,
        });
        texts.collect()
    }

    #[test]
    fn nothing_changes_without_a_look() {
        let old = drawing(vec![icon(100.), text("A", 48., false)]);
        assert_eq!(apply_look(old.clone(), &Look::default(), 120, 120), old);
        assert_eq!(apply_look(old.clone(), &Look::default(), 300, 100), old);
    }

    #[test]
    fn a_title_alone_wraps() {
        let new = |title: &str| apply_look(Drawing::default(), &look(title, ""), 120, 120);
        assert_eq!(texts(&new("Mute")), ["Mute"]);
        assert_eq!(
            texts(&new("Start recording now")),
            ["Start", "recording", "now"]
        );
        assert_eq!(texts(&new("One\nTwo")), ["One", "Two"]);
        assert_eq!(texts(&new("a b c d e f g h ".repeat(20).trim())).len(), 3);
        assert_eq!(texts(&new("  \n ")).len(), 0);
    }

    #[test]
    fn the_icon_is_above_the_title() {
        for title in ["Mute", "Starting soon and more"] {
            let new = apply_look(drawing(vec![]), &look(title, "ph:play"), 120, 120);
            let Shape::Icon { area, .. } = &new.shapes[0] else {
                panic!("no icon first");
            };
            let Shape::Text { area: text, .. } = &new.shapes[1] else {
                panic!("no title");
            };
            assert!(area.y > 0. && area.y + area.height <= text.y, "{title}");
            assert!(area.width > 40.);
        }
    }

    #[test]
    fn a_value_of_the_action_stays() {
        let old = drawing(vec![text("45%", 40., true), text("CPU", 92., false)]);
        let new = apply_look(old, &look("Load", ""), 120, 120);
        assert_eq!(texts(&new), ["45%", "Load"]);
    }

    #[test]
    fn the_icon_of_the_action_makes_room() {
        let new = apply_look(drawing(vec![icon(80.)]), &look("Play", ""), 120, 120);
        let Shape::Icon { area, .. } = &new.shapes[0] else {
            panic!("no icon");
        };
        assert!(area.y + area.height < 95.);
    }

    #[test]
    fn a_new_icon_moves_the_text_down() {
        let old = drawing(vec![icon(80.), text("Next", 48., false)]);
        let new = apply_look(old, &look("", "ph:skip-forward"), 120, 120);
        assert_eq!(new.shapes.len(), 2);
        assert_eq!(texts(&new), ["Next"]);
        assert!(rows(&new.shapes[1]).unwrap().0 > 80.);
    }

    #[test]
    fn colors_keep_their_transparency() {
        let look = Look {
            color: Some("#ff0000".into()),
            background: Some("#001122".into()),
            hide_title: true,
            title: Some("Gone".into()),
            ..Look::default()
        };
        let old = drawing(vec![text("A", 0., false), icon(20.)]);
        let new = apply_look(old, &look, 120, 120);
        assert_eq!(new.background.as_deref(), Some("#001122"));
        assert!(texts(&new).is_empty());
        let Shape::Icon { color, .. } = &new.shapes[0] else {
            panic!("no icon");
        };
        assert_eq!(color, "#ff0000");
        let mut shape = text("A", 0., false);
        tint(&mut shape, "#00ff00");
        assert!(matches!(shape, Shape::Text { color, .. } if color == "#00ff0080"));
    }

    #[test]
    fn a_fill_stays_on_an_own_background() {
        let fill = Fill {
            part: 0.5,
            color: "accent80".into(),
            invert: true,
        };
        let old = Drawing {
            fill: Some(fill.clone()),
            ..Drawing::default()
        };
        let look = Look {
            background: Some("#001122".into()),
            accent: Some("#ff0000".into()),
            color: Some("#ffffff".into()),
            ..look("Load", "")
        };
        let new = apply_look(old, &look, 200, 100);
        assert_eq!(new.background.as_deref(), Some("#001122"));
        let color = "#ff000080".into();
        assert_eq!(new.fill, Some(Fill { color, ..fill }));
        assert_eq!(texts(&new), ["Load"]);
    }

    #[test]
    fn an_action_can_place_the_look_itself() {
        let old = Drawing {
            has_look: true,
            ..drawing(vec![text("Own", 0., false), icon(20.)])
        };
        let look = Look {
            background: Some("#001122".into()),
            color: Some("#ff0000".into()),
            hide_title: true,
            font: Some("Cantarell".into()),
            ..look("Title", "ph:heart")
        };
        let new = apply_look(old, &look, 120, 120);
        assert_eq!(texts(&new), ["Own"]);
        assert_eq!(new.font.as_deref(), Some("Cantarell"));
        assert_eq!(new.background.as_deref(), Some("#001122"));
        let Shape::Icon { name, color, .. } = &new.shapes[1] else {
            panic!("no icon");
        };
        assert_eq!((name.as_str(), color.as_str()), ("ph:play", "#ff0000"));
    }

    #[test]
    fn another_icon_keeps_the_color_of_the_old_one() {
        let color = |new: &Drawing| {
            let mut colors = new.shapes.iter().filter_map(|shape| match shape {
                Shape::Icon { name, color, .. } if name == "ph:heart" => Some(color.clone()),
                _ => None,
            });
            colors.next().expect("the icon")
        };
        let on = Shape::Icon {
            area: centered(100., 40.),
            name: "ph:shuffle".into(),
            color: "accent".into(),
        };
        for (width, height) in [(120, 120), (200, 100)] {
            for title in ["", "Shuffle"] {
                let mut look = look(title, "ph:heart");
                look.accent = Some("#00ff00".into());
                let old = drawing(vec![on.clone()]);
                let new = apply_look(old.clone(), &look, width, height);
                assert_eq!(color(&new), "#00ff00");
                look.color = Some("#ff0000".into());
                assert_eq!(color(&apply_look(old, &look, width, height)), "#ff0000");
                look.color = None;
                let new = apply_look(drawing(vec![]), &look, width, height);
                assert_eq!(color(&new), WHITE);
            }
        }
    }

    #[test]
    fn icons_can_have_another_color_than_the_text() {
        let group = Shape::Group {
            area: centered(120., 100.),
            shapes: vec![text("7", 0., true), icon(20.)],
            stretch: 1.,
            middle: 0.,
        };
        for has_look in [false, true] {
            for color in [None, Some("#00ff00".to_string())] {
                let mut look = look("Title", "ph:heart");
                (look.color, look.icon_color) = (color.clone(), Some("#ff0000".into()));
                let mut old = drawing(vec![group.clone(), icon(30.)]);
                old.has_look = has_look;
                let mut colors = Vec::new();
                for mut shape in apply_look(old, &look, 200, 100).shapes {
                    let is_group = matches!(shape, Shape::Group { .. });
                    let is_icon = matches!(shape, Shape::Icon { .. });
                    shape.each_color(&mut |color| colors.push((is_group, is_icon, color.clone())));
                }
                let red = |one: &&(bool, bool, String)| one.2 == "#ff0000";
                assert_eq!(colors.iter().filter(red).count(), 2, "{colors:?}");
                assert!(colors.iter().filter(red).all(|one| one.0 || one.1));
                if color.is_some() {
                    // The text keeps its transparency.
                    assert!(colors.iter().any(|one| one.2.starts_with("#00ff00")));
                }
            }
        }
    }

    #[test]
    fn groups_get_the_color_too() {
        let group = Shape::Group {
            area: centered(120., 100.),
            shapes: vec![text("7", 0., true), icon(20.)],
            stretch: 1.,
            middle: 0.,
        };
        let look = Look {
            color: Some("#ff0000".into()),
            hide_title: true,
            ..Look::default()
        };
        let new = apply_look(drawing(vec![group]), &look, 120, 120);
        let Shape::Group { shapes, .. } = &new.shapes[0] else {
            panic!("no group");
        };
        assert!(matches!(&shapes[..], [Shape::Icon { color, .. }] if color == "#ff0000"));
    }

    #[test]
    fn on_the_strip_the_name_changes() {
        let old = drawing(vec![
            text("50%", 40., true),
            text("Music", 10., false),
            icon(20.),
        ]);
        let new = apply_look(old, &look("Songs", "ph:heart"), 200, 100);
        assert_eq!(texts(&new), ["50%", "Songs"]);
        assert!(matches!(&new.shapes[2], Shape::Icon { name, .. } if name == "ph:heart"));
        let new = apply_look(drawing(vec![]), &look("Songs", "ph:heart"), 200, 100);
        assert_eq!(new.shapes.len(), 2);
    }

    #[test]
    fn a_picture_of_the_user_can_be_the_icon() {
        let name = "image:0123456789abcdef0123456789abcdef";
        let new = apply_look(drawing(vec![icon(20.)]), &look("", name), 120, 120);
        let [Shape::Image { source, area, .. }] = &new.shapes[..] else {
            panic!("no picture");
        };
        assert_eq!((source.as_str(), area.width), (name, 120.));
    }

    #[test]
    fn odd_sizes_do_not_panic() {
        for size in [(0, 0), (1, 1), (1, 100), (100, 1), (5000, 5000)] {
            for look in [
                look("Title", "ph:play"),
                look("Title", ""),
                look("", "/a.png"),
            ] {
                apply_look(drawing(vec![text("A", 0., true)]), &look, size.0, size.1);
            }
        }
    }
}
