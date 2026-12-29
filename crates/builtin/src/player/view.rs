// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What the strip widget looks like in every width, and what a tap on it means.

use std::time::{Duration, Instant};

use usrdeck_core::draw::{Area, Shape};

use super::scene::{FRAME, LEAVES, Scene, Shown, between, progress, soft_end};
use super::state::{Player, Repeat};
use super::{cover as covers, dj};
use crate::dress::{Long, Progress};
use crate::pen::{
    ACCENT, FAINT, MUTED, Pen, RAISED, TEXT, Title, area, duration, faded, measure, moved, size,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch {
    Toggle,
    Previous,
    Next,
    /// A part of the track, from 0 to 1.
    Seek(f32),
}

/// Where things are in a widget of some width.
#[derive(Debug)]
struct Plan {
    cover: Option<Area>,
    title: Area,
    artist: Area,
    letters: (f32, f32),
    /// Previous, play and next.
    buttons: Option<[Area; 3]>,
    /// With the time to its left and right.
    bar: Area,
    times: Option<(Area, Area)>,
    pie: Option<Area>,
}

/// Small widgets have no line for the time, so its room is made only while `foot` wants it, from
/// 0 to 1.
fn plan(width: f32, progress: Progress, foot: f32) -> Plan {
    let mut plan = with_bar(width);
    let (left, end) = (plan.title.x, width - 8.0);
    match progress {
        Progress::Bar => return plan,
        Progress::Pie if width < 150.0 => {
            plan.cover = Some(area((width - 64.0) / 2.0, 4.0, 64.0, 64.0));
            plan.pie = Some(area((width - 26.0) / 2.0, 71.0, 26.0, 26.0));
        }
        _ if width < 150.0 => {
            plan.cover = Some(area((width - 84.0) / 2.0, 8.0, 84.0, 84.0));
        }
        _ if width < 300.0 => {
            let foot = if progress == Progress::Pie {
                plan.pie = Some(area(end - 32.0, 62.0, 32.0, 32.0));
                1.0
            } else {
                foot
            };
            plan.cover = Some(area(8.0, 18.0, 64.0, 64.0));
            plan.title.y = 23.0 - 15.0 * foot;
            plan.artist.y = 51.0 - 16.0 * foot;
        }
        Progress::Pie => {
            plan.pie = Some(area(left, 67.0, 28.0, 28.0));
            if let Some((start, _)) = &mut plan.times {
                start.x += 36.0;
            }
        }
        _ => {}
    }
    // Nothing to tap, and where the time stands.
    plan.bar = area(left, 68.0, 0.0, 20.0);
    plan
}

fn with_bar(width: f32) -> Plan {
    if width < 150.0 {
        return Plan {
            cover: Some(area((width - 76.0) / 2.0, 6.0, 76.0, 76.0)),
            title: Area::default(),
            artist: Area::default(),
            letters: (0.0, 0.0),
            buttons: None,
            bar: area(8.0, 88.0, width - 16.0, 6.0),
            times: None,
            pie: None,
        };
    }
    if width < 300.0 {
        let left = 82.0;
        let room = width - left - 8.0;
        return Plan {
            cover: Some(area(8.0, 8.0, 64.0, 64.0)),
            title: area(left, 12.0, room, 26.0),
            artist: area(left, 40.0, room, 24.0),
            letters: (18.0, 15.0),
            buttons: None,
            bar: area(8.0, 82.0, width - 16.0, 8.0),
            times: None,
            pie: None,
        };
    }
    let wide = width >= 560.0;
    let edge = 14.0;
    let left = if wide { 116.0 } else { 104.0 };
    let buttons = wide.then(|| {
        let button = |place: f32| area(width - edge - 40.0 - place * 60.0, 12.0, 40.0, 40.0);
        [button(2.0), button(1.0), button(0.0)]
    });
    let end = buttons.map_or(width - edge, |[first, ..]| first.x - 20.0);
    let time = 66.0;
    let line = |x| area(x, 72.0, time, 20.0);
    Plan {
        cover: Some(if wide {
            area(0.0, 0.0, 100.0, 100.0)
        } else {
            area(8.0, 8.0, 84.0, 84.0)
        }),
        title: area(left, 7.0, end - left, 32.0),
        artist: area(left, 39.0, end - left, 26.0),
        letters: if wide { (25.0, 18.0) } else { (21.0, 16.0) },
        buttons,
        bar: area(left + time, 78.0, width - edge - left - 2.0 * time, 8.0),
        times: Some((line(left), line(width - edge - time))),
        pie: None,
    }
}

/// How far titles move when the track changes.
const WAY: f32 = 28.0;
/// Room for a percent at the end of the bar, where there is none for times.
const PERCENT: f32 = 44.0;
/// Room for a sign there.
const SIGN: f32 = 30.0;

/// `1:23 / 3:45`, or only `1:23` where there is less room.
fn place_in(position: i64, length: i64, room: f32) -> String {
    let time = |micros: i64| duration((micros / 1_000_000) as u64);
    let both = format!("{} / {}", time(position), time(length));
    if width_of(&both) <= room {
        both
    } else {
        time(position)
    }
}

/// All letters of the font for digits are equally wide.
fn width_of(time: &str) -> f32 {
    time.len() as f32 * 8.5
}

/// `-3:05`. Counts whole seconds, so it changes together with the time on the left.
fn time_left(position: i64, length: i64) -> String {
    let left = length / 1_000_000 - position / 1_000_000;
    format!("-{}", duration(left.max(0) as u64))
}

impl Plan {
    /// Without a bar the numbers stand below the artist.
    fn foot(&self, width: f32) -> Area {
        let end = self.pie.map_or(width - 8.0, |pie| pie.x - 8.0);
        area(self.title.x, 68.0, end - self.title.x, 20.0)
    }

    fn has_numbers(&self, width: f32) -> bool {
        self.times.is_some()
            || self.title.width > 0.0 && (self.bar.width > 0.0 || self.foot(width).width >= 40.0)
    }

    /// Makes the bar shorter where the time left stands at its end.
    fn with_time_left(mut self, length: i64) -> Self {
        if self.times.is_none() && self.title.width > 0.0 && self.bar.width > 0.0 && length > 0 {
            // As wide as in the beginning, so the bar keeps its length.
            let room = measure(&time_left(0, length), 14.0, false) + 10.0;
            self.bar.width -= room;
        }
        self
    }
}

/// What a tap does. The bar is thin, so everything near it counts, too.
pub fn touch(width: u32, (x, y): (u32, u32), progress: Progress, left: bool, length: i64) -> Touch {
    let (x, y) = (x as f32, y as f32);
    let mut plan = plan(width as f32, progress, 0.0);
    if left {
        plan = plan.with_time_left(length);
    }
    let bar = plan.bar;
    if bar.width > 0.0 && y >= bar.y - 12.0 && (bar.x - 8.0..=bar.x + bar.width + 8.0).contains(&x)
    {
        return Touch::Seek(((x - bar.x) / bar.width).clamp(0.0, 1.0));
    }
    let near = |button: &Area| x >= button.x - 10.0 && x < button.x + button.width + 10.0;
    match plan.buttons {
        Some([previous, _, _]) if near(&previous) => Touch::Previous,
        Some([_, _, next]) if near(&next) => Touch::Next,
        _ => Touch::Toggle,
    }
}

/// Draws the widget. Returns when it looks different, if nothing else happens until then.
pub fn draw(
    pen: &mut Pen,
    player: &Player,
    scene: &Scene,
    left: bool,
    now: Instant,
) -> Option<Duration> {
    let (what, seen) = match scene.shown(now) {
        (Shown::Volume, _) if player.volume().is_none() => (Shown::Volume, 0.0),
        shown => shown,
    };
    let has_left = left && player.track.length > 0;
    let foot = if has_left { 1.0 } else { seen };
    let mut plan = plan(pen.width, pen.dress.progress, foot);
    // The icon of a user would have no place, because all icons here have a meaning.
    pen.drawing.has_look = true;
    if left {
        plan = plan.with_time_left(player.track.length);
    }
    let mut next = scene.next(now);
    let mut wake = |after: Duration| next = Some(next.map_or(after, |next| next.min(after)));
    if plan.title.width > 0.0
        && let Some(after) = titles(pen, player, scene, &plan, now)
    {
        wake(after);
    }
    if let Some(place) = plan.cover {
        let radius = if place.x > 0.0 { 6.0 } else { 0.0 };
        let mut part = 1.0;
        if let Some((old, new)) = scene.old_cover(now) {
            cover(pen, place, old, radius, (1.0, scene.moment(now)));
            part = new;
        }
        cover_now(pen, place, scene, radius, part, now);
        let shade = 0.6 * (1.0 - scene.pausing.speed(now));
        if shade > 0.0 {
            pen.fill(place, &faded("#000000", shade), radius);
        }
        let rests = scene.pausing.resting(now);
        if rests > 0.0 {
            let side = place.width * 0.45;
            let away = (place.width - side) / 2.0;
            let icon = area(place.x + away, place.y + away, side, side);
            pen.icon(icon, "pause", &faded(TEXT, rests));
        }
        scene.pausing.draw(pen, place, now);
    }
    // The smallest widgets have no line for it.
    if !plan.has_numbers(pen.width)
        && let Some(place) = plan.cover
    {
        on_cover(pen, place, player, scene, now);
    }
    if let Some([previous, play, after]) = plan.buttons {
        pen.icon(previous, "skip-back", TEXT);
        pen.icon(
            play,
            if scene.pausing.plays() {
                "pause"
            } else {
                "play"
            },
            TEXT,
        );
        pen.icon(after, "skip-forward", TEXT);
    }
    progress_line(pen, player, scene, &plan, (left, what, seen), now);
    let length = player.track.length;
    if player.plays() && (seen < 0.999 || what == Shown::Place) {
        // Times show seconds. Without them a pixel of the bar may take longer.
        let is_place = what == Shown::Place && seen > 0.0;
        let has_time =
            plan.times.is_some() || is_place || left && length > 0 && plan.title.width > 0.0;
        let second = rest_of_second(player, now);
        let pixel = (length as f32 / plan.bar.width.max(1.0)) as u64;
        let wait = match has_time {
            true => second,
            false if length > 0 => pixel.max(250_000),
            false => return next,
        };
        // A little later, so the second is over for sure.
        wake(Duration::from_micros(wait) + Duration::from_millis(5));
    }
    next
}

/// In microseconds.
fn rest_of_second(player: &Player, now: Instant) -> u64 {
    1_000_000 - player.position(now).rem_euclid(1_000_000) as u64
}

/// Where a dial goes in the track, on a cover without other text.
pub fn on_cover(pen: &mut Pen, cover: Area, player: &Player, scene: &Scene, now: Instant) {
    let (what, seen) = scene.shown(now);
    if what == Shown::Volume || seen <= 0.0 {
        return;
    }
    let height = 26.0;
    let line = area(
        cover.x,
        cover.y + cover.height - height,
        cover.width,
        height,
    );
    pen.fill(line, &faded("#000000", 0.75 * seen), 0.0);
    if what == Shown::Stuck {
        let sign = area(line.x + (line.width - 20.0) / 2.0, line.y + 3.0, 20.0, 20.0);
        pen.icon(sign, "prohibit", &faded(TEXT, seen));
        return;
    }
    let text = place_in(player.position(now), player.track.length, line.width - 8.0);
    let color = faded(TEXT, seen);
    pen.text(line, text, size(14.0).digits().center().color(&color));
    if player.plays() {
        pen.wake(Duration::from_micros(rest_of_second(player, now)) + Duration::from_millis(5));
    }
}

/// How bright a cover is behind text.
const DIM: f32 = 0.25;

/// The middle of the cover, as wide as the widget and dim. The one before goes when a new one
/// comes.
pub fn cover_behind(pen: &mut Pen, scene: &Scene, now: Instant) {
    let mut only = Pen::new(pen.width as u32, pen.height as u32);
    let mut part = 1.0;
    if let Some((old, new)) = scene.old_cover(now) {
        only_behind(&mut only, old, scene, now, 1.0 - new);
        pen.wake(FRAME);
        part = new;
    }
    only_behind(&mut only, scene.cover.now.as_deref(), scene, now, part);
    if let Some(after) = only.next {
        pen.wake(after);
    }
    pen.drawing.shapes.push(Shape::Group {
        area: area(0.0, 0.0, pen.width, pen.height),
        shapes: only.finish().shapes,
        stretch: 1.0,
        middle: 0.0,
    });
}

fn only_behind(pen: &mut Pen, art: Option<&str>, scene: &Scene, now: Instant, part: f32) {
    let Some(art) = art else {
        return;
    };
    let moment = scene.moment(now).filter(|_| covers::is_own(art));
    if let Some(moment) = moment {
        dj::behind(pen, moment, part);
        if scene.drifts() {
            pen.wake(dj::FRAME);
        }
        return;
    }
    let side = pen.width.max(pen.height);
    let place = area(
        (pen.width - side) / 2.0,
        (pen.height - side) / 2.0,
        side,
        side,
    );
    pen.fading_image(place, art.into(), 0.0, DIM * part);
}

/// Title and artist. Those of the track before leave to one side, then the new ones come from
/// the other. The cover is drawn after them, so they can go under it.
fn titles(
    pen: &mut Pen,
    player: &Player,
    scene: &Scene,
    plan: &Plan,
    now: Instant,
) -> Option<Duration> {
    let mut next: Option<Duration> = None;
    let (leaving, change) = scene.leaving(now).unzip();
    let change = change.unwrap_or(1.0);
    let back = if leaving.is_some_and(|before| before.back) {
        -1.0
    } else {
        1.0
    };
    let end = pen.width;
    let moved_by = |place: Area, by: f32| {
        let x = place.x + by;
        area(x, place.y, f32::min(place.width, end - x), place.height)
    };
    let own = pen.dress.title.clone();
    let title = |text: &str| match text {
        _ if own.is_some() => own.clone().unwrap_or_default(),
        "" => "Nothing plays".to_string(),
        text => text.to_string(),
    };
    let track = &player.track;
    let old = leaving.map(|before| (title(&before.title), before.artist.clone()));
    let new = (title(&track.title), track.artist.clone());
    for (number, place) in [plan.title, plan.artist].into_iter().enumerate() {
        let of = |both: &(String, String)| {
            if number == 0 {
                both.0.clone()
            } else {
                both.1.clone()
            }
        };
        let (letters, bold, color) = match number {
            0 => (plan.letters.0, true, TEXT),
            _ => (plan.letters.1, false, MUTED),
        };
        let mut line = |text: &str, place: Area, seen: f32, step: &mut dyn FnMut(&Title) -> f32| {
            let color = if seen < 1.0 {
                faded(color, seen)
            } else {
                color.into()
            };
            let style = size(letters).color(&color);
            let style = if bold { style.bold() } else { style };
            let title = Title { text, style };
            if pen.dress.long == Long::Smaller && !title.fits(place.width) {
                pen.small_text(place, text, style);
                return;
            }
            let step = if title.fits(place.width) {
                0.0
            } else {
                step(&title)
            };
            title.draw(pen, place, step);
        };
        if change < LEAVES
            && let Some((before, texts)) = leaving.zip(old.as_ref())
        {
            let gone = change / LEAVES;
            let place = moved_by(place, -back * WAY * gone * gone);
            line(&of(texts), place, 1.0 - gone, &mut |title| {
                before
                    .moved
                    .map_or(0.0, |passed| moved(title.round(), passed).0)
            });
            continue;
        }
        // The artist comes a little after the title.
        let start = LEAVES + 0.12 * number as f32;
        let here = soft_end((change - start) / (1.0 - start));
        if here <= 0.0 {
            continue;
        }
        let place = moved_by(place, back * WAY * (1.0 - here));
        line(&of(&new), place, here, &mut |title| {
            let since = scene.title_since().filter(|_| player.plays());
            let Some(since) = since else {
                return 0.0;
            };
            let passed = now.saturating_duration_since(since);
            let (offset, after) = moved(title.round(), passed);
            next = Some(next.map_or(after, |next| next.min(after)));
            offset
        });
    }
    next
}

/// The bar with what stands around it. `seen` is how much of what the dial shows is visible
/// instead of the track. The numbers change places halfway, and the bar runs from one to the other.
fn progress_line(
    pen: &mut Pen,
    player: &Player,
    scene: &Scene,
    plan: &Plan,
    (left, what, seen): (bool, Shown, f32),
    now: Instant,
) {
    let (position, length) = (player.position(now), player.track.length);
    let mut part = progress(player, now);
    if let Some((before, change)) = scene.leaving(now) {
        part = between(before.progress, part, soft_end(change));
    }
    let level = player.volume().unwrap_or(0.0) as f32;
    let part = match what {
        Shown::Volume => between(part, level, seen),
        _ => part,
    };
    let mark = match what {
        Shown::Place => faded(TEXT, seen),
        _ => String::new(),
    };
    // Most of the line is for the bar, so it can be read, too.
    let line = match plan.times {
        Some((start, right)) => right.x + right.width - start.x,
        None => pen.width - 2.0 * plan.bar.x,
    };
    let place = place_in(position, length, line * 0.6);
    let room = match what {
        Shown::Volume => PERCENT,
        Shown::Place => width_of(&place) + 12.0,
        Shown::Stuck => SIGN,
    };
    let mut bar = plan.bar;
    let end = plan.bar.x + plan.bar.width;
    let has_words = plan.title.width > 0.0;
    // From the accent color to gray and back.
    let speed = scene.pausing.speed(now);
    let color = if speed >= 1.0 { ACCENT } else { MUTED };
    let over = (speed > 0.0 && speed < 1.0).then(|| faded(&pen.dress.tone(ACCENT), speed));
    if let Some(pie) = plan.pie {
        pen.pie(pie, part, color);
        if let Some(over) = over {
            pen.pie_over(pie, part, &over);
        }
    } else if pen.dress.progress == Progress::Background {
        // This has room for one color only.
        pen.flood(part, if speed > 0.5 { ACCENT } else { MUTED });
        if !mark.is_empty() {
            let x = (pen.width * part).clamp(1.0, pen.width - 1.0);
            pen.fill(area(x - 1.0, 0.0, 2.0, pen.height), &mark, 0.0);
        }
    } else if bar.width > 0.0 {
        if plan.times.is_none() && has_words {
            let whole = pen.width - 2.0 * bar.x;
            bar.width = between(bar.width, whole - room, seen);
        } else if let Some((start, right)) = plan.times
            && what != Shown::Volume
        {
            // Over the place of the time at its start, once that is gone.
            let from = between(bar.x, start.x, (2.0 * seen - 1.0).max(0.0));
            let to = between(end, f32::min(end, right.x + right.width - room), seen);
            (bar.x, bar.width) = (from, to - from);
        }
        let color = pen.dress.tone(color);
        pen.bar(bar, part, &color);
        if let Some(over) = over {
            pen.bar_over(bar, part, &over);
        }
        if !mark.is_empty() {
            let x = bar.x + bar.width * part.clamp(0.0, 1.0);
            let line = area(x - 1.5, bar.y - 4.0, 3.0, bar.height + 8.0);
            pen.fill(line, &mark, 1.5);
        }
    }

    let (times, other) = (1.0 - 2.0 * seen, 2.0 * seen - 1.0);
    let (start, right) = match plan.times {
        Some((start, right)) => (Some(start), right),
        None if has_words && plan.bar.width <= 0.0 => (None, plan.foot(pen.width)),
        None if has_words => {
            let right = pen.width - plan.bar.x;
            let from = f32::min(end, right - room);
            (None, area(from, bar.y - 6.0, right - from, 20.0))
        }
        None => return,
    };
    let is_foot = start.is_none() && plan.bar.width <= 0.0;
    if !plan.has_numbers(pen.width) {
        return;
    }
    if other > 0.0 {
        if let Some(start) = start.filter(|_| what == Shown::Volume || bar.width <= 0.0) {
            let icon = area(start.x, start.y, 20.0, 20.0);
            let name = match what {
                Shown::Volume => "speaker-high",
                _ => "arrows-horizontal",
            };
            pen.icon(icon, name, &faded(MUTED, other));
        }
        let color = faded(TEXT, other);
        let style = size(14.0).digits().right().color(&color);
        let style = if is_foot { style.left() } else { style };
        match what {
            Shown::Volume => pen.text(right, format!("{:.0}%", level * 100.0), style),
            Shown::Place if is_foot => {
                pen.text(right, place_in(position, length, right.width), style);
            }
            Shown::Place => {
                let end = right.x + right.width;
                let from = f32::min(right.x, end - room);
                pen.text(area(from, right.y, end - from, right.height), place, style);
            }
            Shown::Stuck => {
                let x = if is_foot {
                    right.x
                } else {
                    right.x + right.width - 20.0
                };
                pen.icon(area(x, right.y, 20.0, 20.0), "prohibit", &color);
            }
        }
    }
    if times > 0.0 {
        let color = faded(MUTED, times);
        let style = size(14.0).color(&color);
        if let Some(start) = start {
            pen.text(start, duration((position / 1_000_000) as u64), style);
        }
        if length > 0 && left {
            let style = if is_foot { style } else { style.right() };
            pen.text(right, time_left(position, length), style);
        } else if length > 0 && start.is_some() {
            pen.text(right, duration((length / 1_000_000) as u64), style.right());
        }
    }
}

pub fn cover_now(pen: &mut Pen, place: Area, scene: &Scene, radius: f32, part: f32, now: Instant) {
    let art = scene.cover.now.as_deref();
    cover(pen, place, art, radius, (part, scene.moment(now)));
    if scene.drifts() && art.is_some_and(covers::is_own) {
        pen.wake(dj::FRAME);
    }
}

fn cover(
    pen: &mut Pen,
    place: Area,
    source: Option<&str>,
    radius: f32,
    (part, moment): (f32, Option<u32>),
) {
    if let Some(source) = source {
        if let Some(moment) = moment.filter(|_| covers::is_own(source)) {
            pen.fading_image(place, dj::cover(moment), radius, part);
            pen.fading_image(place, dj::SIGN.clone(), radius, part);
            return;
        }
        pen.fading_image(place, source.into(), radius, part);
        return;
    }
    pen.fill(place, &faded(RAISED, part), radius);
    let side = place.width * 0.4;
    let away = (place.width - side) / 2.0;
    let icon = area(place.x + away, place.y + away, side, side);
    pen.icon(icon, "music-notes", &faded(FAINT, part));
}

/// When the player is not running.
pub fn away(pen: &mut Pen, name: &str) {
    if pen.width < 150.0 {
        pen.symbol(
            area((pen.width - 40.0) / 2.0, 30.0, 40.0, 40.0),
            "music-notes",
            FAINT,
        );
        return;
    }
    pen.symbol(area(14.0, 32.0, 36.0, 36.0), "music-notes", FAINT);
    let line = |y| area(64.0, y, pen.width - 72.0, 24.0);
    let (first, second) = (line(26.0), line(50.0));
    pen.name(first, name, size(17.0).bold());
    pen.text(second, "Not running", size(14.0).color(MUTED));
}

pub fn repeat_icon(repeat: Repeat) -> (&'static str, &'static str) {
    match repeat {
        Repeat::Off => ("repeat", TEXT),
        Repeat::All => ("repeat", ACCENT),
        Repeat::One => ("repeat-once", ACCENT),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::dress::Dress;
    use crate::pen::tests::{check, save};
    use crate::pen::{FRAME, REST};
    use crate::player::bus::{self, News, Track};
    use crate::player::scene::{Art, Change};
    use crate::player::state::{Players, Status};
    use usrdeck_core::draw::Drawing;

    pub fn playing(title: &str) -> Players {
        let mut players = players_of(3_725_000_000);
        let track = Track {
            title: title.into(),
            ..players.find("spotify").unwrap().track.clone()
        };
        let change = bus::Change {
            track: Some(track),
            ..bus::Change::default()
        };
        players.hear(News::Changed("spotify".into(), change), Instant::now());
        players
    }

    fn players_of(length: i64) -> Players {
        let mut players = Players::default();
        let change = bus::Change {
            status: Some(Status::Plays),
            volume: Some(0.65),
            track: Some(Track {
                id: "/1".into(),
                title: "Song".into(),
                artist: "An artist".into(),
                length,
                ..Track::default()
            }),
            ..bus::Change::default()
        };
        players.hear(News::Changed("spotify".into(), change), Instant::now());
        players
    }

    const LONG: &str =
        "A title that is much longer than any widget on the strip can be, even the widest";
    const HOW: Change = Change {
        animate: true,
        scroll: true,
        back: false,
        drift: true,
        pauses: false,
    };

    /// A picture `after` the last change of the scene.
    fn picture(players: &Players, scene: &Scene, width: u32, left: bool, at: Instant) -> Drawing {
        let mut pen = Pen::new(width, 100);
        let player = players.find("spotify").unwrap();
        draw(&mut pen, player, scene, left, at);
        pen.finish()
    }

    #[test]
    fn progress_can_look_different() {
        let start = Instant::now();
        let players = playing(LONG);
        let player = players.find("spotify").unwrap();
        for progress in ["background", "pie", "none"] {
            for long in ["scroll", "smaller"] {
                let settings =
                    serde_json::json!({"progress": progress, "long": long, "invert": true});
                let dress = Dress::new(&settings, &usrdeck_core::model::Look::default());
                for turned in [false, true] {
                    let mut scene = Scene::default();
                    scene.update(player, Art::Missing, &HOW, start);
                    if turned {
                        scene.turn(Shown::Volume, start);
                    }
                    for width in [100, 150, 200, 234, 300, 400, 560, 800] {
                        for left in [false, true] {
                            let mut pen = Pen::new(width, 100).dressed(dress.clone());
                            let at = start + Duration::from_secs(1);
                            draw(&mut pen, player, &scene, left, at);
                            let drawing = pen.finish();
                            check(&drawing, width, 100);
                            let file = format!("now-{progress}-{long}-{turned}-{left}");
                            save(&drawing, &file, width, 100);
                            assert_eq!(drawing.fill.is_some(), progress == "background");
                        }
                        // There is no bar to tap, so a tap plays or pauses.
                        let tap = touch(width, (width / 2, 86), dress.progress, false, 1);
                        assert_eq!(tap, Touch::Toggle);
                    }
                }
            }
        }
    }

    #[test]
    fn text_is_readable_on_every_background() {
        let start = Instant::now();
        let players = playing(LONG);
        let player = players.find("spotify").unwrap();
        let bands = crate::spectrum::tests::music().bands;
        for (style, on_cover) in [
            ("bars", false),
            ("mirror", false),
            ("wave", false),
            ("", true),
            ("bars", true),
            ("mirror", true),
            ("wave", true),
        ] {
            let settings = serde_json::json!({"eq_style": style});
            let art = concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../assets/logo/png/usrdeck-icon-light-1024.png"
            );
            let mut scene = Scene::default();
            scene.update(player, Art::Ready(art), &HOW, start);
            for width in [100, 200, 400, 800] {
                let mut pen = Pen::new(width, 100);
                if on_cover {
                    cover_behind(&mut pen, &scene, start);
                }
                if !style.is_empty() {
                    let at = area(0.0, 0.0, pen.width, pen.height);
                    crate::equalizer::Paint::new(&settings)
                        .draw(&mut pen, at, &bands, ACCENT, true);
                }
                let at = start + Duration::from_secs(1);
                draw(&mut pen, player, &scene, false, at);
                let drawing = pen.finish();
                check(&drawing, width, 100);
                assert!(drawing.shapes.len() < 450);
                let cover = if on_cover { "cover" } else { "" };
                save(&drawing, &format!("now-over-{cover}{style}"), width, 100);
            }
        }
    }

    #[test]
    fn the_cover_of_the_dj_moves_until_the_player_pauses() {
        let start = Instant::now();
        let mut players = playing("Up Next");
        let own = covers::own(&players.find("spotify").unwrap().track).unwrap();
        let bands = crate::spectrum::tests::music().bands;
        let mut scene = Scene::default();
        let art = Art::Ready("/a/cover");
        scene.update(players.find("spotify").unwrap(), art, &HOW, start);
        let begin = start + Duration::from_secs(1);
        let show = |scene: &Scene, players: &Players, width, eq: bool, at| {
            let mut pen = Pen::new(width, 100);
            cover_behind(&mut pen, scene, at);
            if eq {
                let whole = area(0.0, 0.0, pen.width, pen.height);
                let paint = crate::equalizer::Paint::new(&serde_json::json!({}));
                paint.draw(&mut pen, whole, &bands, ACCENT, true);
            }
            draw(&mut pen, players.find("spotify").unwrap(), scene, false, at);
            let next = pen.next;
            (pen.finish(), next)
        };
        let ready = Art::Ready(own);
        scene.update(players.find("spotify").unwrap(), ready, &HOW, begin);
        // It fades over from the other cover, and then it moves slowly.
        assert_eq!(
            show(&scene, &players, 800, false, begin).1,
            Some(Duration::from_millis(33))
        );
        for (count, moment) in [0, 2, 4, 6, 8].into_iter().enumerate() {
            let at = begin + Duration::from_secs(1 + moment);
            for width in [100, 200, 400, 800, 1200] {
                for eq in [false, true] {
                    let (drawing, next) = show(&scene, &players, width, eq, at);
                    assert_eq!(next, Some(dj::FRAME));
                    // Large pictures take long in a test, so not all of them are drawn.
                    if count > 0 && std::env::var_os("USRDECK_PREVIEW").is_none() {
                        continue;
                    }
                    check(&drawing, width, 100);
                    save(&drawing, &format!("dj-{eq}-{count}"), width, 100);
                }
            }
            let mut key = Pen::new(120, 120);
            let place = area(0.0, 0.0, 120.0, 120.0);
            cover_now(&mut key, place, &scene, 0.0, 1.0, at);
            save(&key.finish(), &format!("dj-key-{count}"), 120, 120);
        }
        // Paused, it stands still, and goes on from there.
        let at = begin + Duration::from_secs(3);
        let before = scene.moment(at);
        let news = |status| {
            let change = bus::Change {
                status: Some(status),
                ..bus::Change::default()
            };
            News::Changed("spotify".into(), change)
        };
        players.hear(news(Status::Paused), at);
        scene.update(players.find("spotify").unwrap(), ready, &HOW, at);
        let later = at + Duration::from_secs(100);
        assert_eq!(scene.moment(later), before);
        assert_eq!(show(&scene, &players, 800, false, later).1, None);
        players.hear(news(Status::Plays), later);
        scene.update(players.find("spotify").unwrap(), ready, &HOW, later);
        assert_eq!(scene.moment(later), before);
        // Switched off, it is the cover that it always was.
        let how = Change {
            drift: false,
            ..HOW
        };
        scene.update(players.find("spotify").unwrap(), ready, &how, later);
        let still = format!("{:?}", show(&scene, &players, 800, false, later).0);
        assert!(still.contains(own));
    }

    #[test]
    fn it_fits_in_every_width() {
        for title in ["Short", LONG] {
            let start = Instant::now();
            let players = playing(title);
            let mut scene = Scene::default();
            scene.update(players.find("spotify").unwrap(), Art::Missing, &HOW, start);
            for width in [100, 150, 200, 234, 299, 300, 400, 559, 560, 800] {
                for left in [false, true] {
                    for after in [1, 5] {
                        let at = start + Duration::from_secs(after);
                        let drawing = picture(&players, &scene, width, left, at);
                        check(&drawing, width, 100);
                        let name = format!("now-{}-{left}-{after}", title.len());
                        save(&drawing, &name, width, 100);
                    }
                }
                let mut pen = Pen::new(width, 100);
                away(&mut pen, "Spotify");
                check(&pen.finish(), width, 100);
            }
        }
    }

    #[test]
    fn the_volume_comes_and_goes_in_every_width() {
        let start = Instant::now();
        let players = playing("A song with a long name");
        let percent = |drawing: &Drawing| format!("{drawing:?}").contains("65%");
        for left in [false, true] {
            let mut scene = Scene::default();
            scene.update(players.find("spotify").unwrap(), Art::Missing, &HOW, start);
            scene.turn(Shown::Volume, start);
            for width in [150, 200, 234, 299, 300, 400, 560, 800] {
                for after in [0, 33, 66, 99, 500, 2990, 3066, 3133, 3200, 3266, 3300] {
                    let at = start + Duration::from_millis(after);
                    let drawing = picture(&players, &scene, width, left, at);
                    check(&drawing, width, 100);
                    let is_there = percent(&drawing);
                    match after {
                        0 | 3266.. => assert!(!is_there, "{width} {after}"),
                        99..=3066 => assert!(is_there, "{width} {after}"),
                        _ => {}
                    }
                    save(&drawing, &format!("volume-{left}-{after:04}"), width, 100);
                }
            }
        }
    }

    #[test]
    fn the_place_in_the_track_in_every_width() {
        let start = Instant::now();
        let players = playing("A song with a long name");
        let player = players.find("spotify").unwrap();
        let mut short = players_of(225_000_000);
        short.step("spotify", 1, 83_000_000, start);
        let short = short.find("spotify").unwrap();
        for (what, name) in [(Shown::Place, "place"), (Shown::Stuck, "stuck")] {
            for progress in ["bar", "background", "pie", "none"] {
                let settings = serde_json::json!({"progress": progress});
                let dress = Dress::new(&settings, &usrdeck_core::model::Look::default());
                for (player, length) in [(player, "hour"), (short, "song")] {
                    let mut scene = Scene::default();
                    scene.update(player, Art::Missing, &HOW, start);
                    scene.turn(what, start);
                    for width in [100, 150, 200, 234, 300, 400, 560, 800, 1200] {
                        for after in [66, 500] {
                            let mut pen = Pen::new(width, 100).dressed(dress.clone());
                            let at = start + Duration::from_millis(after);
                            draw(&mut pen, player, &scene, false, at);
                            let drawing = pen.finish();
                            check(&drawing, width, 100);
                            let file = format!("{name}-{progress}-{length}-{after:03}");
                            save(&drawing, &file, width, 100);
                            let all = format!("{drawing:?}");
                            if after < 500 {
                                continue;
                            }
                            match what {
                                Shown::Stuck => assert!(all.contains("prohibit"), "{file} {width}"),
                                _ if length == "song" => {
                                    assert!(all.contains("1:23"), "{file} {width}");
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn tracks_change_smoothly() {
        let cover = |back: &str, front: &str| {
            format!(
                "data:image/svg+xml;utf8,<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 9 9'>\
                 <path fill='%23{back}' d='M0 0h9v9H0z'/><circle cx='4' cy='5' r='3' fill='%23{front}'/></svg>"
            )
        };
        let (one, two) = (cover("b03a2e", "f5d76e"), cover("1f3a93", "a2ded0"));
        let start = Instant::now();
        for back in [false, true] {
            let mut scene = Scene::default();
            let how = Change { back, ..HOW };
            let first = playing("The song before with a long name");
            scene.update(
                first.find("spotify").unwrap(),
                Art::Ready(&one),
                &how,
                start,
            );
            let at = start + Duration::from_secs(2);
            let second = playing("The next one, it has a long name, too");
            scene.update(second.find("spotify").unwrap(), Art::Ready(&two), &how, at);
            for width in [234, 400, 800] {
                for after in [0, 66, 132, 165, 198, 264, 330, 396, 462] {
                    let at = at + Duration::from_millis(after);
                    let drawing = picture(&second, &scene, width, false, at);
                    // Titles that come may stand out a little, but never over each other.
                    check(&drawing, width, 100);
                    save(&drawing, &format!("change-{back}-{after:03}"), width, 100);
                }
            }
        }
    }

    #[test]
    fn short_titles_wake_once_a_second() {
        let wait = |title: &str, after, width, left| {
            let players = playing(title);
            let player = players.find("spotify").unwrap();
            let start = Instant::now();
            let mut scene = Scene::default();
            scene.update(player, Art::Missing, &HOW, start);
            let mut pen = Pen::new(width, 100);
            draw(&mut pen, player, &scene, left, start + after).unwrap()
        };
        let soon = Duration::from_millis(100);
        let long = Duration::from_millis(700);
        assert!(wait("Short", soon, 400, false) > long);
        assert!(wait("Short", soon, 234, true) > long);
        assert!(wait("Short", soon, 234, false) > long);
        assert!(wait(LONG, soon, 400, false) > long);
        assert!(wait(LONG, Duration::from_millis(4100), 400, false) <= FRAME);
    }

    #[test]
    fn the_time_left() {
        assert_eq!(time_left(1_900_000, 221_185_000), "-3:40");
        assert_eq!(time_left(221_185_000, 221_185_000), "-0:00");
        let players = playing("Song");
        let mut scene = Scene::default();
        let now = Instant::now();
        scene.update(players.find("spotify").unwrap(), Art::Missing, &HOW, now);
        for width in [150, 234, 400, 800] {
            let has = |left| {
                format!("{:?}", picture(&players, &scene, width, left, now)).contains("-1:02:0")
            };
            assert!(has(true) && !has(false), "{width}");
        }
    }

    #[test]
    fn titles_rest_and_come_back() {
        assert_eq!(moved(100.0, Duration::ZERO), (0.0, REST));
        assert_eq!(moved(100.0, REST), (2.0, FRAME));
        assert_eq!(moved(100.0, REST + FRAME * 3), (8.0, FRAME));
        // 50 pictures for 100 pixels, then from the beginning.
        assert_eq!(moved(100.0, REST + FRAME * 50).0, 0.0);
    }

    #[test]
    fn taps() {
        let tap = |width, x, y| touch(width, (x, y), Progress::Bar, false, 200_000_000);
        assert_eq!(tap(400, 50, 50), Touch::Toggle);
        let Touch::Seek(part) = tap(400, 246, 85) else {
            panic!("it is on the bar");
        };
        assert!((part - 0.5).abs() < 0.05, "{part}");
        // The time left makes the bar shorter.
        let Touch::Seek(part) = touch(234, (180, 85), Progress::Bar, true, 200_000_000) else {
            panic!("it is on the bar");
        };
        assert!(part > 0.95, "{part}");
        assert_eq!(tap(800, 780, 30), Touch::Next);
        assert_eq!(tap(800, 650, 30), Touch::Previous);
        assert_eq!(tap(800, 710, 30), Touch::Toggle);
        assert_eq!(tap(800, 300, 30), Touch::Toggle);
    }
}
