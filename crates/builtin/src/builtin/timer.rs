// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A timer and a stopwatch. Both go on while another page is open.

use std::collections::HashMap;
use std::time::{Duration, SystemTime};

use serde_json::Value;
use usrdeck_core::action::ActionInfo;
use zbus::zvariant::Variant;

use super::{Action, Context, Now};
use crate::fields;
use crate::pen::{ACCENT, DANGER, DIGIT, MUTED, Pen, TEXT, YELLOW, area, duration, size};
use crate::worker::{Out, number, spawn, switch, text};

/// Held at least this long, a key resets.
const LONG: Duration = Duration::from_millis(600);

pub fn timer_info() -> ActionInfo {
    let steps = "Press to start and pause, hold to reset. A dial changes the time.";
    fields::action(
        "builtin/timer",
        "Timer",
        "Time",
        "timer",
        fields::ALL,
        steps,
        vec![
            fields::number("minutes", "Minutes", 5, (0, 1439, 1)),
            fields::number("seconds", "Seconds", 0, (0, 59, 1)),
            fields::text("name", "Name", "Tea"),
            fields::switch("notify", "Notification at the end", true),
        ],
    )
}

pub fn stopwatch_info() -> ActionInfo {
    fields::action(
        "builtin/stopwatch",
        "Stopwatch",
        "Time",
        "clock-clockwise",
        fields::ALL,
        "Press to start and pause, hold to reset",
        vec![fields::text("name", "Name", "Run")],
    )
}

/// Tells a short press from a long one. The long one already counts while the key is down.
#[derive(Default)]
struct Press {
    since: Option<Duration>,
}

impl Press {
    fn down(&mut self, now: Now) {
        self.since = Some(now.boot);
    }

    /// Whether it is long by now. True only once.
    fn long(&mut self, now: Now) -> bool {
        let long = self.since.is_some_and(|since| now.boot >= since + LONG);
        if long {
            self.since = None;
        }
        long
    }

    /// Whether it was a short press.
    fn up(&mut self) -> bool {
        self.since.take().is_some()
    }

    fn next(&self) -> Option<Duration> {
        self.since.map(|since| since + LONG)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Ready,
    Runs { end: Duration },
    Paused { left: Duration },
    Over,
}

pub struct Timer {
    /// From the settings.
    set: Duration,
    /// Changed with a dial.
    whole: Duration,
    state: State,
    name: String,
    notify: bool,
    press: Press,
}

impl Timer {
    pub fn new() -> Self {
        let set = Duration::from_secs(300);
        Self {
            set,
            whole: set,
            state: State::Ready,
            name: String::new(),
            notify: true,
            press: Press::default(),
        }
    }

    fn left(&self, now: Now) -> Duration {
        match self.state {
            State::Ready => self.whole,
            State::Runs { end } => end.saturating_sub(now.boot),
            State::Paused { left } => left,
            State::Over => Duration::ZERO,
        }
    }

    fn toggle(&mut self, now: Now) {
        let left = self.left(now);
        self.state = match self.state {
            State::Runs { .. } => State::Paused { left },
            State::Over => {
                self.whole = self.set;
                State::Ready
            }
            _ if left.is_zero() => State::Ready,
            _ => State::Runs {
                end: now.boot + left,
            },
        };
    }

    fn reset(&mut self) {
        self.whole = self.set;
        self.state = State::Ready;
    }

    /// One minute for each step, or ten seconds below one minute.
    fn change(&mut self, steps: i32, now: Now) {
        let left = self.left(now).as_secs_f64().ceil() as i64;
        let step = if left < 60 || left == 60 && steps < 0 {
            10
        } else {
            60
        };
        let left = (left + i64::from(steps) * step).clamp(0, 86_400) as u64;
        let left = Duration::from_secs(left);
        match &mut self.state {
            State::Runs { end } => *end = now.boot + left,
            State::Paused { left: paused } => *paused = left,
            State::Ready | State::Over => self.state = State::Ready,
        }
        self.whole = match self.state {
            State::Ready => left,
            _ => self.whole.max(left),
        };
    }
}

impl Action for Timer {
    fn settings(&mut self, settings: &Value) {
        let minutes = number(settings, "minutes", 5.0).clamp(0.0, 1439.0) as u64;
        let seconds = number(settings, "seconds", 0.0).clamp(0.0, 59.0) as u64;
        let set = Duration::from_secs(minutes * 60 + seconds);
        if set != self.set {
            self.set = set;
            self.reset();
        }
        self.name = text(settings, "name", "").into();
        self.notify = switch(settings, "notify", true);
    }

    fn press(&mut self, cx: &Context) {
        self.press.down(cx.now);
    }

    fn release(&mut self, cx: &Context) {
        if self.press.up() {
            self.toggle(cx.now);
        }
    }

    fn turn(&mut self, steps: i32, _pressed: bool, cx: &Context) {
        self.change(steps, cx.now);
    }

    fn tap(&mut self, long: bool, cx: &Context) {
        if long {
            self.reset();
        } else {
            self.toggle(cx.now);
        }
    }

    fn tick(&mut self, cx: &Context) {
        if self.press.long(cx.now) {
            self.reset();
        }
        if matches!(self.state, State::Runs { end } if end <= cx.now.boot) {
            self.state = State::Over;
            if self.notify {
                let name = if self.name.is_empty() {
                    "Timer"
                } else {
                    &self.name
                };
                notify(name, "The time is over.", cx.out);
            }
        }
    }

    fn draw(&mut self, pen: &mut Pen, now: Now) {
        // Rounded up, so 5:00 stays for a whole second and 0:00 means that it is over.
        let left = self.left(now);
        let seconds = left.as_secs_f64().ceil() as u64;
        let part = left.as_secs_f32() / self.whole.as_secs_f32().max(1.0);
        let color = match self.state {
            State::Over => DANGER,
            State::Paused { .. } => YELLOW,
            _ => ACCENT,
        };
        let icon = match self.state {
            State::Runs { .. } => "pause",
            State::Over => "bell-ringing",
            _ => "play",
        };
        let part = if self.state == State::Over { 1.0 } else { part };
        let digits = if self.state == State::Over {
            DANGER
        } else {
            TEXT
        };
        face(
            pen,
            &self.name,
            "Timer",
            icon,
            &duration(seconds),
            digits,
            Some((part, color)),
        );
    }

    fn next(&self, now: Now, shown: bool) -> Option<SystemTime> {
        let change = match self.state {
            State::Runs { end } if shown => {
                let left = end.saturating_sub(now.boot);
                // To the moment where the rounded seconds change.
                let part = Duration::from_nanos(u64::from(left.subsec_nanos()));
                let wait = if part.is_zero() {
                    left.min(Duration::from_secs(1))
                } else {
                    part
                };
                Some(now.boot + wait)
            }
            State::Runs { end } => Some(end),
            _ => None,
        };
        earliest(now, [change, self.press.next()])
    }

    fn stays(&self) -> bool {
        self.state != State::Ready
    }
}

pub struct Stopwatch {
    /// Up to the last pause.
    before: Duration,
    since: Option<Duration>,
    name: String,
    press: Press,
}

impl Stopwatch {
    pub fn new() -> Self {
        Self {
            before: Duration::ZERO,
            since: None,
            name: String::new(),
            press: Press::default(),
        }
    }

    fn passed(&self, now: Now) -> Duration {
        let running = self.since.map(|since| now.boot.saturating_sub(since));
        self.before + running.unwrap_or_default()
    }

    fn toggle(&mut self, now: Now) {
        self.before = self.passed(now);
        self.since = match self.since {
            Some(_) => None,
            None => Some(now.boot),
        };
    }

    fn reset(&mut self) {
        self.before = Duration::ZERO;
        self.since = None;
    }
}

impl Action for Stopwatch {
    fn settings(&mut self, settings: &Value) {
        self.name = text(settings, "name", "").into();
    }

    fn press(&mut self, cx: &Context) {
        self.press.down(cx.now);
    }

    fn release(&mut self, cx: &Context) {
        if self.press.up() {
            self.toggle(cx.now);
        }
    }

    fn tap(&mut self, long: bool, cx: &Context) {
        if long {
            self.reset();
        } else {
            self.toggle(cx.now);
        }
    }

    fn tick(&mut self, cx: &Context) {
        if self.press.long(cx.now) {
            self.reset();
        }
    }

    fn draw(&mut self, pen: &mut Pen, now: Now) {
        let icon = if self.since.is_some() {
            "pause"
        } else {
            "play"
        };
        let passed = duration(self.passed(now).as_secs());
        face(pen, &self.name, "Stopwatch", icon, &passed, TEXT, None);
    }

    fn next(&self, now: Now, shown: bool) -> Option<SystemTime> {
        let passed = self.passed(now);
        let left = Duration::from_secs(passed.as_secs() + 1) - passed;
        let change = self.since.filter(|_| shown).map(|_| now.boot + left);
        earliest(now, [change, self.press.next()])
    }

    fn stays(&self) -> bool {
        self.since.is_some() || !self.before.is_zero()
    }
}

/// The alarm uses the wall clock. It rings early when somebody sets the clock, and that is fine.
fn earliest(now: Now, times: [Option<Duration>; 2]) -> Option<SystemTime> {
    let next = times.into_iter().flatten().min()?;
    Some(now.wall + next.saturating_sub(now.boot))
}

/// Digits, an icon that says what a press does, and what is left.
fn face(
    pen: &mut Pen,
    name: &str,
    kind: &str,
    icon: &str,
    digits: &str,
    color: &str,
    part: Option<(f32, &str)>,
) {
    let letters = digits.chars().count() as f32 * DIGIT;
    if pen.height >= 110.0 {
        if let Some((part, color)) = part {
            pen.ring(area(8.0, 8.0, 104.0, 104.0), part, 7.0, color);
        }
        let large = f32::min(80.0 / letters, 32.0);
        pen.icon(area(48.0, 24.0, 24.0, 24.0), icon, MUTED);
        let line = area(10.0, 48.0, 100.0, 34.0);
        pen.text(line, digits, size(large).digits().center().color(color));
        pen.text(
            area(26.0, 84.0, 68.0, 18.0),
            name,
            size(13.0).center().color(MUTED),
        );
        return;
    }
    let edge = if pen.width < 160.0 { 6.0 } else { 14.0 };
    let inner = pen.width - 2.0 * edge;
    let wide = pen.width >= 340.0;
    let bottom = if part.is_some() { 78.0 } else { 92.0 };
    let title = if name.is_empty() { kind } else { name };
    if wide {
        let line = area(edge, 8.0, inner * 0.5, bottom - 8.0);
        let large = f32::min(line.width / letters, 58.0);
        pen.text(line, digits, size(large).digits().color(color));
        let left = edge + inner * 0.5 + 16.0;
        let middle = 8.0 + (bottom - 8.0) / 2.0;
        pen.icon(
            area(pen.width - edge - 36.0, middle - 18.0, 36.0, 36.0),
            icon,
            MUTED,
        );
        let line = area(left, middle - 15.0, pen.width - edge - 48.0 - left, 30.0);
        pen.text(line, title, size(20.0).bold().right());
    } else {
        pen.icon(area(edge, 10.0, 18.0, 18.0), icon, MUTED);
        pen.text(
            area(edge + 26.0, 9.0, inner - 26.0, 20.0),
            title,
            size(14.0).color(MUTED),
        );
        let line = area(edge, 30.0, inner, bottom - 32.0);
        let large = f32::min(inner / letters, 46.0);
        pen.text(line, digits, size(large).digits().center().color(color));
    }
    if let Some((part, color)) = part {
        pen.bar(area(edge, 82.0, inner, 8.0), part, color);
    }
}

/// Through the notification service of the desktop, which also plays the sound.
fn notify(title: &str, body: &str, out: &Out) {
    let (title, body, out) = (title.to_string(), body.to_string(), out.clone());
    spawn("notification", move || {
        let sent = zbus::block_on(async {
            let bus = zbus::Connection::session().await?;
            let hints = HashMap::from([("sound-name", Variant::from("alarm-clock-elapsed"))]);
            let no_actions: [&str; 0] = [];
            bus.call_method(
                Some("org.freedesktop.Notifications"),
                "/org/freedesktop/Notifications",
                Some("org.freedesktop.Notifications"),
                "Notify",
                &(
                    "usrdeck",
                    0u32,
                    "alarm-symbolic",
                    title,
                    body,
                    no_actions,
                    hints,
                    -1i32,
                ),
            )
            .await
        });
        if let Err(error) = sent {
            out.log(format!("The notification was not shown: {error}"));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pen::tests::{check, save};
    use serde_json::json;

    fn at(seconds: f64) -> Now {
        Now {
            wall: SystemTime::UNIX_EPOCH + Duration::from_secs_f64(1000.0 + seconds),
            boot: Duration::from_secs_f64(50.0 + seconds),
        }
    }

    #[test]
    fn a_timer_runs_pauses_and_goes_on() {
        let mut timer = Timer::new();
        timer.settings(&json!({"minutes": 1}));
        assert!(!timer.stays());
        timer.toggle(at(0.0));
        assert_eq!(timer.left(at(10.0)).as_secs(), 50);
        // The seconds change in half a second, the end is far away.
        assert_eq!(timer.next(at(10.5), true), Some(at(11.0).wall));
        assert_eq!(timer.next(at(10.5), false), Some(at(60.0).wall));
        timer.toggle(at(20.0));
        assert_eq!(timer.left(at(500.0)).as_secs(), 40);
        assert_eq!(timer.next(at(500.0), true), None);
        timer.toggle(at(500.0));
        assert_eq!(timer.left(at(510.0)).as_secs(), 30);
        assert!(timer.stays());
    }

    #[test]
    fn a_dial_changes_the_time() {
        let mut timer = Timer::new();
        timer.settings(&json!({"minutes": 2}));
        timer.change(1, at(0.0));
        assert_eq!(timer.whole.as_secs(), 180);
        timer.change(-2, at(0.0));
        timer.change(-1, at(0.0));
        assert_eq!(timer.whole.as_secs(), 50);
        timer.change(-9, at(0.0));
        assert_eq!(timer.whole.as_secs(), 0);
        timer.toggle(at(0.0));
        assert_eq!(timer.state, State::Ready);
    }

    #[test]
    fn a_stopwatch_adds_up() {
        let mut watch = Stopwatch::new();
        watch.toggle(at(0.0));
        assert_eq!(watch.next(at(1.25), true), Some(at(2.0).wall));
        watch.toggle(at(3.0));
        watch.toggle(at(10.0));
        assert_eq!(watch.passed(at(12.0)).as_secs(), 5);
        watch.reset();
        assert!(!watch.stays());
    }

    #[test]
    fn a_long_press_is_not_a_short_one() {
        let mut press = Press::default();
        press.down(at(0.0));
        assert!(!press.long(at(0.5)));
        assert!(press.long(at(0.6)));
        assert!(!press.up());
        press.down(at(1.0));
        assert!(press.up());
    }

    #[test]
    fn faces_fit() {
        for (width, height) in [(120, 120), (100, 100), (200, 100), (400, 100), (800, 100)] {
            for name in ["", "Something with a long name"] {
                let mut pen = Pen::new(width, height);
                face(
                    &mut pen,
                    name,
                    "Timer",
                    "play",
                    "23:59:59",
                    TEXT,
                    Some((0.5, ACCENT)),
                );
                let drawing = pen.finish();
                check(&drawing, width, height);
                save(&drawing, "timer", width, height);
            }
        }
    }
}
