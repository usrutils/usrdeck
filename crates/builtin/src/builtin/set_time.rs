// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Chooses the time of a timer on the whole touch strip, from round times: how long it takes, or
//! when it ends.

use super::switcher::direction;
use super::until::{self, Today};
use crate::pen::{Pen, duration, measure};
use crate::slider::{SMALL, Slider, Touch, beside, length, swipe, touch};

/// The most that a timer can have.
pub const MOST: u64 = 86_400;
const MINUTE: u64 = 60;
const HOUR: u64 = 3600;

/// Round times. Those with the largest number in the middle go first when there is no room for
/// all.
const MARKS: [(u64, u8, &str); 15] = [
    (MINUTE, 0, "1 min"),
    (3 * MINUTE, 0, "3"),
    (5 * MINUTE, 0, "5"),
    (10 * MINUTE, 0, "10"),
    (15 * MINUTE, 0, "15"),
    (20 * MINUTE, 0, "20"),
    (30 * MINUTE, 0, "30"),
    (45 * MINUTE, 0, "45"),
    (HOUR, 0, "1 h"),
    (90 * MINUTE, 2, "1\u{bd}"),
    (2 * HOUR, 0, "2"),
    (4 * HOUR, 1, "4"),
    (6 * HOUR, 4, "6"),
    (12 * HOUR, 3, "12"),
    (MOST, 5, "24 h"),
];
/// A finger needs this much of the bar.
const FINGER: f32 = 36.0;
/// And times of the day this much, so that each can have its name.
const WIDE: f32 = 48.0;
/// "12 AM" is a little longer.
const WIDEST: f32 = 52.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Still open, and maybe different.
    Open,
    Cancel,
    /// Somebody wants to set each digit.
    Edit,
    /// Start with this many seconds.
    Done(u64),
    /// End at this minute of the day.
    Until(u32),
}

/// What there is to touch.
#[derive(Clone, Copy, Debug)]
pub struct Strip<'a> {
    pub size: (u32, u32),
    /// The deck has keys to set each digit.
    pub has_edit: bool,
    /// The times of the user, sorted. Empty: the usual ones.
    pub own: &'a [u64],
    /// Seconds for the second dial.
    pub step: u64,
    /// For the times of the day.
    pub today: &'a Today,
}

/// What somebody typed, such as `2, 7, 25` for minutes, or `30s, 1:30, 1h, 1h30`. What is no time
/// is left out.
pub fn own_marks(text: &str) -> Vec<u64> {
    let words = text.split([',', ';']).flat_map(|part| {
        // "30 s" is one time, and "5 10" are two.
        let part = part
            .replace(" s", "s")
            .replace(" m", "m")
            .replace(" h", "h");
        let words: Vec<String> = part.split_whitespace().map(String::from).collect();
        words
    });
    let mut marks: Vec<u64> = words
        .filter_map(|word| time(&word.to_lowercase()))
        .collect();
    marks.retain(|mark| (1..=MOST).contains(mark));
    marks.sort_unstable();
    marks.dedup();
    marks
}

fn time(word: &str) -> Option<u64> {
    let number = |text: &str| text.parse::<u32>().ok().map(u64::from);
    if let Some((minutes, seconds)) = word.split_once(':') {
        return Some(number(minutes)? * MINUTE + number(seconds)?);
    }
    if let Some((hours, rest)) = word.split_once('h') {
        let rest = rest.trim_end_matches("min").trim_end_matches('m');
        let minutes = if rest.is_empty() { 0 } else { number(rest)? };
        return Some(number(hours)? * HOUR + minutes * MINUTE);
    }
    if let Some(seconds) = word.strip_suffix('s') {
        return number(seconds);
    }
    let minutes = word.trim_end_matches("min").trim_end_matches('m');
    Some(number(minutes)? * MINUTE)
}

/// Short, because many of them stand next to each other.
fn label(seconds: u64) -> String {
    match (seconds / HOUR, seconds % HOUR / MINUTE, seconds % MINUTE) {
        (0, 0, seconds) => format!("{seconds} s"),
        (0, minutes, 0) => minutes.to_string(),
        (0, minutes, seconds) => format!("{minutes}:{seconds:02}"),
        (hours, 0, 0) => format!("{hours} h"),
        (hours, minutes, _) => format!("{hours}h{minutes:02}"),
    }
}

impl Strip<'_> {
    fn hours(self) -> Vec<(u32, String)> {
        let room = length(self.size, self.has_edit) / if self.today.twelve { WIDEST } else { WIDE };
        self.today.marks(room as usize)
    }

    fn marks(self) -> Vec<(u64, String)> {
        let room = (length(self.size, self.has_edit) / FINGER) as usize;
        if !self.own.is_empty() {
            let own = self.own.iter().take(room.max(1));
            return own.map(|seconds| (*seconds, label(*seconds))).collect();
        }
        let fits = |last: &u8| MARKS.iter().filter(|(_, rank, _)| rank <= last).count() <= room;
        let last = (0..=5).rev().find(fits).unwrap_or(0);
        let marks = MARKS.iter().filter(|(_, rank, _)| *rank <= last);
        marks
            .map(|(seconds, _, text)| (*seconds, text.to_string()))
            .collect()
    }
}

/// Each mark has the same room, and is in the middle of it.
fn place(number: usize, count: usize) -> f32 {
    (number as f32 + 0.5) / count as f32
}

/// The time that is on the strip. Nothing else knows about it before "Done".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub seconds: u64,
    /// The minute of the day at which it ends. Both are kept while the other one is there.
    pub clock: u32,
    pub is_until: bool,
}

impl Choice {
    /// Never zero, because such a timer would be over at once.
    pub fn new(seconds: u64, clock: u32, is_until: bool) -> Self {
        Self {
            seconds: seconds.clamp(1, MOST),
            clock,
            is_until,
        }
    }

    fn touched(&mut self, touch: Touch, strip: Strip) -> Outcome {
        match touch {
            Touch::Cancel => return Outcome::Cancel,
            Touch::Done => return self.done(),
            Touch::Edit => return Outcome::Edit,
            Touch::Value(part) if self.is_until => self.clock = at(part, &strip.hours()),
            Touch::Value(part) => self.seconds = at(part, &strip.marks()),
            Touch::Nothing => {}
        }
        Outcome::Open
    }

    pub fn tap(&mut self, strip: Strip, x: u32) -> Outcome {
        let touch = touch(strip.size, strip.has_edit, x);
        // The word and the time next to the bar.
        self.is_until ^= touch == Touch::Nothing;
        self.touched(touch, strip)
    }

    pub fn swipe(&mut self, strip: Strip, from: u32, to: u32) -> Outcome {
        let is_beside = |x| touch(strip.size, strip.has_edit, x) == Touch::Nothing;
        if is_beside(from) && (is_beside(to) || direction(from, to) == Some(true)) {
            self.is_until = !self.is_until;
            return Outcome::Open;
        }
        self.touched(swipe(strip.size, strip.has_edit, from, to), strip)
    }

    pub fn done(self) -> Outcome {
        if self.is_until {
            Outcome::Until(self.clock)
        } else {
            Outcome::Done(self.seconds)
        }
    }

    /// The second dial changes a small step, all others go from mark to mark.
    pub fn turn(&mut self, strip: Strip, dial: u8, steps: i32) {
        if self.is_until {
            for _ in 0..steps.unsigned_abs().min(1440) {
                self.turn_clock(strip, dial, steps > 0);
            }
            return;
        }
        let marks = strip.marks();
        let marks = marks.iter().map(|mark| mark.0);
        let step = strip.step.max(1);
        for _ in 0..steps.unsigned_abs().min(1440) {
            let now = self.seconds;
            let next = match (dial, steps > 0) {
                (1, true) => Some((now / step + 1) * step),
                (1, false) => Some(((now - 1) / step * step).max(step)),
                (_, true) => marks.clone().find(|mark| *mark > now),
                (_, false) => marks.clone().rfind(|mark| *mark < now),
            };
            self.seconds = next.unwrap_or(now).clamp(1, MOST);
        }
    }

    /// It ends within a day, so it stops at both ends of that.
    fn turn_clock(&mut self, strip: Strip, dial: u8, up: bool) {
        const DAY: u32 = 1440;
        let to = |clock: u32| strip.today.seconds_to(clock);
        let now = to(self.clock);
        // The clock has no seconds here. The other dials go to full hours after the last mark.
        let step = match dial {
            1 => (strip.step / MINUTE).clamp(1, HOUR / MINUTE) as u32,
            _ => 60,
        };
        let round = match up {
            true => (self.clock / step + 1) * step,
            false => (self.clock + DAY - 1) / step * step,
        } % DAY;
        let marks = strip.hours();
        let mut marks = marks.iter().map(|mark| mark.0);
        let next = match (dial, up) {
            (1, _) => Some(round),
            (_, true) => marks.find(|mark| to(*mark) > now).or(Some(round)),
            (_, false) => marks.rfind(|mark| to(*mark) < now).map(|mark| {
                match to(round) > to(mark) && to(round) < now {
                    // Only after the last one there is room for an hour.
                    true if marks_end(strip) < now => round,
                    _ => mark,
                }
            }),
        };
        let Some(next) = next else {
            return;
        };
        if (to(next) > to(self.clock)) == up {
            self.clock = next;
        }
    }

    /// How much of the bar is filled.
    pub fn part(self, strip: Strip) -> f32 {
        if !self.is_until {
            return part(self.seconds, &strip.marks());
        }
        let to = |clock| strip.today.seconds_to(clock);
        let marks = strip.hours().into_iter();
        let marks: Vec<(u64, String)> = marks.map(|(clock, text)| (to(clock), text)).collect();
        part(to(self.clock), &marks)
    }

    /// `part` can still be on its way to the one of this time.
    pub fn draw(self, pen: &mut Pen, name: &str, strip: Strip, part: f32) {
        let labels: Vec<String> = if self.is_until {
            strip.hours().into_iter().map(|mark| mark.1).collect()
        } else {
            strip.marks().into_iter().map(|mark| mark.1).collect()
        };
        let places: Vec<(f32, &str)> = labels
            .iter()
            .enumerate()
            .map(|(number, text)| (place(number, labels.len()), text.as_str()))
            .collect();
        let twelve = strip.today.twelve;
        let (word, _) = strip.today.words(self.clock);
        let room = beside(strip.size);
        let word = if room < 130.0 {
            word.short()
        } else {
            word.full()
        };
        let fits = |text: &str| measure(text, SMALL, false) <= room;
        let note = strip.today.note(self.clock, fits);
        let value = match self.is_until {
            true => until::label(self.clock, twelve),
            false => duration(self.seconds),
        };
        let slider = Slider {
            word: if self.is_until { word } else { "For" },
            lit: usize::from(self.is_until),
            name: if self.is_until { &note } else { name },
            value: &value,
            longest: match (self.is_until, self.seconds < HOUR) {
                (true, _) if twelve => "12:00 AM",
                (true, _) | (_, true) => "59:59",
                _ => "24:00:00",
            },
            part,
            marks: &places,
            has_edit: strip.has_edit,
        };
        slider.draw(pen);
    }
}

/// How many seconds it is to the last time of the day on the bar.
fn marks_end(strip: Strip) -> u64 {
    let last = strip.hours().last().map(|mark| mark.0);
    last.map_or(0, |last| strip.today.seconds_to(last))
}

/// The mark at a place on the bar.
fn at<T: Copy>(part: f32, marks: &[(T, String)]) -> T {
    let number = (part * marks.len() as f32) as usize;
    marks[number.min(marks.len() - 1)].0
}

/// There are times between two marks too, from the settings, the minutes and the digits.
fn part(seconds: u64, marks: &[(u64, String)]) -> f32 {
    let count = marks.len();
    let next = marks.iter().position(|(mark, _)| seconds <= *mark);
    let of = |number: usize| (marks[number].0, place(number, count));
    let before = match next {
        Some(0) => (0, 0.0),
        Some(next) => of(next - 1),
        None => of(count - 1),
    };
    let after = next.map_or((MOST, 1.0), of);
    let inside = (seconds - before.0) as f32 / (after.0 - before.0).max(1) as f32;
    before.1 + (after.1 - before.1) * inside
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dress::Dress;
    use crate::pen::tests::{check, save};
    use jiff::tz::TimeZone;
    use serde_json::json;
    use std::sync::LazyLock;
    use std::time::{Duration, SystemTime};
    use usrdeck_core::model::Look;

    /// 15:33:46
    static TODAY: LazyLock<Today> = LazyLock::new(|| today(false));

    fn today(twelve: bool) -> Today {
        let wall = SystemTime::UNIX_EPOCH + Duration::from_secs(15 * HOUR + 33 * 60 + 46);
        Today::new(wall, TimeZone::UTC, twelve)
    }

    fn new(seconds: u64) -> Choice {
        Choice::new(seconds, 16 * 60, false)
    }

    fn strip(width: u32, has_edit: bool) -> Strip<'static> {
        Strip {
            size: (width, 100),
            has_edit,
            own: &[],
            step: MINUTE,
            today: &TODAY,
        }
    }

    #[test]
    fn a_finger_reaches_every_mark_and_nothing_between() {
        for (width, has_edit) in [(800, false), (800, true), (1200, false), (1200, true)] {
            let strip = strip(width, has_edit);
            let all = strip.marks();
            let marks: Vec<u64> = all.iter().map(|mark| mark.0).collect();
            assert!(marks.contains(&MINUTE) && marks.contains(&(2 * HOUR)));
            assert_eq!(marks.len() == MARKS.len(), width == 1200, "{marks:?}");
            let mut hits = std::collections::BTreeMap::new();
            for x in 0..width {
                let mut choice = new(77);
                if choice.tap(strip, x) == Outcome::Open && choice.seconds != 77 {
                    *hits.entry(choice.seconds).or_insert(0) += 1;
                }
            }
            assert_eq!(hits.keys().copied().collect::<Vec<_>>(), marks);
            assert!(hits.values().all(|pixels| *pixels >= 35), "{hits:?}");
            for (number, mark) in marks.iter().enumerate() {
                let end = part(*mark, &all);
                assert!((end - place(number, all.len())).abs() < 0.001);
            }
            let parts: Vec<f32> = (1..=1440).map(|minutes| part(minutes * 60, &all)).collect();
            assert!(parts.is_sorted() && parts[1439] <= 1.0);
        }
    }

    #[test]
    fn dials_go_to_marks_or_minutes() {
        let turned = |from, dial, steps| {
            let mut choice = new(from);
            choice.turn(strip(800, true), dial, steps);
            choice.seconds / 60
        };
        assert_eq!(turned(300, 0, 1), 10);
        assert_eq!(turned(300, 0, -1), 3);
        assert_eq!(turned(420, 2, 1), 10);
        assert_eq!(turned(420, 3, -1), 5);
        assert_eq!(turned(420, 0, -9), 1);
        assert_eq!(turned(300, 1, 2), 7);
        assert_eq!(turned(330, 1, 1), 6);
        assert_eq!(turned(330, 1, -1), 5);
        assert_eq!(turned(300, 1, -9), 1);
        assert_eq!(turned(MOST - 60, 1, 9), 1440);
    }

    #[test]
    fn only_done_gives_a_time() {
        let strip = strip(800, false);
        let most = strip.marks().last().unwrap().0;
        let mut choice = new(300);
        assert_eq!(choice.tap(strip, 450), Outcome::Open);
        let new = choice.seconds;
        assert_ne!(new, 300);
        assert_eq!(choice.tap(strip, 20), Outcome::Cancel);
        assert_eq!(choice.tap(strip, 780), Outcome::Done(new));
        assert_eq!(choice.swipe(strip, 450, 799), Outcome::Open);
        assert_eq!(choice.seconds, most);
        // From a button to the bar, the finger wanted the bar.
        assert_eq!(choice.swipe(strip, 780, 450), Outcome::Open);
        assert_eq!(choice.seconds, new);
        // A finger that moved a little on a button still pressed it.
        assert_eq!(choice.swipe(strip, 760, 795), Outcome::Done(new));
    }

    #[test]
    fn people_choose_their_own_times() {
        let minutes = |text| -> Vec<f64> {
            let marks = own_marks(text).into_iter();
            marks.map(|seconds| seconds as f64 / 60.0).collect()
        };
        assert_eq!(minutes("25, 2,7 , 7"), [2.0, 7.0, 25.0]);
        assert_eq!(minutes("2 7 25"), [2.0, 7.0, 25.0]);
        assert_eq!(
            minutes("30s; 1:30, 1h, 1h30, 5 min, 45 s"),
            [0.5, 0.75, 1.5, 5.0, 60.0, 90.0]
        );
        assert!(minutes("").is_empty() && minutes("tea, -3, 0, 99999, h").is_empty());

        let own = own_marks("30s, 7, 1h30, 24h");
        let strip = Strip {
            own: &own,
            step: 30,
            ..strip(800, true)
        };
        let labels: Vec<String> = strip.marks().into_iter().map(|mark| mark.1).collect();
        assert_eq!(labels, ["30 s", "7", "1h30", "24 h"]);
        let mut choice = new(300);
        choice.turn(strip, 0, 1);
        assert_eq!(choice.seconds, 420);
        choice.turn(strip, 1, 1);
        assert_eq!(choice.seconds, 450);
        choice.turn(strip, 0, 9);
        assert_eq!(choice.seconds, MOST);
        assert!(choice.part(strip) <= 1.0);
        let mut pen = Pen::new(800, 100);
        choice.draw(&mut pen, "Tea", strip, choice.part(strip));
        let drawing = pen.finish();
        check(&drawing, 800, 100);
        save(&drawing, "set-own", 800, 100);
        let many: Vec<u64> = (1..=60).map(|minute| minute * 60).collect();
        let strip = Strip {
            own: &many,
            ..strip
        };
        assert!((5..20).contains(&strip.marks().len()));
    }

    #[test]
    fn a_time_of_the_day_is_on_the_bar_too() {
        for (width, has_edit) in [(800, true), (1200, true), (1200, false)] {
            let strip = strip(width, has_edit);
            let marks: Vec<u32> = strip.hours().iter().map(|mark| mark.0).collect();
            assert_eq!(marks[..5], [945, 960, 975, 990, 1020]);
            let mut hits = std::collections::BTreeMap::new();
            for x in 0..width {
                let mut choice = Choice::new(77, 1, true);
                choice.tap(strip, x);
                if choice.is_until && choice.clock != 1 {
                    *hits.entry(choice.clock).or_insert(0) += 1;
                }
            }
            let mut found: Vec<u32> = hits.keys().copied().collect();
            found.sort_by_key(|clock| TODAY.seconds_to(*clock));
            assert_eq!(found, marks);
            assert!(hits.values().all(|pixels| *pixels >= 47), "{hits:?}");
            for (number, clock) in marks.iter().enumerate() {
                let part = Choice::new(77, *clock, true).part(strip);
                assert!((part - place(number, marks.len())).abs() < 0.001);
            }
        }
        // The word and the time beside the bar go from one kind to the other.
        let strip = strip(800, true);
        let mut choice = new(300);
        assert_eq!(choice.tap(strip, 130), Outcome::Open);
        assert_eq!(choice.done(), Outcome::Until(960));
        choice.swipe(strip, 160, 70);
        assert_eq!(choice.done(), Outcome::Done(300));
        choice.swipe(strip, 100, 160);
        assert!(choice.is_until);
        let turned = |from, dial, steps| {
            let mut choice = Choice::new(300, from, true);
            choice.turn(strip, dial, steps);
            until::label(choice.clock, false)
        };
        assert_eq!(turned(960, 0, 1), "16:15");
        assert_eq!(turned(960, 0, -5), "15:45");
        assert_eq!(turned(960, 1, 2), "16:02");
        // Not to a time that is over, and not further than a day.
        assert_eq!(turned(960, 1, -99), "15:34");
        assert_eq!(turned(960, 1, 1440), "15:33");
        assert_eq!(turned(960, 0, 99), "15:00");
        assert_eq!(turned(8 * 60 + 20, 0, -1), "8:00");
        assert_eq!(turned(8 * 60, 0, -1), "7:00");
    }

    #[test]
    fn it_fits_on_every_strip() {
        for (name, seconds) in [
            ("", 5),
            ("Tea", 300),
            ("Break", 1800),
            ("A very long name for a timer", 45_296),
            ("Day", MOST),
        ] {
            for width in [400, 600, 800, 1200] {
                for has_edit in [false, true] {
                    let color = if has_edit { "" } else { "#ffd84a" };
                    let settings = json!({"progress_color": color});
                    let dress = Dress::new(&settings, &Look::default());
                    let mut pen = Pen::new(width, 100).dressed(dress);
                    let (strip, choice) = (strip(width, has_edit), new(seconds));
                    choice.draw(&mut pen, name, strip, choice.part(strip));
                    let drawing = pen.finish();
                    check(&drawing, width, 100);
                    save(&drawing, &format!("set-{seconds}-{has_edit}"), width, 100);
                }
            }
        }
        for (name, twelve, clock) in [("until", false, 960), ("tomorrow", true, 930)] {
            for width in [400, 600, 800, 1200] {
                let today = today(twelve);
                let strip = Strip {
                    today: &today,
                    ..strip(width, true)
                };
                let choice = Choice::new(300, clock, true);
                let mut pen = Pen::new(width, 100);
                choice.draw(&mut pen, "Tea", strip, choice.part(strip));
                let drawing = pen.finish();
                check(&drawing, width, 100);
                // Every time on the bar has its name.
                let shown = format!("{drawing:?}");
                for (_, label) in strip.hours() {
                    assert!(shown.contains(&format!("{label:?}")), "{label} at {width}");
                }
                save(&drawing, &format!("set-{name}"), width, 100);
            }
        }
    }
}
