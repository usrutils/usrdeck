// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The widget with the voice channel: its name, the people in it, and two icons to tap.

use usrdeck_builtin::pen::{ACCENT, DANGER, FAINT, MUTED, Pen, RAISED, TEXT, area, measure, size};

use crate::state::{Person, State, Voice};

/// The icons at the right, one above the other.
const SIDE: f32 = 56.0;
const LINE: f32 = 28.0;
const COLUMN: f32 = 130.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Mute,
    Deafen,
}

pub fn button(width: u32, x: u32, y: u32) -> Option<Button> {
    if (x as f32) < width as f32 - SIDE {
        return None;
    }
    Some(if y < 50 { Button::Mute } else { Button::Deafen })
}

pub fn draw(pen: &mut Pen, has_people: bool, state: &State, now: &Voice) {
    let x = pen.width - SIDE;
    let mut icon = |y, on, off, is_off: bool| {
        pen.fill(area(x, y, SIDE - 4.0, 44.0), RAISED, 8.0);
        let (name, color) = if is_off { (off, DANGER) } else { (on, TEXT) };
        pen.icon(area(x + 12.0, y + 8.0, 28.0, 28.0), name, color);
    };
    icon(4.0, "microphone", "microphone-slash", now.is_silent());
    icon(52.0, "headphones", "speaker-slash", now.deaf);
    let room = x - 20.0;
    // Below this no name can be read.
    if room < 80.0 {
        return;
    }
    let Some(channel) = &state.channel else {
        pen.name(area(12.0, 26.0, room, 24.0), "Discord", size(17.0).bold());
        pen.text(
            area(12.0, 50.0, room, 22.0),
            "No call",
            size(15.0).color(MUTED),
        );
        return;
    };
    let people = &channel.people;
    let columns = (room / COLUMN).floor().max(1.0);
    let places = 2 * columns as usize;
    if !has_people || people.is_empty() {
        let count = match people.len() {
            1 => "1 person".to_string(),
            count => format!("{count} people"),
        };
        pen.name(
            area(12.0, 26.0, room, 24.0),
            &channel.name,
            size(17.0).bold(),
        );
        pen.text(area(12.0, 50.0, room, 22.0), count, size(15.0).color(MUTED));
        return;
    }
    let count = people.len().to_string();
    let digits = measure(&count, 15.0, true) + 4.0;
    let title = area(12.0, 6.0, room - digits - 6.0, 24.0);
    pen.name(title, &channel.name, size(17.0).bold());
    let end = area(12.0 + room - digits, 6.0, digits, 24.0);
    pen.text(end, count, size(15.0).bold().color(MUTED).right());

    let mut shown: Vec<&Person> = people.iter().collect();
    let hidden = shown.len().saturating_sub(places);
    if hidden > 0 {
        // Those who speak are always there. The others keep their order.
        shown.sort_by_key(|person| !person.speaks);
        shown.truncate(places - 1);
    }
    let width = room / columns;
    let place = |number: usize| {
        let (column, line) = (number % columns as usize, number / columns as usize);
        let (x, y) = (12.0 + column as f32 * width, 36.0 + line as f32 * LINE);
        area(x, y, width - 8.0, LINE - 4.0)
    };
    for (number, person) in shown.iter().enumerate() {
        let at = place(number);
        let middle = at.y + at.height / 2.0;
        match (person.speaks, person.muted, person.deaf) {
            (true, ..) => pen.fill(area(at.x + 3.0, middle - 5.0, 10.0, 10.0), ACCENT, 5.0),
            (_, _, true) => {
                pen.icon(
                    area(at.x, middle - 8.0, 16.0, 16.0),
                    "speaker-slash",
                    DANGER,
                );
            }
            (_, true, _) => {
                pen.icon(
                    area(at.x, middle - 8.0, 16.0, 16.0),
                    "microphone-slash",
                    DANGER,
                );
            }
            _ => pen.fill(area(at.x + 3.0, middle - 5.0, 10.0, 10.0), FAINT, 5.0),
        }
        let name = area(at.x + 22.0, at.y, at.width - 22.0, at.height);
        let color = if person.speaks { TEXT } else { MUTED };
        pen.text(name, person.name.as_str(), size(15.0).color(color));
    }
    if hidden > 0 {
        let more = format!("and {} more", people.len() - shown.len());
        pen.text(place(places - 1), more, size(15.0).color(MUTED));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taps_find_the_icons() {
        assert_eq!(button(400, 10, 10), None);
        assert_eq!(button(400, 343, 10), None);
        assert_eq!(button(400, 350, 49), Some(Button::Mute));
        assert_eq!(button(400, 399, 50), Some(Button::Deafen));
    }
}
