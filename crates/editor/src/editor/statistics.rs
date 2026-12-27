// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! How the deck was used in a year. The daemon counts, and nothing leaves the computer.

use gpui::{AnyElement, Div, FontWeight, div, relative};
use jiff::civil::{Date, date};
use usrdeck_core::stats::{self, Day, STRIP_COLUMNS, Shape as DeckShape, Statistics, Year};
use usrdeck_core::units::{Distance, TimeStyle};

use super::inspector::web_link;
use super::*;
use crate::motion::mix;
use crate::theme::Theme;
use crate::widgets::{
    button, keyboard, mono, segment, segments, setting, settings_panel, switch, tip,
};

const ACTIONS: usize = 8;

/// `12345` as `12,345`.
pub(super) fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (ix, digit) in digits.chars().enumerate() {
        if ix > 0 && (digits.len() - ix).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

fn count(number: u64, one: &str, many: &str) -> String {
    format!(
        "{} {}",
        grouped(number),
        if number == 1 { one } else { many }
    )
}

fn length(meters: f64, distance: Distance) -> String {
    let miles = stats::miles(meters);
    match distance {
        Distance::Miles if miles < 0.1 => format!("{:.0} ft", meters / 0.3048),
        Distance::Miles => format!("{miles:.1} miles"),
        _ if meters < 1000. => format!("{meters:.0} m"),
        _ => format!("{:.1} km", meters / 1000.),
    }
}

/// Everything somebody did on that day.
fn uses(day: &Day) -> u64 {
    let dials = day.dials.values().map(|dial| dial.turns + dial.presses);
    day.key_presses() + day.all_taps() + day.swipes + dials.sum::<u64>()
}

fn dates(year: &Year) -> impl Iterator<Item = (Date, u64)> {
    year.days.iter().filter_map(|(name, day)| {
        let (month, number) = name.split_once('-')?;
        let date = Date::new(year.year, month.parse().ok()?, number.parse().ok()?).ok()?;
        Some((date, uses(day))).filter(|(_, uses)| *uses > 0)
    })
}

/// The most days in a row with something on them.
fn longest_run(year: &Year) -> u32 {
    let (mut best, mut run, mut last) = (0, 0, None);
    for (date, _) in dates(year) {
        let follows = last.is_some_and(|last: Date| last.tomorrow().ok() == Some(date));
        run = if follows { run + 1 } else { 1 };
        best = best.max(run);
        last = Some(date);
    }
    best
}

/// How warm a place is. The root keeps the ones that are used less from looking unused.
fn warmth(value: u64, most: u64) -> f32 {
    if most == 0 {
        0.
    } else {
        (value as f64 / most as f64).sqrt() as f32
    }
}

impl Editor {
    pub(super) fn statistics_page(
        &self,
        narrow: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let line = |text: &'static str| {
            div()
                .px(px(16.))
                .text_color(theme.muted)
                .child(text)
                .into_any_element()
        };
        let Some(settings) = &self.daemon else {
            return vec![line(if self.connection == Connection::Online {
                "This usrdeckd is too old to count anything."
            } else {
                "The numbers come from usrdeckd, which is not running."
            })];
        };
        let is_on = settings.statistics;
        let control = keyboard(switch("statistics", is_on, theme), theme).on_click(cx.listener(
            move |this, _, _, cx| {
                this.change_daemon(|settings| settings.statistics = !is_on, cx);
            },
        ));
        let note = "Counts presses, turns and taps, and which actions they start. All of it stays \
            on this computer, and usrdeck never sends it anywhere.";
        let head = setting("Count how the deck is used", note, theme).child(control);
        let mut parts =
            vec![settings_panel(vec![head.into_any_element()], theme).into_any_element()];
        let Some(all) = &self.statistics else {
            return parts;
        };
        let total = all.year.total();
        if all.years.is_empty() || uses(&total) == 0 && all.years.len() < 2 {
            parts.push(line(if is_on {
                "Nothing is counted yet. It starts with the next key you press."
            } else {
                "Nothing is counted while this is off."
            }));
            return parts;
        }
        if !is_on {
            parts.push(line(
                "What was counted before stays here until you delete it.",
            ));
        }
        parts.extend(self.years(all, theme, cx));
        if uses(&total) == 0 {
            parts.push(line("Nothing was counted in this year."));
        } else {
            parts.push(self.recap(&all.year, &total, theme));
            parts.push(heatmap(&all.year, &total, narrow, theme));
            parts.push(calendar(&all.year, narrow, theme));
            parts.push(self.most_used(&total, theme));
        }
        parts.push(self.delete_row(theme, cx));
        parts
    }

    fn years(&self, all: &Statistics, theme: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let shown = all.year.year;
        let years = all.years.iter().map(|year| {
            let year = *year;
            segment(year.to_string(), year == shown, theme).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.statistics_year = Some(year);
                    this.link.send(Call::Statistics { year: Some(year) });
                    cx.notify();
                },
            ))
        });
        let years: Vec<_> = years.collect();
        (years.len() > 1).then(|| {
            let years = segments("years", theme).children(years);
            div().flex().child(years).into_any_element()
        })
    }

    /// The year in words.
    fn recap(&self, year: &Year, total: &Day, theme: Theme) -> AnyElement {
        let units = self.daemon.as_ref().map(|settings| settings.units);
        let distance = units.unwrap_or_default().resolve().distance;
        let mut facts = Vec::new();
        let presses = total.key_presses();
        if presses > 0 {
            facts.push(("Keys", count(presses, "press", "presses")));
        }
        let (taps, swipes) = (total.all_taps(), total.swipes);
        if taps + swipes > 0 {
            let taps = count(taps, "tap", "taps");
            let swipes = count(swipes, "swipe", "swipes");
            facts.push(("Touch strip", format!("{taps}, {swipes}")));
        }
        let steps = total.steps();
        if steps > 0 {
            let turns = steps / u64::from(stats::STEPS_PER_TURN);
            let way = length(stats::meters(steps), distance);
            let turns = count(turns, "full turn", "full turns");
            facts.push(("Dials", format!("{turns}, about {way} along the edge")));
        }
        let busiest = dates(year).max_by_key(|(_, uses)| *uses);
        if let Some((day, uses)) = busiest {
            let day = day.strftime("%-d %B");
            facts.push((
                "Busiest day",
                format!("{day}, used {}", count(uses, "time", "times")),
            ));
        }
        let days = dates(year).count() as u64;
        let run = u64::from(longest_run(year));
        facts.push((
            "Days in use",
            format!("{}, at most {} in a row", grouped(days), grouped(run)),
        ));
        if total.on >= 3600 {
            let hours = count(total.on / 3600, "hour", "hours");
            facts.push(("Connected", hours));
        }
        let this_year = jiff::ZonedDateTime::now().year() == year.year;
        let title = if this_year {
            format!("{} so far", year.year)
        } else {
            format!("Your {}", year.year)
        };
        let link = (steps > 0).then(|| {
            let address = "https://deck.usrutils.org/guide/statistics/".into();
            div()
                .flex()
                .items_center()
                .text_size(px(12.))
                .text_color(theme.muted)
                .child("The distance of the dials is an estimate.")
                .child(web_link("estimate", "Learn more", address, theme).bg(theme.raised))
        });
        let facts = facts_list(facts, theme);
        let facts = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(facts)
            .children(link);
        section(title, "", facts, theme)
    }

    fn most_used(&self, total: &Day, theme: Theme) -> AnyElement {
        let mut actions: Vec<_> = total.actions.iter().collect();
        actions.sort_by_key(|(name, uses)| (std::cmp::Reverse(**uses), (*name).clone()));
        let most = actions.first().map_or(1, |(_, uses)| **uses);
        let rows = actions.into_iter().take(ACTIONS).map(|(id, uses)| {
            let info = self.info(id);
            let name = info.map_or_else(|| id.clone(), |info| info.name.clone());
            let icon = info.map(|info| self.icons.get(&info.icon)(16., theme.muted));
            div()
                .h(px(30.))
                .flex()
                .items_center()
                .gap(px(12.))
                .child(div().w(px(16.)).flex_none().children(icon))
                .child(div().w(px(150.)).flex_none().truncate().child(name))
                .child(
                    div().flex_1().h(px(6.)).child(
                        div()
                            .h_full()
                            .min_w(px(2.))
                            .w(relative(*uses as f32 / most as f32))
                            .bg(theme.accent),
                    ),
                )
                .child(mono(grouped(*uses)).w(px(64.)).flex_none().text_right())
        });
        let rows = div().flex().flex_col().children(rows);
        section("Most used actions", "", rows, theme)
    }

    fn delete_row(&self, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let row = if self.deletes_statistics {
            let delete = button("Delete for good", theme)
                .text_color(theme.danger)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.deletes_statistics = false;
                    this.statistics_year = None;
                    this.link.send(Call::DeleteStatistics);
                    this.link.send(Call::Statistics { year: None });
                    cx.notify();
                }));
            let keep = button("Keep", theme).on_click(cx.listener(|this, _, _, cx| {
                this.deletes_statistics = false;
                cx.notify();
            }));
            setting(
                "Delete the numbers of all years?",
                "Undo cannot bring them back.",
                theme,
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap(px(8.))
                    .child(keyboard(keep, theme))
                    .child(keyboard(delete, theme)),
            )
        } else {
            let ask = button("Delete…", theme).on_click(cx.listener(|this, _, _, cx| {
                this.deletes_statistics = true;
                cx.notify();
            }));
            setting("Delete statistics", "Of all years", theme).child(keyboard(ask, theme))
        };
        settings_panel(vec![row.into_any_element()], theme).into_any_element()
    }
}

/// Names on the left, values on the right.
pub(super) fn facts_list(facts: Vec<(&'static str, String)>, theme: Theme) -> Div {
    let rows = facts.into_iter().map(|(name, value)| {
        div()
            .flex()
            .gap(px(16.))
            .line_height(px(22.))
            .child(
                div()
                    .w(px(120.))
                    .flex_none()
                    .text_color(theme.muted)
                    .child(name),
            )
            .child(mono(value).flex_1().min_w_0())
    });
    div().flex().flex_col().children(rows)
}

fn section(
    title: impl Into<SharedString>,
    note: impl Into<SharedString>,
    content: Div,
    theme: Theme,
) -> AnyElement {
    let note: SharedString = note.into();
    let has_note = !note.is_empty();
    let content = div()
        .p(px(16.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(div().font_weight(FontWeight::BOLD).child(title.into()))
                .when(has_note, |head| {
                    head.child(div().text_size(px(12.)).text_color(theme.muted).child(note))
                }),
        )
        .child(content);
    settings_panel(vec![content.into_any_element()], theme).into_any_element()
}

/// The deck as it looks, warmer where it is used more.
fn heatmap(year: &Year, total: &Day, narrow: bool, theme: Theme) -> AnyElement {
    let shape = year.deck.clone().unwrap_or(DeckShape {
        name: String::new(),
        columns: 4,
        rows: 2,
        dials: 4,
        has_strip: true,
    });
    let columns = f32::from(shape.columns.max(1));
    let room = if narrow { 440. } else { 520. };
    let pitch = (room / columns).min(84.).floor();
    let size = (pitch * 0.8).floor();
    let width = pitch * columns;
    let color = |part: f32| mix(theme.hover, theme.accent, part);
    let text = |part: f32| if part > 0.75 { theme.panel } else { theme.text };
    let most = total.keys.values().copied().max().unwrap_or(0);
    let small = if size < 48. { 10. } else { 12. };
    let tile = |id: (&'static str, usize), value: u64, most: u64, note: String| {
        let part = warmth(value, most);
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .bg(color(part))
            .text_color(if value == 0 { theme.muted } else { text(part) })
            .text_size(px(small))
            .child(mono(grouped(value)))
            .tooltip(tip(note))
    };
    let rows = (0..shape.rows).map(|row| {
        let keys = (0..shape.columns).map(|column| {
            let key = row * shape.columns + column;
            let value = total.keys.get(&key).copied().unwrap_or(0);
            let note = format!("Key {}: {}", key + 1, count(value, "press", "presses"));
            let tile = tile(("key", usize::from(key)), value, most, note);
            div()
                .w(px(pitch))
                .flex()
                .justify_center()
                .child(tile.size(px(size)).rounded(px(8.)))
        });
        div().h(px(pitch)).flex().items_center().children(keys)
    });
    let most = total.taps.values().copied().max().unwrap_or(0);
    let strip = shape.has_strip.then(|| {
        let parts = (0..STRIP_COLUMNS).map(|column| {
            let value = total.taps.get(&column).copied().unwrap_or(0);
            div()
                .id(("taps", usize::from(column)))
                .flex_1()
                .h_full()
                .bg(color(warmth(value, most)))
                .tooltip(tip(format!(
                    "Touch strip: {} here",
                    count(value, "tap", "taps")
                )))
        });
        div()
            .mx(px((pitch - size) / 2.))
            .my(px(4.))
            .h(px(size * 0.6))
            .rounded(px(6.))
            .overflow_hidden()
            .flex()
            .children(parts)
    });
    let all = |dial: u8| total.dials.get(&dial).copied().unwrap_or_default();
    let most = (0..shape.dials).map(|dial| all(dial).steps).max();
    let dials = (shape.dials > 0).then(|| {
        let dials = (0..shape.dials).map(|dial| {
            let (all, most) = (all(dial), most.unwrap_or(0));
            let steps = count(all.steps, "step", "steps");
            let presses = count(all.presses, "press", "presses");
            let note = format!("Dial {}: turned by {steps}, {presses}", dial + 1);
            let knob = tile(("dial", usize::from(dial)), all.steps, most, note);
            div()
                .flex_1()
                .flex()
                .justify_center()
                .child(knob.size(px(size)).rounded_full())
        });
        div()
            .h(px(pitch + 6.))
            .flex()
            .items_center()
            .children(dials)
    });
    let deck = div()
        .w(px(width))
        .flex()
        .flex_col()
        .children(rows)
        .children(strip)
        .children(dials);
    section(
        "Where you press",
        "Presses of the keys, taps on the touch strip and steps of the dials",
        div().flex().justify_center().child(deck),
        theme,
    )
}

/// One square for each day, one column for each week.
fn calendar(year: &Year, narrow: bool, theme: Theme) -> AnyElement {
    let (cell, gap) = if narrow { (7., 2.) } else { (10., 2.) };
    let first = date(year.year, 1, 1);
    let start = i32::from(TimeStyle::system().first_day);
    let shift = (i32::from(first.weekday().to_monday_zero_offset()) - start).rem_euclid(7);
    let used: HashMap<Date, u64> = dates(year).collect();
    let most = used.values().copied().max().unwrap_or(0);
    let length = i32::from(first.days_in_year());
    let days = first.series(jiff::Span::new().days(1));
    let days = days.take(length as usize).enumerate();
    let mut weeks: Vec<Div> = Vec::new();
    let mut months = Vec::new();
    for (ix, day) in days {
        let place = ix as i32 + shift;
        let week = (place / 7) as usize;
        if weeks.len() <= week {
            let column = div().flex().flex_none().flex_col().gap(px(gap));
            // The first week starts in the middle.
            let missing = if week == 0 { shift } else { 0 };
            weeks.push(column.children((0..missing).map(|_| div().size(px(cell)))));
        }
        if day.day() == 1 {
            months.push((week, day.strftime("%b").to_string()));
        }
        let value = used.get(&day).copied().unwrap_or(0);
        let note = format!(
            "{}: used {}",
            day.strftime("%-d %B"),
            count(value, "time", "times")
        );
        let square = div()
            .id(("day", ix))
            .size(px(cell))
            .bg(mix(theme.hover, theme.accent, warmth(value, most)))
            .tooltip(tip(note));
        let last = weeks.pop().map(|column| column.child(square));
        weeks.extend(last);
    }
    let names = months.into_iter().map(|(week, name)| {
        div()
            .absolute()
            .left(px(week as f32 * (cell + gap)))
            .text_size(px(11.))
            .text_color(theme.muted)
            .child(name)
    });
    let content = div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(div().relative().h(px(16.)).children(names))
        .child(div().flex().gap(px(gap)).children(weeks));
    section("Day by day", "", content, theme)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn year(days: &[(&str, u64)]) -> Year {
        let day = |keys: u64| Day {
            keys: [(0, keys)].into(),
            ..Day::default()
        };
        Year {
            year: 2026,
            days: days
                .iter()
                .map(|(name, keys)| (name.to_string(), day(*keys)))
                .collect(),
            ..Year::default()
        }
    }

    #[test]
    fn finds_days_in_a_row() {
        let year = year(&[
            ("01-30", 1),
            ("01-31", 4),
            ("02-01", 2),
            ("02-02", 0),
            ("02-03", 1),
            ("13-01", 9),
        ]);
        assert_eq!(longest_run(&year), 3);
        assert_eq!(dates(&year).count(), 4);
        assert_eq!(longest_run(&Year::default()), 0);
    }

    #[test]
    fn writes_numbers_for_people() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(1234567), "1,234,567");
        assert_eq!(length(12.4, Distance::Km), "12 m");
        assert_eq!(length(5230., Distance::Km), "5.2 km");
        assert_eq!(length(5230., Distance::Miles), "3.2 miles");
        assert_eq!(length(3.048, Distance::Miles), "10 ft");
        assert_eq!(count(1, "tap", "taps"), "1 tap");
    }
}
