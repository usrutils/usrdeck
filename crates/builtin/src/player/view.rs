// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What the strip widget looks like in every width, and what a tap on it means.

use std::time::{Duration, Instant};

use usrdeck_core::draw::Area;

use super::state::{Player, Repeat};
use crate::pen::{ACCENT, FAINT, MUTED, Pen, RAISED, TEXT, Title, area, duration, size};

/// Before a long title moves, and again after each round.
const REST: Duration = Duration::from_secs(3);
/// Two pixels for each picture look smooth and leave time to draw.
const FRAME: Duration = Duration::from_millis(40);
const PIXELS: u32 = 2;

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
}

fn plan(width: f32) -> Plan {
    if width < 150.0 {
        return Plan {
            cover: Some(area((width - 76.0) / 2.0, 6.0, 76.0, 76.0)),
            title: Area::default(),
            artist: Area::default(),
            letters: (0.0, 0.0),
            buttons: None,
            bar: area(8.0, 88.0, width - 16.0, 6.0),
            times: None,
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
    let time = 62.0;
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
    }
}

/// What a tap does. The bar is thin, so everything near it counts, too.
pub fn touch(width: u32, x: u32, y: u32) -> Touch {
    let (x, y) = (x as f32, y as f32);
    let plan = plan(width as f32);
    let bar = plan.bar;
    if y >= bar.y - 12.0 && (bar.x - 8.0..=bar.x + bar.width + 8.0).contains(&x) {
        return Touch::Seek(((x - bar.x) / bar.width).clamp(0.0, 1.0));
    }
    let near = |button: &Area| x >= button.x - 10.0 && x < button.x + button.width + 10.0;
    match plan.buttons {
        Some([previous, _, _]) if near(&previous) => Touch::Previous,
        Some([_, _, next]) if near(&next) => Touch::Next,
        _ => Touch::Toggle,
    }
}

/// How far a title has moved after some time, and when it moves on.
fn moved(round: f32, passed: Duration) -> (f32, Duration) {
    let frames = (round / PIXELS as f32).ceil().max(1.0) as u32;
    let whole = REST + FRAME * frames;
    let passed = Duration::from_nanos((passed.as_nanos() % whole.as_nanos()) as u64);
    let Some(moving) = passed.checked_sub(REST) else {
        return (0.0, REST - passed);
    };
    let frame = (moving.as_nanos() / FRAME.as_nanos()) as u32;
    let next = FRAME * (frame + 1) - moving;
    (((frame + 1) * PIXELS) as f32, next)
}

pub struct Now<'a> {
    pub player: &'a Player,
    pub cover: Option<&'a str>,
    pub at: Instant,
    /// When this title started to be shown. None if titles stand still.
    pub since: Option<Instant>,
    /// Shows the volume instead of the time while a dial turns.
    pub volume: bool,
}

/// Draws the widget. Returns when it looks different, if nothing else happens until then.
pub fn draw(pen: &mut Pen, now: &Now) -> Option<Duration> {
    let plan = plan(pen.width);
    let player = now.player;
    let mut next: Option<Duration> = None;
    let mut wake = |after: Duration| next = Some(next.map_or(after, |next| next.min(after)));
    let title = Title {
        text: if player.track.title.is_empty() {
            "Nothing plays"
        } else {
            &player.track.title
        },
        style: size(plan.letters.0).bold(),
    };
    let artist = Title {
        text: &player.track.artist,
        style: size(plan.letters.1).color(MUTED),
    };
    for (line, place) in [(&title, plan.title), (&artist, plan.artist)] {
        if place.width <= 0.0 {
            continue;
        }
        let mut step = 0.0;
        if let Some(since) = now.since
            && !line.fits(place.width)
            && player.plays()
        {
            let (offset, after) = moved(line.round(), now.at.saturating_duration_since(since));
            step = offset;
            wake(after);
        }
        line.draw(pen, place, step);
    }
    if let Some(place) = plan.cover {
        let radius = if place.x > 0.0 { 6.0 } else { 0.0 };
        cover(pen, place, now.cover, radius);
        if !player.plays() {
            pen.fill(place, "#00000099", radius);
            let side = place.width * 0.45;
            let away = (place.width - side) / 2.0;
            let icon = area(place.x + away, place.y + away, side, side);
            pen.icon(icon, "pause", TEXT);
        }
    }
    if let Some([previous, play, after]) = plan.buttons {
        pen.icon(previous, "skip-back", TEXT);
        pen.icon(play, if player.plays() { "pause" } else { "play" }, TEXT);
        pen.icon(after, "skip-forward", TEXT);
    }

    if now.volume
        && let Some(volume) = player.volume()
    {
        let color = if player.plays() { ACCENT } else { FAINT };
        if let Some((left, right)) = plan.times {
            pen.icon(area(left.x, left.y, 20.0, 20.0), "speaker-high", MUTED);
            let text = format!("{:.0}%", volume * 100.0);
            pen.text(right, text, size(15.0).digits().right());
        }
        pen.bar(plan.bar, volume as f32, color);
        return next;
    }
    let (position, length) = (player.position(now.at), player.track.length);
    let known = length > 0;
    let part = if known {
        position as f32 / length as f32
    } else {
        0.0
    };
    pen.bar(plan.bar, part, if player.plays() { ACCENT } else { MUTED });
    if let Some((left, right)) = plan.times {
        let time = |micros: i64| duration((micros / 1_000_000) as u64);
        pen.text(left, time(position), size(14.0).color(MUTED));
        if known {
            pen.text(right, time(length), size(14.0).right().color(MUTED));
        }
    }
    if player.plays() {
        // The time shows seconds. Without it a pixel of the bar may take longer.
        let second = 1_000_000 - position.rem_euclid(1_000_000) as u64;
        let pixel = (length as f32 / plan.bar.width.max(1.0)) as u64;
        let wait = match plan.times {
            None if known => pixel.max(250_000),
            None => return next,
            Some(_) => second,
        };
        // A little later, so the second is over for sure.
        wake(Duration::from_micros(wait) + Duration::from_millis(5));
    }
    next
}

pub fn cover(pen: &mut Pen, place: Area, source: Option<&str>, radius: f32) {
    if let Some(source) = source {
        pen.image(place, source.into(), radius);
        return;
    }
    pen.fill(place, RAISED, radius);
    let side = place.width * 0.4;
    let away = (place.width - side) / 2.0;
    let icon = area(place.x + away, place.y + away, side, side);
    pen.icon(icon, "music-notes", FAINT);
}

/// When the player is not running.
pub fn away(pen: &mut Pen, name: &str) {
    if pen.width < 150.0 {
        pen.icon(
            area((pen.width - 40.0) / 2.0, 30.0, 40.0, 40.0),
            "music-notes",
            FAINT,
        );
        return;
    }
    pen.icon(area(14.0, 32.0, 36.0, 36.0), "music-notes", FAINT);
    let line = |y| area(64.0, y, pen.width - 72.0, 24.0);
    let (first, second) = (line(26.0), line(50.0));
    pen.text(first, name, size(17.0).bold());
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
mod tests {
    use super::*;
    use crate::pen::tests::{check, save};
    use crate::player::bus::{Change, News, Track};
    use crate::player::state::{Players, Status};

    fn playing(title: &str) -> Players {
        let mut players = Players::default();
        let change = Change {
            status: Some(Status::Plays),
            volume: Some(0.65),
            track: Some(Track {
                id: "/1".into(),
                title: title.into(),
                artist: "An artist".into(),
                length: 3_725_000_000,
                ..Track::default()
            }),
            ..Change::default()
        };
        players.hear(News::Changed("spotify".into(), change), Instant::now());
        players
    }

    #[test]
    fn it_fits_in_every_width() {
        for title in [
            "Short",
            "A title that is much longer than any widget on the strip can be, even the widest",
        ] {
            let players = playing(title);
            for width in [100, 150, 200, 299, 300, 400, 559, 560, 800] {
                for (volume, after) in [(false, 1), (true, 5)] {
                    let mut pen = Pen::new(width, 100);
                    let since = Instant::now();
                    draw(
                        &mut pen,
                        &Now {
                            player: players.find("spotify").unwrap(),
                            cover: None,
                            at: since + Duration::from_secs(after),
                            since: Some(since),
                            volume,
                        },
                    );
                    let drawing = pen.finish();
                    check(&drawing, width, 100);
                    let name = format!("now-{}-{volume}", title.len());
                    save(&drawing, &name, width, 100);
                }
                let mut pen = Pen::new(width, 100);
                away(&mut pen, "Spotify");
                check(&pen.finish(), width, 100);
            }
        }
    }

    #[test]
    fn short_titles_wake_once_a_second() {
        let wait = |title: &str, after| {
            let players = playing(title);
            let since = Instant::now();
            let mut pen = Pen::new(400, 100);
            let now = Now {
                player: players.find("spotify").unwrap(),
                cover: None,
                at: since + after,
                since: Some(since),
                volume: false,
            };
            draw(&mut pen, &now).unwrap()
        };
        assert!(wait("Short", Duration::from_millis(100)) > Duration::from_millis(700));
        let long = "A title that is much longer than this widget can be";
        assert!(wait(long, Duration::from_millis(100)) > Duration::from_millis(700));
        assert!(wait(long, Duration::from_millis(4100)) <= FRAME);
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
        assert_eq!(touch(400, 50, 50), Touch::Toggle);
        let Touch::Seek(part) = touch(400, 246, 85) else {
            panic!("it is on the bar");
        };
        assert!((part - 0.5).abs() < 0.05, "{part}");
        assert_eq!(touch(800, 780, 30), Touch::Next);
        assert_eq!(touch(800, 650, 30), Touch::Previous);
        assert_eq!(touch(800, 710, 30), Touch::Toggle);
        assert_eq!(touch(800, 300, 30), Touch::Toggle);
    }
}
