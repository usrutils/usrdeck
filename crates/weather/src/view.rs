// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The settings of the action, and what it draws.

use jiff::Timestamp;
use jiff::tz::{Offset, TimeZone};
use usrdeck_builtin::dress::{self, Shows};
use usrdeck_builtin::pen::{ACCENT, MUTED, Pen, Style, TEXT, YELLOW, area, measure, size};
use usrdeck_builtin::{change, fields};
use usrdeck_core::action::{ActionInfo, Choice, Field, Search};
use usrdeck_core::draw::Area;
use usrdeck_core::units::{Rain, Temperature, Units, Wind};

use crate::report::{Now, Report};

pub const ACTION: &str = "weather/weather";
pub const CREDIT: &str = "Weather data by Open-Meteo.com";
/// Below this chance nobody needs to think about rain.
const LIKELY: f32 = 5.0;
const FEELS: &str = "thermometer-simple";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Now,
    Hours,
    Days,
}

pub const VIEWS: [View; 3] = [View::Now, View::Hours, View::Days];

impl View {
    pub fn id(self) -> &'static str {
        match self {
            Self::Now => "now",
            Self::Hours => "hours",
            Self::Days => "days",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Now => "Now",
            Self::Hours => "The next hours",
            Self::Days => "The next days",
        }
    }
}

/// Below the places that were found.
pub fn note_of_search(is_usual: bool) -> &'static str {
    if is_usual {
        "Open-Meteo, names by GeoNames, CC BY 4.0"
    } else {
        "Your weather server does this search"
    }
}

/// The same in a widget and in the settings of the plugin. `used` are places that somebody chose
/// already.
pub fn place_field(used: Vec<Choice>, old_text: Option<&str>, note: &str) -> Field {
    let search = Search {
        placeholder: "Search for a town…".into(),
        icon: "ph-bold:map-pin".into(),
        help_label: "How to enter a place".into(),
        old_text: old_text.map(Into::into),
    };
    let field = fields::search("place", "Place", used, search);
    fields::help(fields::note(field, note), "weather/#choose-a-place")
}

/// Rain and snow over the deck, in the settings of the plugin.
pub fn sky_field(is_usual: bool) -> Field {
    let server = if is_usual {
        "Open-Meteo"
    } else {
        "your weather server"
    };
    let note = format!(
        "When it rains or snows at your place, a little of it falls over the pictures. The weather \
         is then fetched every 15 minutes from {server}, also without a weather item on the deck."
    );
    let field = fields::switch("sky", "Rain and snow on the deck", false);
    let field = fields::needs(fields::note(field, &note), "place");
    fields::help(field, "weather/#rain-and-snow")
}

/// `chosen` is the name of the place in the settings of the plugin.
pub fn info(used: Vec<Choice>, chosen: Option<&str>, note: &str) -> ActionInfo {
    let mut show: Vec<(&str, &str)> = VIEWS.iter().map(|one| (one.id(), one.label())).collect();
    show.push(("turns", "Several in turn"));
    let usual = chosen.map(|name| Choice {
        value: "".into(),
        label: format!("As in the plugin: {name}"),
        note: String::new(),
    });
    let places = usual.into_iter().chain(used).collect();
    let clock = [
        ("system", "Like the system"),
        ("24", "24 hours"),
        ("12", "12 hours"),
    ];
    let mut settings = vec![
        place_field(places, Some("search"), note),
        fields::note(
            fields::choice("show", "Show", &show),
            "A press, a tap or the dial shows the others for a while",
        ),
        dress::label_field(),
        dress::long_field(),
        fields::note(
            fields::switch("unit", "Show unit", false),
            "Beside the temperature of now",
        ),
        fields::number("step", "Hours between two columns", 1, (1, 6, 1)),
    ];
    for view in VIEWS {
        let field = fields::switch(&format!("turn-{}", view.id()), view.label(), true);
        settings.push(fields::note(field, "For several in turn"));
    }
    settings.push(fields::note(
        fields::number("seconds", "Seconds for each", 10, (0, 600, 1)),
        "For several in turn. 0 changes only with a press, a tap or the dial.",
    ));
    settings.push(change::field());
    settings.push(fields::advanced(fields::choice("clock", "Time", &clock)));
    settings.push(fields::advanced(fields::note(
        fields::color("progress_color", "Color of the rain", ""),
        "Empty for the accent color",
    )));
    let note = format!("The weather now, in the next hours and on the next days. {CREDIT}");
    ActionInfo {
        width: 400,
        help: Some("https://deck.usrutils.org/guide/weather/".into()),
        ..fields::action(
            ACTION,
            "Weather",
            "Weather",
            "cloud-sun",
            fields::ALL,
            &note,
            settings,
        )
    }
}

pub struct Scene<'a> {
    /// Its name.
    pub place: &'a str,
    pub report: &'a Report,
    pub time: i64,
    pub twelve: bool,
    pub unit: bool,
    /// Hours between two columns.
    pub step: usize,
}

/// Of a code of the World Meteorological Organization.
fn icon(code: u8, is_day: bool) -> &'static str {
    match (code, is_day) {
        (0 | 1, true) => "sun",
        (0 | 1, false) => "moon",
        (2, true) => "cloud-sun",
        (2, false) => "cloud-moon",
        (45 | 48, _) => "cloud-fog",
        (51..=67 | 80..=82, _) => "cloud-rain",
        (71..=77 | 85 | 86, _) => "cloud-snow",
        (95..=99, _) => "cloud-lightning",
        _ => "cloud",
    }
}

fn icon_color(icon: &str) -> &'static str {
    if icon == "sun" { YELLOW } else { TEXT }
}

/// Without `-0`.
fn whole(value: f32) -> String {
    let value = value.round() as i32;
    if value < 0 {
        format!("\u{2212}{}", value.unsigned_abs())
    } else {
        value.to_string()
    }
}

fn degrees(celsius: f32, units: Units) -> String {
    let value = match units.temperature {
        Temperature::Fahrenheit => celsius * 1.8 + 32.0,
        _ => celsius,
    };
    format!("{}°", whole(value))
}

fn wind(speed: f32, units: Units) -> String {
    let (factor, unit) = match units.wind {
        Wind::Mph => (1.609_344, "mph"),
        Wind::Ms => (3.6, "m/s"),
        Wind::Knots => (1.852, "kn"),
        _ => (1.0, "km/h"),
    };
    format!("{} {unit}", whole(speed / factor))
}

fn rain(millimeters: f32, units: Units) -> String {
    match units.rain {
        Rain::Inch if millimeters < 0.13 => "0 in".into(),
        Rain::Inch => format!("{:.2} in", millimeters / 25.4),
        _ if millimeters < 0.05 => "0 mm".into(),
        _ if millimeters < 9.95 => format!("{millimeters:.1} mm"),
        _ => format!("{millimeters:.0} mm"),
    }
}

/// The minus is wider than most signs.
fn width_of(text: &str, size: f32, bold: bool) -> f32 {
    let minus = text.matches('\u{2212}').count() as f32;
    measure(text, size, bold) + minus * 0.17 * size
}

/// Smaller letters for a text that would not fit.
fn fitting<'a>(text: &str, width: f32, style: Style<'a>) -> Style<'a> {
    let needs = width_of(text, 1.0, style.bold).max(0.1);
    let letters = f32::min(style.size, width * 0.97 / needs);
    Style {
        size: letters,
        ..style
    }
}

struct Detail {
    icon: &'static str,
    text: String,
    color: String,
}

/// One hour or one day.
struct Column {
    head: String,
    /// Where there is little room.
    short: String,
    icon: &'static str,
    main: String,
    /// The low of a day.
    second: Option<String>,
    chance: String,
    amount: String,
}

impl Scene<'_> {
    fn zone(&self) -> TimeZone {
        TimeZone::get(&self.report.zone).unwrap_or_else(|_| {
            let offset = Offset::from_seconds(self.report.offset);
            offset.map_or(TimeZone::UTC, TimeZone::fixed)
        })
    }

    /// `14:00` or `2 PM`
    fn clock(&self, time: i64, zone: &TimeZone) -> String {
        let Ok(time) = Timestamp::from_second(time) else {
            return String::new();
        };
        let time = zone.to_datetime(time);
        // Some zones are half an hour off.
        let format = match (self.twelve, time.minute()) {
            (false, _) => "%H:%M",
            (true, 0) => "%-I %p",
            (true, _) => "%-I:%M",
        };
        time.strftime(format).to_string()
    }

    fn heat(&self, celsius: f32, units: Units) -> String {
        let unit = match (self.unit, units.temperature) {
            (false, _) => "",
            (true, Temperature::Fahrenheit) => "F",
            (true, _) => "C",
        };
        degrees(celsius, units) + unit
    }

    fn details(&self, pen: &Pen, now: &Now) -> Vec<Detail> {
        let today = self.report.today(self.time);
        let muted = |icon, text| Detail {
            icon,
            text,
            color: MUTED.into(),
        };
        let mut all = Vec::new();
        if let Some(chance) = today.and_then(|day| day.chance) {
            let mut detail = muted("umbrella", format!("{chance:.0} %"));
            if chance >= LIKELY {
                detail.color = pen.dress.tone(ACCENT);
            }
            all.push(detail);
        }
        if let Some(speed) = now.wind {
            all.push(muted("wind", wind(speed, pen.units)));
        }
        if let Some(feels) = now.feels {
            let text = degrees(feels, pen.units);
            all.push(muted(FEELS, text));
        }
        if let Some(amount) = today.and_then(|day| day.rain) {
            all.push(muted("drop", rain(amount, pen.units)));
        }
        all
    }

    fn hours(&self, units: Units) -> Vec<Column> {
        let zone = self.zone();
        let hours = self.report.hours(self.time).step_by(self.step.max(1));
        let hours = hours.map(|hour| {
            let head = self.clock(hour.time, &zone);
            Column {
                short: head.trim_end_matches(":00").into(),
                head,
                icon: icon(hour.code, hour.is_day),
                main: degrees(hour.heat, units),
                second: None,
                chance: likely(hour.chance),
                amount: String::new(),
            }
        });
        hours.collect()
    }

    fn days(&self, units: Units) -> Vec<Column> {
        let zone = self.zone();
        let days = self.report.days(self.time).map(|day| {
            // In the middle of the day, for the days when the clocks change.
            let noon = Timestamp::from_second(day.time + 12 * 60 * 60);
            let name = noon.map(|noon| zone.to_datetime(noon).strftime("%a").to_string());
            let name = name.unwrap_or_default();
            let amount = day.rain.filter(|amount| *amount >= 0.1);
            Column {
                head: if day.time <= self.time {
                    "Today".into()
                } else {
                    name.clone()
                },
                short: name,
                icon: icon(day.code, true),
                main: degrees(day.high, units),
                second: Some(degrees(day.low, units)),
                chance: likely(day.chance),
                amount: amount.map(|one| rain(one, units)).unwrap_or_default(),
            }
        });
        days.collect()
    }
}

fn likely(chance: Option<f32>) -> String {
    let chance = chance.filter(|chance| *chance >= LIKELY);
    chance
        .map(|chance| format!("{chance:.0} %"))
        .unwrap_or_default()
}

pub fn draw(pen: &mut Pen, view: View, scene: &Scene) {
    // One title and one icon cannot stand for several hours or days.
    pen.drawing.has_look = true;
    let is_key = pen.height >= 110.0;
    let columns = match view {
        View::Now if is_key => return now_on_key(pen, scene),
        View::Now => return now_on_strip(pen, scene),
        View::Hours => scene.hours(pen.units),
        View::Days => scene.days(pen.units),
    };
    let age = scene.report.age(scene.time);
    if columns.is_empty() {
        // An old answer at the end of its time.
        notice(pen, "cloud-slash", "No forecast");
    } else if is_key {
        rows(pen, &columns, age);
    } else {
        row(pen, &columns, age);
    }
}

/// The name of the place, or how old the values are.
fn title(pen: &mut Pen, at: Area, scene: &Scene, style: Style) {
    match scene.report.age(scene.time) {
        Some(age) => {
            let style = fitting(&age, at.width, style.color(YELLOW));
            pen.text(at, age, style);
        }
        None => pen.name(at, scene.place, style),
    }
}

/// Between high and low, for a text size of 1.
const GAP: f32 = 0.45;

fn range_width(high: &str, low: &str) -> f32 {
    width_of(high, 1.0, true) + GAP + width_of(low, 1.0, true)
}

/// High and low of a day, in the middle of the area.
fn range(pen: &mut Pen, at: Area, high: &str, low: &str, letters: f32) {
    let needs = range_width(high, low);
    let letters = f32::min(letters, at.width * 0.97 / needs);
    let (first, whole) = (width_of(high, letters, true), needs * letters);
    let x = at.x + ((at.width - whole) / 2.0).max(0.0);
    let style = size(letters).bold();
    pen.text(area(x, at.y, first + 2.0, at.height), high, style);
    let x = x + first + GAP * letters;
    let rest = at.x + at.width - x;
    pen.text(area(x, at.y, rest, at.height), low, style.color(MUTED));
}

fn now_on_key(pen: &mut Pen, scene: &Scene) {
    let Some(now) = scene.report.now(scene.time) else {
        return;
    };
    let shows = pen.dress.shows;
    let heat = scene.heat(now.heat, pen.units);
    let sky = icon(now.code, now.is_day);
    let (line, letters) = if shows == Shows::Text {
        (area(6.0, 12.0, 108.0, 42.0), 38.0)
    } else {
        pen.symbol(area(8.0, 10.0, 46.0, 46.0), sky, icon_color(sky));
        (area(58.0, 10.0, 56.0, 46.0), 31.0)
    };
    let style = fitting(&heat, line.width, size(letters).bold().center());
    pen.text(line, heat, style);
    let line = area(6.0, 62.0, 108.0, 20.0);
    let feels = now.feels.filter(|_| shows == Shows::Icon);
    match (scene.report.age(scene.time), feels) {
        (None, Some(feels)) => {
            let text = format!("Feels {}", degrees(feels, pen.units));
            pen.text(line, text, size(14.0).center().color(MUTED));
        }
        _ => title(pen, line, scene, size(15.0).center().color(MUTED)),
    }
    if let Some(day) = scene.report.today(scene.time) {
        let (high, low) = (degrees(day.high, pen.units), degrees(day.low, pen.units));
        range(pen, area(6.0, 87.0, 108.0, 22.0), &high, &low, 17.0);
    }
}

/// Below 150 pixels: all in the middle, one below the other.
fn small_now(pen: &mut Pen, scene: &Scene, now: &Now) {
    let has_icon = pen.dress.shows != Shows::Text;
    let inner = pen.width - 8.0;
    let has_rows = pen.width >= 70.0;
    if has_icon {
        let sky = icon(now.code, now.is_day);
        let side = f32::min(inner, 34.0);
        let y = if has_rows { 7.0 } else { 12.0 };
        let at = area((pen.width - side) / 2.0, y, side, side);
        pen.symbol(at, sky, icon_color(sky));
    } else if has_rows {
        let line = area(4.0, 12.0, inner, 24.0);
        title(pen, line, scene, size(14.0).center().color(MUTED));
    }
    let heat = if has_rows {
        scene.heat(now.heat, pen.units)
    } else {
        degrees(now.heat, pen.units)
    };
    let line = area(4.0, if has_rows { 43.0 } else { 54.0 }, inner, 28.0);
    let style = fitting(&heat, inner, size(26.0).bold().center());
    pen.text(line, heat, style);
    if !has_rows {
        return;
    }
    let line = area(4.0, 74.0, inner, 18.0);
    if has_icon && scene.report.age(scene.time).is_some() {
        title(pen, line, scene, size(13.0).center());
    } else if let Some(day) = scene.report.today(scene.time) {
        let (high, low) = (degrees(day.high, pen.units), degrees(day.low, pen.units));
        range(pen, line, &high, &low, 14.0);
    }
}

fn now_on_strip(pen: &mut Pen, scene: &Scene) {
    let Some(now) = scene.report.now(scene.time) else {
        return;
    };
    if pen.width < 150.0 {
        return small_now(pen, scene, &now);
    }
    let shows = pen.dress.shows;
    let edge = 12.0;
    // The rest is for the details, and then for the next hours.
    let block = if pen.width < 300.0 {
        pen.width
    } else {
        (pen.width * 0.55).min(240.0)
    };
    let mut left = edge;
    if shows != Shows::Text {
        let sky = icon(now.code, now.is_day);
        pen.symbol(area(edge, 10.0, 48.0, 48.0), sky, icon_color(sky));
        left += 60.0;
    }
    let heat = scene.heat(now.heat, pen.units);
    let room = block - left - 6.0;
    let style = fitting(&heat, room, size(40.0).bold());
    pen.text(area(left, 11.0, room, 46.0), heat, style);
    let mut under = block - 2.0 * edge;
    if let Some(day) = scene.report.today(scene.time) {
        let (high, low) = (degrees(day.high, pen.units), degrees(day.low, pen.units));
        let days = (range_width(&high, &low) * 17.5).min(under * 0.65);
        range(
            pen,
            area(block - 8.0 - days, 66.0, days, 22.0),
            &high,
            &low,
            17.0,
        );
        under -= days + 2.0;
    }
    let line = area(edge, 66.0, under, 22.0);
    let feels = now.feels.filter(|_| shows == Shows::Icon);
    match (scene.report.age(scene.time), feels) {
        (None, Some(feels)) => {
            let feels = degrees(feels, pen.units);
            let texts = [format!("Feels like {feels}"), format!("Feels {feels}")];
            let text = texts
                .iter()
                .find(|text| width_of(text, 14.0, false) <= under);
            if let Some(text) = text {
                let style = fitting(text, under, size(17.0).color(MUTED));
                pen.text(line, text.as_str(), style);
            }
        }
        _ => title(pen, line, scene, size(17.0).color(MUTED)),
    }
    if pen.width >= 300.0 {
        beside_now(pen, scene, &now, block + 10.0);
    }
}

/// The details, and the next hours where there is room for them.
fn beside_now(pen: &mut Pen, scene: &Scene, now: &Now, x: f32) {
    let rest = pen.width - x - 10.0;
    let has_hours = rest >= 340.0;
    let mut details = scene.details(pen, now);
    let count = if rest >= 200.0 && !has_hours || rest >= 520.0 {
        2
    } else {
        1
    };
    let per = if count == 2 { 2 } else { 3 };
    details.truncate(count * per);
    let gap = 12.0;
    let across = if has_hours {
        104.0 * count as f32
    } else {
        rest
    };
    let width = (across - gap * (count - 1) as f32) / count as f32;
    let height = if per == 2 { 36.0 } else { 28.0 };
    let top = (pen.height - height * per as f32) / 2.0;
    for (place, detail) in details.iter().enumerate() {
        let x = x + (place / per) as f32 * (width + gap);
        let y = top + (place % per) as f32 * height;
        let at = area(x, y + height / 2.0 - 10.0, 20.0, 20.0);
        pen.icon(at, detail.icon, &detail.color);
        let line = area(x + 27.0, y, width - 27.0, height);
        let color = if detail.color == MUTED {
            TEXT
        } else {
            &detail.color
        };
        let long = format!("Feels {}", detail.text);
        let is_long = detail.icon == FEELS && width_of(&long, 16.0, false) <= line.width;
        let text = if is_long { &long } else { &detail.text };
        let style = fitting(text, line.width, size(16.0).color(color));
        pen.text(line, text.as_str(), style);
    }
    if has_hours {
        let hours = scene.hours(pen.units);
        let x = x + across + 14.0;
        if !hours.is_empty() {
            columns_in(pen, &hours, x, pen.width - x - 6.0);
        }
    }
}

/// Three hours or days below each other.
fn rows(pen: &mut Pen, columns: &[Column], age: Option<String>) {
    let count = if age.is_some() { 2 } else { 3 };
    for (place, column) in columns.iter().take(count).enumerate() {
        let y = 7.0 + place as f32 * 36.0;
        let line = area(7.0, y, 40.0, 34.0);
        let style = fitting(&column.head, line.width, size(14.0).color(MUTED));
        pen.text(line, column.head.as_str(), style);
        let at = area(49.0, y + 5.0, 24.0, 24.0);
        pen.icon(at, column.icon, icon_color(column.icon));
        let line = area(76.0, y, 38.0, 34.0);
        let style = fitting(&column.main, line.width, size(17.0).bold().right());
        if let Some(low) = &column.second {
            pen.text(area(76.0, y, 38.0, 19.0), column.main.as_str(), style);
            let style = fitting(low, line.width, size(13.0).right().color(MUTED));
            pen.text(area(76.0, y + 18.0, 38.0, 15.0), low.as_str(), style);
        } else {
            pen.text(line, column.main.as_str(), style);
        }
    }
    if let Some(age) = age {
        let line = area(7.0, 84.0, 106.0, 22.0);
        pen.text(line, age, size(14.0).center().color(YELLOW));
    }
}

/// Next to each other on the strip.
fn row(pen: &mut Pen, columns: &[Column], age: Option<String>) {
    let mut x = 6.0;
    if let Some(age) = age.filter(|_| pen.width >= 200.0) {
        let width = 56.0;
        pen.icon(area(x + 16.0, 24.0, 24.0, 24.0), "cloud-slash", YELLOW);
        let line = area(x, 54.0, width, 18.0);
        let style = fitting(&age, width, size(13.0).center().color(YELLOW));
        pen.text(line, age, style);
        x += width + 6.0;
    }
    columns_in(pen, columns, x, pen.width - x - 6.0);
}

fn columns_in(pen: &mut Pen, columns: &[Column], x: f32, width: f32) {
    // As many as can be read well.
    let least = columns.iter().map(|column| match &column.second {
        Some(low) => range_width(&column.main, low) * 14.5 + 10.0,
        None => 54.0,
    });
    let least = least.fold(54.0, f32::max);
    let count = ((width / least) as usize).clamp(1, columns.len());
    let wide = width / count as f32;
    let inner = wide - 2.0;
    let tone = pen.dress.tone(ACCENT);
    for (place, column) in columns.iter().take(count).enumerate() {
        let x = x + place as f32 * wide;
        let line = |y, height| area(x + 1.0, y, inner, height);
        let is_narrow = inner < 50.0;
        let head = if is_narrow {
            &column.short
        } else {
            &column.head
        };
        let style = fitting(head, inner, size(14.0).center().color(MUTED));
        pen.text(line(5.0, 18.0), head.as_str(), style);
        let side = f32::min(28.0, inner);
        let at = area(x + (wide - side) / 2.0, 25.0, side, side);
        pen.icon(at, column.icon, icon_color(column.icon));
        let mut under = line(78.0, 16.0);
        match &column.second {
            Some(low) if is_narrow => {
                let style = fitting(&column.main, inner, size(16.0).bold().center());
                pen.text(line(51.0, 17.0), column.main.as_str(), style);
                let style = fitting(low, inner, size(13.0).center().color(MUTED));
                pen.text(line(67.0, 14.0), low.as_str(), style);
                under = line(82.0, 14.0);
            }
            Some(low) => {
                let at = area(x + 4.0, 55.0, wide - 8.0, 21.0);
                range(pen, at, &column.main, low, 17.0);
            }
            None => {
                let style = fitting(&column.main, inner, size(18.0).bold().center());
                pen.text(line(55.0, 21.0), column.main.as_str(), style);
            }
        }
        // How much, where there is room and it is worth it.
        let both = format!("{}  {}", column.chance, column.amount);
        let has_both = !column.chance.is_empty() && !column.amount.is_empty();
        let text = if has_both && width_of(&both, 13.0, false) <= wide - 10.0 {
            both
        } else {
            column.chance.clone()
        };
        let style = fitting(&text, inner, size(13.0).center().color(&tone));
        pen.text(under, text, style);
    }
}

/// Instead of the weather: what is missing.
pub fn notice(pen: &mut Pen, icon: &str, text: &str) {
    pen.drawing.has_look = true;
    if pen.height >= 110.0 || pen.width < 180.0 {
        let has_text = pen.width >= 70.0;
        let side = f32::min(36.0, pen.width - 8.0);
        let block = if has_text { side + 40.0 } else { side };
        let y = (pen.height - block) / 2.0;
        let at = area((pen.width - side) / 2.0, y, side, side);
        pen.icon(at, icon, MUTED);
        if has_text {
            let line = area(5.0, y + side + 6.0, pen.width - 10.0, 34.0);
            pen.small_text(line, text, size(14.0).center());
        }
        return;
    }
    pen.icon(area(14.0, 32.0, 36.0, 36.0), icon, MUTED);
    let line = area(62.0, 26.0, pen.width - 74.0, 48.0);
    pen.small_text(line, text, size(18.0));
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
