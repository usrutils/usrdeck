// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A notification as the deck shows it.

use usrdeck_core::draw::{Area, Drawing};

use crate::pen::{MUTED, Pen, area, measure, size};

/// Nobody reads more than this in a few seconds.
const LETTERS: usize = 300;

pub struct Message<'a> {
    pub app: &'a str,
    /// Empty: only the app is shown.
    pub title: &'a str,
    pub text: &'a str,
    pub has_picture: bool,
}

/// The texts, and the place for the picture. Without a picture there is a bell.
pub fn face(message: &Message, (width, height): (u32, u32)) -> (Drawing, Area) {
    let mut pen = Pen::new(width, height);
    let picture = if width > height * 2 {
        on_a_strip(&mut pen, message)
    } else {
        on_a_key(&mut pen, message)
    };
    if !message.has_picture {
        let less = picture.width * 0.15;
        let bell = area(
            picture.x + less,
            picture.y + less,
            picture.width - 2.0 * less,
            picture.height - 2.0 * less,
        );
        pen.icon(bell, "bell", MUTED);
    }
    (pen.finish(), picture)
}

fn on_a_strip(pen: &mut Pen, message: &Message) -> Area {
    let (width, height) = (pen.width, pen.height);
    let gap = (height * 0.14).round();
    let side = height - 2.0 * gap;
    let picture = area(gap, gap, side, side);
    let left = 2.5 * gap + side;
    let room = width - left - gap;
    if message.title.is_empty() {
        let style = size(height * 0.3).bold();
        pen.text(area(left, 0.0, room, height), message.app, style);
        return picture;
    }
    // A small strip has room for one line below the title.
    let (large, small, most) = if height < 80.0 {
        (height * 0.31, height * 0.27, 1)
    } else {
        (height * 0.25, height * 0.2, 2)
    };
    let lines = wrap(message.text, small, room, most);
    let (first, line) = (large * 1.3, small * 1.25);
    let mut y = (height - first - line * lines.len() as f32) / 2.0;
    let app = measure(message.app, small, false) + 2.0;
    // The title is more important than a long name.
    let app = if app > room * 0.35 { 0.0 } else { app };
    if app > 0.0 {
        let place = area(left + room - app, y, app, first);
        pen.text(place, message.app, size(small).right().color(MUTED));
    }
    let title = area(left, y, room - app - gap, first);
    pen.text(title, message.title, size(large).bold());
    y += first;
    for text in lines {
        pen.text(area(left, y, room, line), text, size(small));
        y += line;
    }
    picture
}

/// The picture over one line.
fn on_a_key(pen: &mut Pen, message: &Message) -> Area {
    let side = f32::min(pen.width, pen.height);
    let picture = side * 0.54;
    let text = if message.title.is_empty() {
        message.app
    } else {
        message.title
    };
    let place = area(side * 0.05, side * 0.7, side * 0.9, side * 0.2);
    pen.text(place, text, size(side * 0.145).bold().center());
    area((side - picture) / 2.0, side * 0.1, picture, picture)
}

/// Breaks between words. The last line gets all of the rest and is cut where it is drawn.
fn wrap(text: &str, size: f32, width: f32, most: usize) -> Vec<String> {
    let short: String = text.chars().take(LETTERS).collect();
    let mut lines: Vec<String> = Vec::new();
    for word in short.split_whitespace() {
        let is_last = lines.len() == most;
        match lines.last_mut() {
            Some(line) if is_last || measure(&format!("{line} {word}"), size, false) <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.into()),
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use usrdeck_core::draw::Shape;

    fn texts(message: &Message, size: (u32, u32)) -> Vec<String> {
        let (drawing, picture) = face(message, size);
        assert!(picture.x >= 0.0 && picture.y + picture.height <= size.1 as f32);
        let mut texts = Vec::new();
        for shape in drawing.shapes {
            if let Shape::Text { area, text, .. } = shape {
                assert!(area.x >= 0.0 && area.x + area.width <= size.0 as f32 + 0.1);
                assert!(area.y >= 0.0 && area.y + area.height <= size.1 as f32 + 0.1);
                texts.push(text);
            }
        }
        texts
    }

    #[test]
    fn a_long_text_has_two_lines() {
        let text = "word ".repeat(100);
        let mut message = Message {
            app: "Mail",
            title: "News",
            text: &text,
            has_picture: true,
        };
        for (size, lines) in [((800, 100), 2), ((1200, 100), 2), ((248, 58), 1)] {
            let all = texts(&message, size);
            assert_eq!(all.len(), 2 + lines, "{size:?} {all:?}");
        }
        message.text = "";
        assert_eq!(texts(&message, (800, 100)), ["Mail", "News"]);
        assert_eq!(texts(&message, (120, 120)), ["News"]);
    }

    #[test]
    fn only_the_app_when_the_rest_is_private() {
        let message = Message {
            app: "Mail",
            title: "",
            text: "",
            has_picture: false,
        };
        for size in [(800, 100), (248, 58), (72, 72)] {
            assert_eq!(texts(&message, size), ["Mail"]);
        }
    }

    #[test]
    fn words_stay_whole() {
        assert_eq!(wrap("one two", 10.0, 500.0, 2), ["one two"]);
        let all = wrap("one two three four", 10.0, 45.0, 2);
        assert_eq!(all.len(), 2);
        assert_eq!(all.join(" "), "one two three four");
        assert!(wrap(" \n ", 10.0, 45.0, 2).is_empty());
    }
}
