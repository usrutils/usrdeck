// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The clock of a deck that nobody uses.

use jiff::ZonedDateTime;
use usrdeck_core::draw::Drawing;
use usrdeck_core::signal::DigitAnimation;
use usrdeck_core::units::TimeStyle;

use crate::pen::{ACCENT, MUTED, Pen, TEXT, area, size};
use crate::signal;

/// All of it in one picture.
pub fn clock(time: &ZonedDateTime, style: TimeStyle, size: (u32, u32)) -> Drawing {
    signal::face([time, time], style, DigitAnimation::None, None, size)
}

/// On so many keys next to each other, each as large as it gets. With one key it is `clock`.
pub fn on_keys(time: &ZonedDateTime, style: TimeStyle, keys: u8, side: u32) -> Vec<Drawing> {
    let hour = if style.twelve {
        (time.hour() + 11) % 12 + 1
    } else {
        time.hour()
    };
    let hours = if style.twelve {
        format!("{hour:>2}")
    } else {
        format!("{hour:02}")
    };
    let minutes = format!("{:02}", time.minute());
    let mut texts: Vec<(&str, &str)> = Vec::new();
    match keys {
        0 => {}
        1 => return vec![clock(time, style, (side, side))],
        2 | 3 => {
            texts.push((hours.trim(), TEXT));
            if keys == 3 {
                texts.push((":", MUTED));
            }
            texts.push((&minutes, ACCENT));
        }
        _ => {
            texts.extend([(&hours[..1], TEXT), (&hours[1..], TEXT)]);
            if keys > 4 {
                texts.push((":", MUTED));
            }
            texts.extend([(&minutes[..1], ACCENT), (&minutes[1..], ACCENT)]);
        }
    }
    // Two digits next to each other, or one that fills the height.
    let large = if keys < 4 { 0.72 } else { 1.04 };
    let draw = |(text, color): (&str, &str)| {
        let mut pen = Pen::new(side, side);
        let place = area(0.0, 0.0, pen.width, pen.height);
        let style = size(large * side as f32).digits().center().color(color);
        if !text.trim().is_empty() {
            pen.text(place, text, style);
        }
        pen.finish()
    };
    texts.into_iter().map(draw).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pen::tests::{check, save};
    use usrdeck_core::draw::Shape;

    #[test]
    fn it_fits_on_every_number_of_keys() {
        let written = |time: &str, twelve, keys| {
            let time = time.parse().unwrap();
            let style = TimeStyle {
                twelve,
                first_day: 0,
            };
            let drawings = on_keys(&time, style, keys, 96);
            let text = drawings.iter().enumerate().map(|(key, drawing)| {
                if !drawing.shapes.is_empty() {
                    check(drawing, 96, 96);
                }
                save(drawing, &format!("standby-{keys}-{key}"), 96, 96);
                let shapes = drawing.shapes.iter();
                let texts = shapes.map(|shape| match shape {
                    Shape::Text { text, .. } => text.trim(),
                    _ => panic!("only texts"),
                });
                texts.collect::<Vec<_>>().join("/")
            });
            text.collect::<Vec<_>>()
        };
        let evening = "2026-12-27T22:05[UTC]";
        assert_eq!(written(evening, false, 5), ["2", "2", ":", "0", "5"]);
        assert_eq!(written(evening, false, 4), ["2", "2", "0", "5"]);
        assert_eq!(written(evening, false, 3), ["22", ":", "05"]);
        assert_eq!(written(evening, true, 1), ["10/05/PM"]);
        let morning = "2026-12-27T08:05[UTC]";
        assert_eq!(written(morning, true, 4), ["", "8", "0", "5"]);
        assert_eq!(written(morning, true, 2), ["8", "05"]);
        assert!(written(morning, true, 0).is_empty());
    }
}
