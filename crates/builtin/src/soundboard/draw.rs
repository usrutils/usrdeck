// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! How sounds look on keys and on the strip.

use std::time::Duration;

use usrdeck_core::draw::{Area, Shape};

use crate::dress::{Level, Long, Progress, Shows};
use crate::pen::{ACCENT, DANGER, MUTED, Pen, TEXT, area, size};

/// One sound.
pub struct Picture<'a> {
    pub name: &'a str,
    pub hides_name: bool,
    /// Something is wrong, in a few words.
    pub problem: Option<&'a str>,
    pub is_playing: bool,
    /// From 0 to 1, if somebody knows.
    pub part: Option<f32>,
    pub left: Option<Duration>,
    pub is_cover: bool,
}

fn is_image(icon: &str) -> bool {
    usrdeck_core::paths::is_path(icon) || icon.starts_with("data:") || icon.starts_with("image:")
}

pub fn clock(time: Duration) -> String {
    let seconds = time.as_secs_f64().ceil() as u64;
    match seconds / 3600 {
        0 => format!("{}:{:02}", seconds / 60, seconds % 60),
        hours => format!("{hours}:{:02}:{:02}", seconds / 60 % 60, seconds % 60),
    }
}

pub fn sound(pen: &mut Pen, picture: &Picture) {
    pen.drawing.has_look = true;
    let is_key = pen.height >= 110.0;
    let own = pen.dress.icon.clone();
    let cover = own.filter(|icon| picture.is_cover && is_image(icon) && picture.problem.is_none());
    let color = match picture {
        Picture {
            problem: Some(_), ..
        } => DANGER,
        Picture {
            is_playing: true, ..
        } => ACCENT,
        _ => TEXT,
    };
    let part = picture.part.filter(|_| picture.is_playing);
    if let (Some(part), Progress::Background) = (part, pen.dress.progress) {
        pen.flood(part, ACCENT);
    }
    let has_name = !picture.hides_name && pen.dress.shows != Shows::Icon;
    let name = picture.name.to_owned();
    if is_key {
        on_key(pen, picture, &name, cover, has_name, color, part);
    } else {
        on_strip(pen, picture, &name, cover, has_name, color, part);
    }
}

fn lines(pen: &mut Pen, at: Area, text: &str, letters: f32, color: &str, is_left: bool) {
    let style = size(letters).bold().color(color);
    let style = if is_left { style } else { style.center() };
    match pen.dress.long {
        Long::Scroll => pen.long_text(at, text, style),
        Long::Shorten | Long::Smaller => pen.small_text(at, text, style),
    }
}

fn on_key(
    pen: &mut Pen,
    picture: &Picture,
    name: &str,
    cover: Option<String>,
    has_name: bool,
    color: &str,
    part: Option<f32>,
) {
    let below = picture.problem.unwrap_or(name);
    let has_line = has_name || picture.problem.is_some();
    if let Some(cover) = cover {
        pen.image(area(0.0, 0.0, 120.0, 120.0), cover, 0.0);
        if has_line {
            pen.fill(area(0.0, 74.0, 120.0, 46.0), "#000000b0", 0.0);
        }
        if picture.is_playing {
            pen.fill(
                area(0.0, 0.0, 120.0, if has_line { 74.0 } else { 120.0 }),
                "#00000070",
                0.0,
            );
            middle(pen, picture, area(38.0, 16.0, 44.0, 44.0), color, part);
        }
    } else if has_line || picture.is_playing {
        middle(pen, picture, area(37.0, 14.0, 46.0, 46.0), color, part);
    } else {
        middle(pen, picture, area(30.0, 30.0, 60.0, 60.0), color, part);
    }
    if has_line {
        let color = if picture.problem.is_some() {
            DANGER
        } else {
            TEXT
        };
        lines(pen, area(5.0, 68.0, 110.0, 34.0), below, 16.0, color, false);
    }
    if let (Some(part), Progress::Bar) = (part, pen.dress.progress) {
        let color = pen.dress.tone(ACCENT);
        pen.bar(area(14.0, 107.0, 92.0, 6.0), part, &color);
    }
}

/// The icon, a pie or the time that is left.
fn middle(pen: &mut Pen, picture: &Picture, at: Area, color: &str, part: Option<f32>) {
    if let Some(left) = picture.left.filter(|_| picture.is_playing) {
        let text = clock(left);
        let letters = if text.len() > 4 { 22.0 } else { 30.0 };
        let line = area(4.0, at.y, 112.0, at.height);
        let place = if pen.height >= 110.0 { line } else { at };
        pen.text(place, text, size(letters).digits().center().color(TEXT));
        return;
    }
    if let (Some(part), Progress::Pie) = (part, pen.dress.progress) {
        pen.pie(at, part, ACCENT);
        return;
    }
    let icon = match picture.problem {
        Some(_) => "warning",
        None => "speaker-high",
    };
    symbol(pen, at, icon, color, picture.problem.is_some());
}

fn symbol(pen: &mut Pen, at: Area, icon: &str, color: &str, is_problem: bool) {
    match pen.dress.icon.clone().filter(|_| !is_problem) {
        None => pen.icon(at, icon, color),
        Some(own) if is_image(&own) => pen.image(at, own, 6.0),
        Some(name) => pen.drawing.shapes.push(Shape::Icon {
            area: at,
            name,
            color: color.into(),
        }),
    }
}

fn on_strip(
    pen: &mut Pen,
    picture: &Picture,
    name: &str,
    cover: Option<String>,
    has_name: bool,
    color: &str,
    part: Option<f32>,
) {
    let below = picture.problem.unwrap_or(name);
    let has_line = has_name || picture.problem.is_some();
    let side = if pen.width < 150.0 { 34.0 } else { 44.0 };
    if pen.width < 150.0 || !has_line {
        let y = if has_line { 10.0 } else { (92.0 - side) / 2.0 };
        let at = area((pen.width - side) / 2.0, y, side, side);
        middle(pen, picture, at, color, part);
        if has_line {
            let line = area(5.0, 48.0, pen.width - 10.0, 34.0);
            lines(pen, line, below, 15.0, TEXT, false);
        }
    } else {
        let at = area(14.0, 24.0, side, side);
        match cover {
            Some(cover) => pen.image(area(0.0, 0.0, 100.0, 100.0), cover, 0.0),
            None => middle(pen, picture, at, color, part),
        }
        let start = if cover_is_wide(pen) {
            112.0
        } else {
            14.0 + side + 12.0
        };
        let mut room = pen.width - start - 12.0;
        if let Some(left) = picture
            .left
            .filter(|_| picture.is_playing && pen.width >= 300.0)
        {
            let time = area(pen.width - 92.0, 30.0, 80.0, 32.0);
            pen.text(time, clock(left), size(24.0).digits().right().color(MUTED));
            room -= 92.0;
        }
        let line = area(start, 26.0, room, 40.0);
        let color = if picture.problem.is_some() {
            DANGER
        } else {
            TEXT
        };
        lines(pen, line, below, 20.0, color, true);
    }
    if let (Some(part), Progress::Bar) = (part, pen.dress.progress) {
        let color = pen.dress.tone(ACCENT);
        pen.bar(area(14.0, 86.0, pen.width - 28.0, 6.0), part, &color);
    }
}

/// Whether a cover was drawn already, at the left end.
fn cover_is_wide(pen: &Pen) -> bool {
    matches!(pen.drawing.shapes.last(), Some(Shape::Image { area, .. }) if area.width == 100.0)
}

pub fn volume(pen: &mut Pen, name: &str, percent: f64, problem: Option<&str>) {
    if let Some(problem) = problem {
        let picture = Picture {
            name,
            hides_name: false,
            problem: Some(problem),
            is_playing: false,
            part: None,
            left: None,
            is_cover: false,
        };
        sound(pen, &picture);
        return;
    }
    let icon = match percent {
        0.0 => "speaker-simple-slash",
        ..50.0 => "speaker-simple-low",
        _ => "speaker-simple-high",
    };
    pen.level(&Level {
        icon,
        name,
        value: &format!("{}", percent.round()),
        unit: "%",
        part: (percent / 100.0) as f32,
        color: ACCENT,
        off: percent == 0.0,
        ..Level::default()
    });
}
