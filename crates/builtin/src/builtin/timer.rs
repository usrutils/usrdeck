// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A timer and a stopwatch. Both go on while another page is open.

use std::collections::HashMap;
use std::time::{Duration, SystemTime};

use serde_json::Value;
use usrdeck_core::action::ActionInfo;
use usrdeck_core::model::Look;
use usrdeck_core::provider::{FromProvider, PanelChange, PanelEvent};
use zbus::zvariant::Variant;

use super::set_time::{Choice, MOST, Outcome};
use super::{Action, Context, Now};
use crate::dress::{self, Dress, Progress};
use crate::fields;
use crate::flip::{self, Kinds};
use crate::pen::{ACCENT, DANGER, DIGIT, MUTED, Pen, TEXT, YELLOW, area, duration, size};
use crate::slider;
use crate::worker::{Out, number, spawn, switch, text};

/// Held at least this long, a key resets.
const LONG: Duration = Duration::from_millis(600);
/// How long the strip says that the timer has started.
const SUCCESS: Duration = Duration::from_millis(700);

pub fn timer_info() -> ActionInfo {
    let steps = "Press to start and pause, hold to reset. A dial changes the time.";
    let mut settings = vec![
        fields::number("minutes", "Minutes", 5, (0, 1439, 1)),
        fields::number("seconds", "Seconds", 0, (0, 59, 1)),
        fields::note(
            fields::choice(
                "press",
                "A press",
                &[
                    ("toggle", "Start and pause"),
                    ("set", "Set the time on the touch strip"),
                ],
            ),
            "While the timer runs, a press always pauses it. Hold it to reset, then press to set a new time.",
        ),
        fields::text("name", "Name", "Tea"),
        dress::long_field(),
        fields::switch("notify", "Notification at the end", true),
        flip::field(),
    ];
    settings.extend(dress::progress_fields());
    fields::action(
        "builtin/timer",
        "Timer",
        "Time",
        "timer",
        fields::ALL,
        steps,
        settings,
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
        vec![
            fields::text("name", "Name", "Run"),
            dress::long_field(),
            flip::field(),
        ],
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

/// The large control over the strip.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Panel {
    choice: Choice,
    /// None until it is open.
    size: Option<(u32, u32)>,
    /// The timer has started, and the strip shows it until then.
    ends: Option<Duration>,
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
    kinds: Kinds,
    /// A press opens the panel.
    sets: bool,
    panel: Option<Panel>,
    dress: Dress,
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
            kinds: Kinds::default(),
            sets: false,
            panel: None,
            dress: Dress::default(),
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
        let left = (left + i64::from(steps) * step).clamp(0, MOST as i64) as u64;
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

impl Timer {
    fn pressed(&mut self, cx: &Context) {
        if self.panel.is_some() {
            // The same key again: away with it, and nothing has changed.
            self.close(cx);
        } else if self.sets && self.state == State::Ready {
            self.panel = Some(Panel {
                choice: Choice::new(self.whole.as_secs()),
                size: None,
                ends: None,
            });
            tell(cx, PanelChange::Open);
        } else {
            self.toggle(cx.now);
        }
    }

    fn close(&mut self, cx: &Context) {
        self.panel = None;
        tell(cx, PanelChange::Close);
    }

    fn draw_panel(&self, cx: &Context) {
        let Some(panel) = self.panel else {
            return;
        };
        let Some((width, height)) = panel.size else {
            return;
        };
        let mut pen = Pen::new(width, height).dressed(self.dress.clone());
        if panel.ends.is_some() {
            let time = duration(self.whole.as_secs());
            slider::success(&mut pen, &format!("Started: {time}"));
        } else {
            panel.choice.draw(&mut pen, &self.name);
        }
        let drawing = pen.finish();
        tell(cx, PanelChange::Draw { drawing });
    }

    fn chosen(&mut self, outcome: Outcome, cx: &Context) {
        match outcome {
            Outcome::Open => {}
            Outcome::Cancel => self.close(cx),
            Outcome::Done(seconds) => {
                self.whole = Duration::from_secs(seconds);
                self.state = State::Runs {
                    end: cx.now.boot + self.whole,
                };
                if let Some(panel) = &mut self.panel {
                    panel.ends = Some(cx.now.boot + SUCCESS);
                }
            }
        }
        self.draw_panel(cx);
    }

    fn paint(&self, pen: &mut Pen, now: Now) {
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
        self.kinds = Kinds::new(settings);
        self.notify = switch(settings, "notify", true);
        self.sets = text(settings, "press", "toggle") == "set";
        self.dress = Dress::new(settings, &Look::default());
    }

    fn press(&mut self, cx: &Context) {
        self.press.down(cx.now);
    }

    fn release(&mut self, cx: &Context) {
        if self.press.up() {
            self.pressed(cx);
        }
    }

    fn turn(&mut self, steps: i32, _pressed: bool, cx: &Context) {
        self.change(steps, cx.now);
    }

    fn tap(&mut self, long: bool, cx: &Context) {
        if long {
            self.reset();
        } else {
            self.pressed(cx);
        }
    }

    fn panel(&mut self, event: PanelEvent, cx: &Context) {
        if let PanelEvent::Refused { .. } = event {
            // Without a strip the press does what it always did.
            if self.panel.take().is_some() {
                self.toggle(cx.now);
            }
            return;
        }
        if event == PanelEvent::Closed {
            self.panel = None;
            return;
        }
        let Some(panel) = &mut self.panel else {
            return;
        };
        if let PanelEvent::Opened { width, height, .. } = event {
            panel.size = Some((width, height));
            self.draw_panel(cx);
            return;
        }
        let Some(size) = panel.size.filter(|_| panel.ends.is_none()) else {
            return;
        };
        let choice = &mut panel.choice;
        let outcome = match event {
            PanelEvent::Tap { x, .. } => choice.tap(size, x),
            PanelEvent::Swipe { from, to } => choice.swipe(size, from.0, to.0),
            PanelEvent::Turn { dial, steps, .. } => {
                choice.turn(dial, steps);
                Outcome::Open
            }
            PanelEvent::Press { .. } => choice.done(),
            _ => Outcome::Open,
        };
        self.chosen(outcome, cx);
    }

    fn tick(&mut self, cx: &Context) {
        if self
            .panel
            .and_then(|panel| panel.ends)
            .is_some_and(|ends| ends <= cx.now.boot)
        {
            self.close(cx);
        }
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
        self.paint(pen, now);
        if matches!(self.state, State::Runs { .. }) {
            let left = self.left(now).as_secs_f64();
            let passed = Duration::from_secs_f64(left.ceil() - left);
            animated(pen, now, passed, &self.kinds, |pen, now| {
                self.paint(pen, now)
            });
        }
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
        let ends = self.panel.and_then(|panel| panel.ends);
        earliest(now, [change, self.press.next(), ends])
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
    kinds: Kinds,
}

impl Stopwatch {
    pub fn new() -> Self {
        Self {
            before: Duration::ZERO,
            since: None,
            name: String::new(),
            press: Press::default(),
            kinds: Kinds::default(),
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

impl Stopwatch {
    fn paint(&self, pen: &mut Pen, now: Now) {
        let icon = if self.since.is_some() {
            "pause"
        } else {
            "play"
        };
        let passed = duration(self.passed(now).as_secs());
        face(pen, &self.name, "Stopwatch", icon, &passed, TEXT, None);
    }
}

impl Action for Stopwatch {
    fn settings(&mut self, settings: &Value) {
        self.name = text(settings, "name", "").into();
        self.kinds = Kinds::new(settings);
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
        self.paint(pen, now);
        if self.since.is_some() {
            let passed = Duration::from_nanos(self.passed(now).subsec_nanos().into());
            animated(pen, now, passed, &self.kinds, |pen, now| {
                self.paint(pen, now)
            });
        }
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

fn tell(cx: &Context, change: PanelChange) {
    let item = cx.item.to_string();
    cx.out.send(FromProvider::Panel { item, change });
}

/// The alarm uses the wall clock. It rings early when somebody sets the clock, and that is fine.
fn earliest<const N: usize>(now: Now, times: [Option<Duration>; N]) -> Option<SystemTime> {
    let next = times.into_iter().flatten().min()?;
    Some(now.wall + next.saturating_sub(now.boot))
}

/// `passed` is the time since the last second changed.
fn animated(
    pen: &mut Pen,
    now: Now,
    passed: Duration,
    kinds: &Kinds,
    paint: impl Fn(&mut Pen, Now),
) {
    if passed >= flip::TIME || !kinds.is_on() {
        return;
    }
    let before = passed + Duration::from_millis(1);
    let Some(boot) = now.boot.checked_sub(before) else {
        return;
    };
    let mut old = Pen::new(pen.width as u32, pen.height as u32).dressed(pen.dress.clone());
    paint(&mut old, Now { boot, ..now });
    flip::animate(pen, old.finish(), kinds, passed);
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
    // `4:05` has only the last places of a longer time.
    let places = "Hh:Mm:Ss";
    let places = &places[places.len().saturating_sub(digits.len())..];
    let progress = part.map(|_| pen.dress.progress);
    let (part, level) = part.unwrap_or((0.0, ACCENT));
    if progress == Some(Progress::Background) {
        pen.flood(part, level);
    }
    let has_bar = progress == Some(Progress::Bar);
    let has_pie = progress == Some(Progress::Pie);
    let muted = if progress == Some(Progress::Background) {
        TEXT
    } else {
        MUTED
    };
    if pen.height >= 110.0 {
        let room = if has_bar {
            let color = pen.dress.tone(level);
            pen.ring(area(8.0, 8.0, 104.0, 104.0), part, 7.0, &color);
            80.0
        } else {
            108.0
        };
        if has_pie {
            pen.pie(area(39.0, 6.0, 42.0, 42.0), part, level);
        } else {
            pen.symbol(area(48.0, 22.0, 24.0, 24.0), icon, muted);
        }
        let large = f32::min(room / letters, if has_bar { 32.0 } else { 36.0 });
        let line = area(6.0, 49.0, 108.0, 34.0);
        pen.marked(
            line,
            digits,
            places,
            size(large).digits().center().color(color),
        );
        let width = if has_bar { 68.0 } else { 108.0 };
        let line = area(
            (120.0 - width) / 2.0,
            84.0,
            width,
            if has_bar { 18.0 } else { 24.0 },
        );
        pen.name(line, name, size(13.0).center().color(muted));
        return;
    }
    let edge = if pen.width < 160.0 { 6.0 } else { 14.0 };
    let mut inner = pen.width - 2.0 * edge;
    let wide = pen.width >= 340.0;
    let title = if name.is_empty() { kind } else { name };
    // On the smallest widgets the digits need all the width.
    if has_pie && pen.width >= 160.0 {
        let side = if wide { 64.0 } else { 48.0 };
        let y = if wide { 18.0 } else { 40.0 };
        pen.pie(area(pen.width - edge - side, y, side, side), part, level);
        inner -= side + 10.0;
    }
    let end = edge + inner;
    let bottom = if has_bar { 78.0 } else { 92.0 };
    if wide {
        let line = area(edge, 8.0, inner * 0.5, bottom - 8.0);
        let large = f32::min(line.width / letters, 58.0);
        pen.marked(line, digits, places, size(large).digits().color(color));
        let left = edge + inner * 0.5 + 16.0;
        let middle = 8.0 + (bottom - 8.0) / 2.0;
        pen.symbol(area(end - 36.0, middle - 18.0, 36.0, 36.0), icon, muted);
        let line = area(left, middle - 15.0, end - 48.0 - left, 30.0);
        pen.name(line, title, size(20.0).bold().right());
    } else {
        pen.symbol(area(edge, 10.0, 18.0, 18.0), icon, muted);
        let line = area(edge + 26.0, 8.0, pen.width - 2.0 * edge - 26.0, 22.0);
        pen.name(line, title, size(14.0).color(muted));
        if has_pie && pen.width < 160.0 {
            let side = 26.0;
            pen.pie(
                area((pen.width - side) / 2.0, 70.0, side, side),
                part,
                level,
            );
        }
        let bottom = if has_pie && pen.width < 160.0 {
            70.0
        } else {
            bottom
        };
        let line = area(edge, 30.0, inner, bottom - 32.0);
        let large = f32::min(inner / letters, 46.0);
        pen.marked(
            line,
            digits,
            places,
            size(large).digits().center().color(color),
        );
    }
    if has_bar {
        let color = pen.dress.tone(level);
        pen.bar(area(edge, 82.0, inner, 8.0), part, &color);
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
    use crate::builtin::keyboard::Keyboard;
    use crate::pen::tests::{check, save};
    use serde_json::json;
    use std::sync::mpsc::{Receiver, channel};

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

    /// A timer in the way that the engine uses it, and what it sent.
    struct Stage {
        timer: Timer,
        out: Out,
        keyboard: Keyboard,
        inbox: Receiver<(String, FromProvider)>,
    }

    impl Stage {
        fn new(press: &str) -> Self {
            let (outbox, inbox) = channel();
            let out = Out::new("builtin", outbox);
            let mut timer = Timer::new();
            timer.settings(&json!({"minutes": 5, "press": press, "notify": false}));
            Self {
                timer,
                keyboard: Keyboard::start(out.clone()),
                out,
                inbox,
            }
        }

        fn act(&mut self, seconds: f64, act: impl FnOnce(&mut Timer, &Context)) -> Vec<String> {
            let cx = Context {
                item: "a",
                now: at(seconds),
                out: &self.out,
                keyboard: &self.keyboard,
                link: None,
                sound: None,
            };
            act(&mut self.timer, &cx);
            let sent = self.inbox.try_iter().map(|(_, message)| match message {
                FromProvider::Panel { change, .. } => match change {
                    PanelChange::Open => "open".into(),
                    PanelChange::Close => "close".into(),
                    PanelChange::Keys { .. } => "keys".into(),
                    PanelChange::Draw { drawing } => {
                        check(&drawing, 800, 100);
                        let is_end = format!("{drawing:?}").contains("Started");
                        if is_end { "started" } else { "draw" }.into()
                    }
                },
                other => panic!("{other:?}"),
            });
            sent.collect()
        }

        fn press(&mut self, seconds: f64) -> Vec<String> {
            self.act(seconds, |timer, cx| {
                timer.press(cx);
                timer.release(cx);
            })
        }

        fn panel(&mut self, seconds: f64, event: PanelEvent) -> Vec<String> {
            self.act(seconds, |timer, cx| timer.panel(event, cx))
        }

        fn open(&mut self) {
            assert_eq!(self.press(0.0), ["open"]);
            let opened = PanelEvent::Opened {
                width: 800,
                height: 100,
                dials: 4,
                columns: 4,
                rows: 2,
                key_size: 120,
            };
            assert_eq!(self.panel(0.0, opened), ["draw"]);
        }
    }

    fn tap(x: u32) -> PanelEvent {
        PanelEvent::Tap {
            x,
            y: 50,
            long: false,
        }
    }

    #[test]
    fn done_on_the_strip_starts_the_timer() {
        let mut stage = Stage::new("set");
        stage.open();
        let turn = PanelEvent::Turn {
            dial: 0,
            steps: 2,
            pressed: false,
        };
        assert_eq!(stage.panel(1.0, turn), ["draw"]);
        // Nothing has changed before "Done".
        assert_eq!(stage.timer.whole.as_secs(), 300);
        assert_eq!(stage.timer.state, State::Ready);
        assert_eq!(stage.panel(2.0, tap(780)), ["started"]);
        assert_eq!(stage.timer.left(at(12.0)).as_secs(), 410);
        // A second tap does not start it again.
        assert!(stage.panel(2.1, tap(780)).is_empty());
        assert_eq!(stage.timer.next(at(2.0), false), Some(at(2.7).wall));
        assert_eq!(stage.act(2.71, |timer, cx| timer.tick(cx)), ["close"]);
        assert!(stage.panel(2.8, PanelEvent::Closed).is_empty());
        // Now a press pauses and continues.
        assert!(stage.press(3.0).is_empty());
        assert!(matches!(stage.timer.state, State::Paused { .. }));
        assert!(stage.press(4.0).is_empty());
        assert!(matches!(stage.timer.state, State::Runs { .. }));
    }

    #[test]
    fn every_other_end_changes_nothing() {
        for end in ["cross", "key", "closed"] {
            let mut stage = Stage::new("set");
            stage.open();
            assert_eq!(stage.panel(1.0, tap(600)), ["draw"]);
            match end {
                "cross" => assert_eq!(stage.panel(1.0, tap(20)), ["close"]),
                "key" => assert_eq!(stage.press(2.0), ["close"]),
                _ => assert!(stage.panel(2.0, PanelEvent::Closed).is_empty()),
            }
            assert_eq!(stage.timer.state, State::Ready);
            assert_eq!(stage.timer.whole.as_secs(), 300);
            assert_eq!(stage.timer.panel, None);
            stage.open();
        }
        // A dial starts it too.
        let mut stage = Stage::new("set");
        stage.open();
        assert_eq!(stage.panel(1.0, PanelEvent::Press { dial: 3 }), ["started"]);
        assert!(matches!(stage.timer.state, State::Runs { .. }));
    }

    #[test]
    fn a_press_starts_without_a_strip_and_by_default() {
        let mut stage = Stage::new("set");
        assert_eq!(stage.press(0.0), ["open"]);
        let refused = PanelEvent::Refused {
            message: "no strip".into(),
        };
        assert!(stage.panel(0.0, refused).is_empty());
        assert_eq!(stage.timer.left(at(10.0)).as_secs(), 290);
        let mut stage = Stage::new("toggle");
        assert!(stage.press(0.0).is_empty());
        assert_eq!(stage.timer.left(at(10.0)).as_secs(), 290);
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
    fn digits_change_with_an_animation() {
        let mut watch = Stopwatch::new();
        watch.settings(&serde_json::json!({"animation": "flip"}));
        watch.toggle(at(0.0));
        let mut moves = |seconds| {
            let mut pen = Pen::new(200, 100);
            watch.draw(&mut pen, at(seconds));
            pen.next.is_some()
        };
        assert!(moves(1.1) && !moves(1.5) && moves(2.0));
        let mut timer = Timer::new();
        timer.settings(&serde_json::json!({"seconds": 10, "minutes": 0, "animation": "fade"}));
        let moves = |timer: &mut Timer, seconds| {
            let mut pen = Pen::new(200, 100);
            timer.draw(&mut pen, at(seconds));
            pen.next.is_some()
        };
        assert!(!moves(&mut timer, 0.1));
        timer.toggle(at(0.0));
        assert!(moves(&mut timer, 1.1) && !moves(&mut timer, 1.5));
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
            for (number, name) in ["", "Something with a long name"].into_iter().enumerate() {
                for progress in ["bar", "background", "pie", "none"] {
                    let settings = serde_json::json!({"progress": progress, "long": "smaller"});
                    let dress = Dress::new(&settings, &Look::default());
                    let mut pen = Pen::new(width, height).dressed(dress);
                    let part = Some((0.6, ACCENT));
                    face(&mut pen, name, "Timer", "play", "23:59:59", TEXT, part);
                    let drawing = pen.finish();
                    check(&drawing, width, height);
                    let file = format!("timer-{progress}-{number}");
                    save(&drawing, &file, width, height);
                }
            }
        }
    }
}
