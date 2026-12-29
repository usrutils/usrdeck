// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A timer and a stopwatch. Both go on while another page is open.

use std::time::{Duration, SystemTime};

use jiff::tz::TimeZone;
use serde_json::{Value, json};
use usrdeck_core::action::{ActionInfo, PressesTwice};
use usrdeck_core::model::Look;
use usrdeck_core::provider::{FromProvider, PanelChange, PanelEvent};
use usrdeck_core::units::TimeStyle;

use super::notice;
use super::set_digits::{Digits, Grid};
use super::set_time::{self, Choice, MOST, Outcome, Strip};
use super::switcher::Mode;
use super::until::{self, Today};
use super::{Action, Context, Now};
use crate::alarms::{self, Alarm};
use crate::dress::{self, Dress, Progress};
use crate::fields;
use crate::flip::{self, Kinds};
use crate::pen::{
    ACCENT, DANGER, DIGIT, FRAME, MUTED, Pen, TEXT, YELLOW, area, duration, measure, size,
};
use crate::signal::Local;
use crate::slider;
use crate::worker::{number, switch, text};

/// Held at least this long, a key resets.
const LONG: Duration = Duration::from_millis(600);
/// How long the strip says that the timer has started.
const SUCCESS: Duration = Duration::from_secs(3);
/// It goes away softly, and that takes this long. A very short timer calls only after it.
const GOES: Duration = Duration::from_millis(500);
/// The bar on the strip needs this long to a new time.
const GLIDE: Duration = Duration::from_millis(240);
/// The daemon ends the flashing after a minute. This is a little less.
const FLASH: Duration = Duration::from_secs(59);
/// The setting with what the digits were the last time.
const MODE: &str = "set_mode";

/// A sound at the end of a timer, until it is dropped.
trait Ring {
    fn is_over(&self) -> bool;
}

impl Ring for Alarm {
    fn is_over(&self) -> bool {
        Self::is_over(self)
    }
}

type StartRing = fn(&Value, &Context) -> Option<Box<dyn Ring>>;

fn start_ring(settings: &Value, cx: &Context) -> Option<Box<dyn Ring>> {
    let (out, item) = (cx.out.clone(), cx.item.to_string());
    let ring = alarms::start(settings, move |problem| out.failed(&item, problem))?;
    Some(Box::new(ring))
}

pub fn timer_info() -> ActionInfo {
    let steps = "Press to start and pause, hold to reset. A dial changes the time.";
    let mut settings = vec![
        fields::choice(
            "ends",
            "Ends",
            &[("", "After a time"), ("clock", "At a time of the day")],
        ),
        fields::only(
            fields::number("minutes", "Minutes", 5, (0, 1439, 1)),
            "ends",
            "",
        ),
        fields::only(
            fields::number("seconds", "Seconds", 0, (0, 59, 1)),
            "ends",
            "",
        ),
        fields::note(
            fields::only(
                fields::text("at", "Time of the day", "16:00"),
                "ends",
                "clock",
            ),
            "Such as 16:00 or 4:30 PM. A press starts a timer until then",
        ),
        fields::note(
            fields::choice(
                "press",
                "A press",
                &[
                    ("toggle", "Start and pause"),
                    ("set", "Set the time on the touch strip"),
                ],
            ),
            "To set the time each time you start it. While the timer runs, a press always pauses it. Hold it to reset.",
        ),
        fields::note(
            fields::text("marks", "Times on the touch strip", "2, 7, 25, 1h"),
            "In minutes, or such as 30s and 1h30. Empty for the usual ones",
        ),
        fields::note(
            fields::number("fine", "Small step", 60, (1, 3600, 1)),
            "In seconds, for the second dial while you set the time",
        ),
        fields::note(
            fields::choice(
                "large",
                "Large view on a double press",
                &[
                    ("time", "For some seconds"),
                    ("open", "Until you touch the strip"),
                    ("off", "Off"),
                ],
            ),
            "Shows the timer over the whole touch strip. Another double press closes it too.",
        ),
        fields::note(
            fields::number("large_seconds", "Seconds", 5, (1, 3600, 1)),
            "How long the large view stays, if it is there for some seconds",
        ),
        fields::text("name", "Name", "Tea"),
        dress::long_field(),
        fields::switch("notify", "Notification at the end", true),
    ];
    settings.extend(alarms::fields());
    settings.push(fields::note(
        fields::switch("flash", "Flash the whole deck when time is up", false),
        "Until you touch the deck, for at most a minute",
    ));
    settings.push(flip::field());
    settings.extend(dress::progress_fields());
    ActionInfo {
        presses_twice: Some(PressesTwice {
            setting: Some("large".into()),
            needs_panel: true,
        }),
        ..fields::action(
            "builtin/timer",
            "Timer",
            "Time",
            "timer",
            fields::ALL,
            steps,
            settings,
        )
    }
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

/// What a double press does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Large {
    Off,
    For(Duration),
    /// Until somebody touches the strip.
    Open,
}

/// The timer over the whole strip, only to look at.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct View {
    /// None until it is open.
    size: Option<(u32, u32)>,
    until: Option<Duration>,
}

/// The time of the day from the settings.
#[derive(Clone, Copy, Debug, PartialEq)]
enum At {
    /// It takes some minutes, whenever it starts.
    No,
    Minute(u32),
    Unreadable,
}

/// The large control over the strip.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Panel {
    choice: Choice,
    /// Each digit by itself, with the keys.
    digits: Option<Digits>,
    /// None until it is open.
    size: Option<(u32, u32)>,
    grid: Grid,
    /// The timer has started, and the strip shows it until then.
    ends: Option<Duration>,
    /// Where the bar was, and since when it moves to the chosen time.
    glide: Option<(f32, Duration)>,
}

impl Panel {
    /// What it shows changes with the clock.
    fn is_until(&self) -> bool {
        self.ends.is_none()
            && self
                .digits
                .map_or(self.choice.is_until, |digits| digits.mode == Mode::Until)
    }

    fn strip<'a>(&self, own: &'a [u64], step: u64, today: &'a Today) -> Strip<'a> {
        Strip {
            size: self.size.unwrap_or_default(),
            has_edit: self.grid.fits(),
            own,
            step,
            today,
        }
    }

    /// How much of the bar is filled now. It gets slower towards the end.
    fn part(&self, strip: Strip, now: Duration) -> f32 {
        let end = self.choice.part(strip);
        let Some((start, since)) = self.glide else {
            return end;
        };
        let passed = now.saturating_sub(since).as_secs_f32() / GLIDE.as_secs_f32();
        end + (start - end) * (1.0 - passed.min(1.0)).powi(3)
    }
}

pub struct Timer {
    /// From the settings.
    set: Duration,
    /// Changed with a dial.
    whole: Duration,
    state: State,
    /// It ends at this moment, whatever happens to the clock, and how the user reads it. None
    /// after a pause or another time.
    until: Option<(SystemTime, String)>,
    at: At,
    local: Local,
    /// For tests: the time zone, and whether there is AM and PM.
    here: Option<(TimeZone, bool)>,
    twelve: bool,
    name: String,
    notify: bool,
    press: Press,
    kinds: Kinds,
    /// A press opens the panel.
    sets: bool,
    panel: Option<Panel>,
    large: Large,
    /// Never together with the panel.
    view: Option<View>,
    /// The deck has no strip, so the time from the settings is all there is.
    is_refused: bool,
    dress: Dress,
    /// For the sound.
    settings: Value,
    /// Times on the strip, if the user wants others.
    marks: Vec<u64>,
    /// Seconds for the second dial while the time is set.
    fine: u64,
    start_ring: StartRing,
    ring: Option<Box<dyn Ring>>,
    flash: bool,
    /// The whole deck flashes since then.
    flashes: Option<Duration>,
}

impl Timer {
    pub fn new() -> Self {
        let set = Duration::from_secs(300);
        Self {
            set,
            whole: set,
            state: State::Ready,
            until: None,
            at: At::No,
            local: Local::default(),
            here: None,
            twelve: false,
            name: String::new(),
            notify: true,
            press: Press::default(),
            kinds: Kinds::default(),
            sets: false,
            panel: None,
            large: Large::For(Duration::from_secs(5)),
            view: None,
            is_refused: false,
            dress: Dress::default(),
            settings: Value::Null,
            marks: Vec::new(),
            fine: 60,
            start_ring,
            ring: None,
            flash: false,
            flashes: None,
        }
    }

    fn left(&self, now: Now) -> Duration {
        match self.state {
            State::Ready => self.whole,
            State::Runs { end } => match &self.until {
                Some((until, _)) => until.duration_since(now.wall).unwrap_or_default(),
                None => end.saturating_sub(now.boot),
            },
            State::Paused { left } => left,
            State::Over => Duration::ZERO,
        }
    }

    fn today(&mut self, now: Now) -> Today {
        let (zone, twelve) = match &self.here {
            Some((zone, twelve)) => (zone.clone(), *twelve),
            None => (self.local.zone(), self.twelve),
        };
        Today::new(now.wall, zone, twelve)
    }

    /// From now to this minute of the day.
    fn run_until(&mut self, minute: u32, now: Now) {
        let today = self.today(now);
        let until = today.moment(minute);
        self.whole = until.duration_since(now.wall).unwrap_or_default();
        self.state = State::Runs {
            end: now.boot + self.whole,
        };
        self.until = Some((until, today.label_of(until)));
    }

    /// Somebody can have set the clock, or have gone to another time zone.
    fn follow(&mut self, now: Now) {
        let Some((until, _)) = self.until else {
            return;
        };
        let left = self.left(now);
        if let State::Runs { end } = &mut self.state {
            *end = now.boot + left;
        }
        self.whole = self.whole.max(left);
        self.until = Some((until, self.today(now).label_of(until)));
    }

    /// A pause, or the start of what is there.
    fn toggle(&mut self, now: Now) {
        if let (State::Ready, At::Minute(minute)) = (self.state, self.at) {
            self.run_until(minute, now);
            return;
        }
        let left = self.left(now);
        // Later it would end at another time.
        self.until = None;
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
        self.until = None;
    }

    /// One minute for each step, or ten seconds below one minute.
    fn change(&mut self, steps: i32, now: Now) {
        if self.at != At::No && matches!(self.state, State::Ready | State::Over) {
            // The time of the day is in the settings.
            self.reset();
            return;
        }
        let left = self.left(now).as_secs_f64().ceil() as i64;
        let step = if left < 60 || left == 60 && steps < 0 {
            10
        } else {
            60
        };
        let left = (left + i64::from(steps) * step).clamp(0, MOST as i64) as u64;
        let left = Duration::from_secs(left);
        self.until = None;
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
    fn call(&mut self, cx: &Context) {
        if self.panel.is_some() || self.view.is_some() {
            // It was a very short time, or the large view. The alarm needs the strip.
            self.close(cx);
        }
        self.ring = (self.start_ring)(&self.settings, cx);
        let sound = alarms::length(&self.settings);
        wake(cx, if self.flash { sound.max(FLASH) } else { sound });
        if self.flash {
            self.flashes = Some(cx.now.boot);
            flash(cx, true);
        }
        if self.notify {
            let name = if self.name.is_empty() {
                "Timer"
            } else {
                &self.name
            };
            notice::show(name, "The time is over.", cx.out);
        }
    }

    /// True when it was calling for somebody. Then a press has done enough, and the timer is ready
    /// again.
    fn silence(&mut self, cx: &Context) -> bool {
        let rang = self.ring.take().is_some_and(|ring| !ring.is_over());
        let since = self.flashes.take();
        let flashed = since.is_some_and(|since| cx.now.boot < since + FLASH);
        if flashed {
            flash(cx, false);
        }
        if rang || flashed {
            wake(cx, Duration::ZERO);
            self.reset();
        }
        rang || flashed
    }

    fn pressed(&mut self, cx: &Context) {
        if self.panel.is_some() {
            // The same key again: away with it, and nothing has changed.
            self.close(cx);
        } else if self.asks() && self.view.is_some() {
            // The bar for the time needs the strip, and it comes with the next press.
            self.close(cx);
        } else if self.asks() {
            let clock = match self.at {
                At::Minute(minute) => minute,
                _ => self.today(cx.now).first(),
            };
            let is_until = matches!(self.at, At::Minute(_)) || self.mode() == Mode::Until;
            self.panel = Some(Panel {
                choice: Choice::new(self.whole.as_secs(), clock, is_until),
                digits: None,
                size: None,
                grid: Grid::default(),
                ends: None,
                glide: None,
            });
            tell(cx, PanelChange::Open);
        } else {
            self.start(cx);
        }
    }

    fn start(&mut self, cx: &Context) {
        if self.at == At::Unreadable && self.state == State::Ready {
            let problem = "Write the time of the day such as 16:00 or 4:30 PM";
            cx.out.failed(cx.item, problem);
        } else {
            self.toggle(cx.now);
        }
    }

    /// What the digits were the last time.
    fn mode(&self) -> Mode {
        Mode::from_name(text(&self.settings, MODE, ""))
    }

    /// Into the settings, because an item that rests is forgotten.
    fn remember(&mut self, mode: Mode, cx: &Context) {
        if mode == self.mode() {
            return;
        }
        if let Some(settings) = self.settings.as_object_mut() {
            settings.insert(MODE.into(), json!(mode.name()));
            cx.out.send(FromProvider::Settings {
                item: cx.item.into(),
                settings: self.settings.clone(),
            });
        }
    }

    /// The next press asks for a time, so there is none yet.
    fn asks(&self) -> bool {
        self.sets && !self.is_refused && self.state == State::Ready
    }

    fn close(&mut self, cx: &Context) {
        self.panel = None;
        self.view = None;
        tell(cx, PanelChange::Close);
    }

    fn draw_view(&self, cx: &Context) {
        let Some((width, height)) = self.view.and_then(|view| view.size) else {
            return;
        };
        let mut pen = Pen::new(width, height).dressed(self.dress.clone());
        pen.drawing.has_look = true;
        let left = self.left(cx.now);
        let digits = match self.fixed() {
            Some(time) => time,
            None => duration(left.as_secs_f64().ceil() as u64),
        };
        let (state, level) = match self.state {
            State::Ready => ("Ready", ACCENT),
            State::Runs { .. } => ("Running", ACCENT),
            State::Paused { .. } => ("Paused", YELLOW),
            State::Over => ("Time is up", DANGER),
        };
        let edge = 20.0;
        let inner = pen.width - 2.0 * edge;
        let half = inner * 0.5;
        let letters = digits.chars().count() as f32 * DIGIT;
        let line = area(edge, 6.0, half - 10.0, 50.0);
        let large = size(f32::min(line.width / letters, 50.0));
        pen.text(line, digits, large.digits());
        let name = if self.name.is_empty() {
            "Timer"
        } else {
            &self.name
        };
        let line = area(edge + half, 6.0, half, 28.0);
        pen.name(line, name, size(22.0).bold().right());
        let whole = duration(self.whole.as_secs());
        let line = area(edge + half, 34.0, half, 22.0);
        let words = match (&self.until, self.fixed()) {
            (Some((_, time)), _) => format!("{state} until {time}"),
            (_, Some(_)) => format!("{state}, until this time"),
            _ => format!("{state}, {whole} in total"),
        };
        pen.text(line, words, size(16.0).right().color(MUTED));
        let part = left.as_secs_f32() / self.whole.as_secs_f32().max(1.0);
        let color = pen.dress.tone(level);
        pen.bar(area(edge, 64.0, inner, 24.0), part, &color);
        let drawing = pen.finish();
        tell(cx, PanelChange::Draw { drawing });
    }

    /// Before a timer with a time of the day starts, there is only this time.
    fn fixed(&self) -> Option<String> {
        match self.at {
            _ if self.state != State::Ready => None,
            At::No => None,
            At::Minute(minute) => {
                let twelve = self.here.as_ref().map_or(self.twelve, |here| here.1);
                Some(until::label(minute, twelve))
            }
            At::Unreadable => Some("--:--".into()),
        }
    }

    fn draw_panel(&mut self, cx: &Context) {
        let Some(panel) = self.panel else {
            return;
        };
        let Some((width, height)) = panel.size else {
            return;
        };
        let mut pen = Pen::new(width, height).dressed(self.dress.clone());
        if panel.ends.is_some() {
            let words = match &self.until {
                Some((_, time)) => format!("Started until {time}"),
                None => format!("Started: {}", duration(self.whole.as_secs())),
            };
            slider::success(&mut pen, &words);
        } else if let Some(digits) = &panel.digits {
            let today = self.today(cx.now);
            digits.draw(&mut pen, panel.grid, &today, cx.now.boot);
        } else {
            let today = self.today(cx.now);
            let strip = panel.strip(&self.marks, self.fine, &today);
            let part = panel.part(strip, cx.now.boot);
            panel.choice.draw(&mut pen, &self.name, strip, part);
        }
        let drawing = pen.finish();
        tell(cx, PanelChange::Draw { drawing });
    }

    fn chosen(&mut self, outcome: Outcome, cx: &Context) {
        match outcome {
            Outcome::Open => {}
            Outcome::Cancel => self.close(cx),
            Outcome::Edit => {
                let (mode, twelve) = (self.mode(), self.today(cx.now).twelve);
                if let Some(panel) = &mut self.panel {
                    let Choice { seconds, clock, .. } = panel.choice;
                    let mode = match (panel.choice.is_until, mode) {
                        (true, _) => Mode::Until,
                        (_, Mode::Until) => Mode::Minutes,
                        _ => mode,
                    };
                    panel.digits = Some(Digits::new(seconds, clock, mode, twelve));
                    let keys = Some(Digits::keys(panel.grid));
                    tell(cx, PanelChange::Keys { keys });
                }
            }
            Outcome::Done(seconds) => {
                self.whole = Duration::from_secs(seconds);
                self.state = State::Runs {
                    end: cx.now.boot + self.whole,
                };
                self.until = None;
                self.started(cx);
            }
            Outcome::Until(minute) => {
                self.run_until(minute, cx.now);
                self.started(cx);
            }
        }
        self.draw_panel(cx);
    }

    /// The strip says so for a moment.
    fn started(&mut self, cx: &Context) {
        let before = self.mode();
        let Some(panel) = &mut self.panel else {
            return;
        };
        let mode = match (panel.digits, panel.choice.is_until) {
            (Some(digits), _) => digits.mode,
            (_, true) => Mode::Until,
            // The bar has no digits, so it does not say which ones.
            (_, false) if before == Mode::Until => Mode::Minutes,
            _ => before,
        };
        let stays = SUCCESS.min(self.whole.saturating_sub(GOES));
        panel.ends = Some(cx.now.boot + stays);
        panel.glide = None;
        if panel.digits.take().is_some() {
            tell(cx, PanelChange::Keys { keys: None });
        }
        self.remember(mode, cx);
    }

    fn paint(&self, pen: &mut Pen, now: Now) {
        if self.asks() {
            pen.button("timer", TEXT, &self.name);
            return;
        }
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
        let fixed = self.fixed();
        let until = match (&self.until, &fixed) {
            (Some((_, time)), _) if self.state != State::Over => format!("Until {time}"),
            (_, Some(_)) => "Until".into(),
            _ => String::new(),
        };
        face(
            pen,
            &self.name,
            "Timer",
            &until,
            icon,
            &fixed.unwrap_or_else(|| duration(seconds)),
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
        let at = match text(settings, "ends", "") {
            "clock" => until::read(text(settings, "at", "")).map_or(At::Unreadable, At::Minute),
            _ => At::No,
        };
        if set != self.set || at != self.at {
            self.set = set;
            self.at = at;
            self.reset();
        }
        self.twelve = TimeStyle::system().twelve;
        self.name = text(settings, "name", "").into();
        self.kinds = Kinds::new(settings);
        self.notify = switch(settings, "notify", true);
        self.flash = switch(settings, "flash", false);
        // Comes also when the page is shown again, and that does not end the sound.
        let has_new_sound = ["sound", "sound_file"]
            .iter()
            .any(|key| self.settings.get(key) != settings.get(key));
        if has_new_sound {
            self.ring = None;
        }
        self.settings = settings.clone();
        self.sets = text(settings, "press", "toggle") == "set";
        self.large = match text(settings, "large", "time") {
            "off" => Large::Off,
            "open" => Large::Open,
            _ => {
                let seconds = number(settings, "large_seconds", 5.0).clamp(1.0, 3600.0);
                Large::For(Duration::from_secs(seconds as u64))
            }
        };
        self.marks = set_time::own_marks(text(settings, "marks", ""));
        self.fine = number(settings, "fine", 60.0).clamp(1.0, 3600.0) as u64;
        self.dress = Dress::new(settings, &Look::default());
    }

    fn press(&mut self, cx: &Context) {
        if !self.silence(cx) {
            self.press.down(cx.now);
        }
    }

    fn release(&mut self, cx: &Context) {
        if self.press.up() {
            self.pressed(cx);
            self.draw_view(cx);
        }
    }

    fn turn(&mut self, steps: i32, _pressed: bool, cx: &Context) {
        if self.silence(cx) {
            return;
        }
        // A time that nobody sees does not change.
        if !self.asks() {
            self.change(steps, cx.now);
            self.draw_view(cx);
        }
    }

    fn tap(&mut self, long: bool, cx: &Context) {
        if self.silence(cx) {
            return;
        }
        if long {
            self.reset();
        } else {
            self.pressed(cx);
        }
        self.draw_view(cx);
    }

    fn press_twice(&mut self, cx: &Context) {
        if self.silence(cx) {
            return;
        }
        if self.panel.is_some() || self.view.is_some() {
            self.close(cx);
        } else if self.large != Large::Off {
            self.view = Some(View::default());
            tell(cx, PanelChange::View);
        }
    }

    fn panel(&mut self, event: PanelEvent, cx: &Context) {
        if let Some(view) = &mut self.view {
            match event {
                PanelEvent::Opened { width, height, .. } => {
                    view.size = Some((width, height));
                    view.until = match self.large {
                        Large::For(time) => Some(cx.now.boot + time),
                        _ => None,
                    };
                }
                PanelEvent::Closed | PanelEvent::Refused { .. } => self.view = None,
                _ => {}
            }
            self.draw_view(cx);
            return;
        }
        if let PanelEvent::Refused { .. } = event {
            // Without a strip the press does what it always did.
            self.is_refused = true;
            if self.panel.take().is_some() {
                self.start(cx);
            }
            return;
        }
        if event == PanelEvent::Closed {
            self.panel = None;
            return;
        }
        let today = self.today(cx.now);
        let Some(panel) = &mut self.panel else {
            return;
        };
        if let PanelEvent::Opened {
            width,
            height,
            dials,
            columns,
            rows,
            key_size,
        } = event
        {
            panel.size = Some((width, height));
            panel.grid = Grid {
                columns: columns.into(),
                rows: rows.into(),
                dials: dials.into(),
                side: key_size,
            };
            self.draw_panel(cx);
            return;
        }
        if panel.ends.is_some() {
            // It has started already. Whoever touches the strip wants to see the widgets. The
            // key that goes up is one that was borrowed.
            if !matches!(event, PanelEvent::KeyUp { .. }) {
                self.close(cx);
            }
            return;
        }
        let Some(size) = panel.size else {
            return;
        };
        let grid = panel.grid;
        let outcome = if let Some(digits) = &mut panel.digits {
            match event {
                PanelEvent::Tap { x, .. } => digits.tap(grid, size, x, cx.now.boot),
                PanelEvent::Swipe { from, to } => {
                    digits.swipe(grid, size, (from.0, to.0), cx.now.boot)
                }
                PanelEvent::Turn { dial, steps, .. } => {
                    digits.turn(grid, dial, steps);
                    Outcome::Open
                }
                PanelEvent::Press { .. } => digits.done(),
                PanelEvent::KeyDown { key } => {
                    digits.press(grid, key, cx.now.boot);
                    Outcome::Open
                }
                PanelEvent::KeyUp { key } => {
                    digits.release(key);
                    Outcome::Open
                }
                _ => Outcome::Open,
            }
        } else {
            let strip = panel.strip(&self.marks, self.fine, &today);
            let before = (panel.choice, panel.part(strip, cx.now.boot));
            let choice = &mut panel.choice;
            let outcome = match event {
                PanelEvent::Tap { x, .. } => choice.tap(strip, x),
                PanelEvent::Swipe { from, to } => choice.swipe(strip, from.0, to.0),
                PanelEvent::Turn { dial, steps, .. } => {
                    choice.turn(strip, dial, steps);
                    Outcome::Open
                }
                PanelEvent::Press { .. } => choice.done(),
                _ => Outcome::Open,
            };
            if panel.choice != before.0 {
                panel.glide = Some((before.1, cx.now.boot));
            }
            outcome
        };
        self.chosen(outcome, cx);
    }

    fn flash_ended(&mut self, cx: &Context) {
        let since = self.flashes.take();
        // After a minute nobody was there, so the sound goes on.
        if since.is_some_and(|since| cx.now.boot < since + FLASH) {
            self.ring = None;
            self.reset();
        }
    }

    fn away(&mut self) {
        self.ring = None;
        self.flashes = None;
    }

    fn tick(&mut self, cx: &Context) {
        self.follow(cx.now);
        let ends = self.panel.and_then(|panel| panel.ends);
        if ends.is_some_and(|ends| ends <= cx.now.boot) {
            self.close(cx);
        }
        if let Some(panel) = &mut self.panel {
            // The time until then gets shorter.
            let mut is_old = panel.is_until();
            if let Some(digits) = &mut panel.digits {
                is_old |= digits.repeat(panel.grid, cx.now.boot);
                is_old |= digits.slides(cx.now.boot);
            }
            if let Some((_, since)) = panel.glide {
                if cx.now.boot >= since + GLIDE {
                    panel.glide = None;
                }
                is_old |= panel.digits.is_none() && panel.ends.is_none();
            }
            if is_old {
                self.draw_panel(cx);
            }
        }
        if self.press.long(cx.now) {
            self.reset();
        }
        if matches!(self.state, State::Runs { end } if end <= cx.now.boot) {
            self.state = State::Over;
            self.call(cx);
        }
        let until = self.view.and_then(|view| view.until);
        if until.is_some_and(|until| until <= cx.now.boot) {
            self.close(cx);
        }
        self.draw_view(cx);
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
            State::Runs { .. } if shown || self.view.is_some() => {
                let left = self.left(now);
                // To the moment where the rounded seconds change.
                let part = Duration::from_nanos(u64::from(left.subsec_nanos()));
                let wait = if part.is_zero() {
                    left.min(Duration::from_secs(1))
                } else {
                    part
                };
                Some(now.boot + wait)
            }
            State::Runs { .. } => Some(now.boot + self.left(now)),
            _ => None,
        };
        let ends = self.panel.and_then(|panel| panel.ends);
        let digits = self.panel.and_then(|panel| panel.digits);
        let repeat = digits.and_then(|digits| digits.next());
        let slides = digits.is_some_and(|digits| digits.is_sliding());
        let glides = slides || self.panel.is_some_and(|panel| panel.glide.is_some());
        let glides = glides.then_some(now.boot + FRAME);
        let is_until = self.panel.is_some_and(|panel| panel.is_until());
        let second = is_until.then(|| now.boot + second_left(now.wall));
        let view = self.view.and_then(|view| view.until);
        earliest(
            now,
            [
                change,
                self.press.next(),
                ends,
                repeat,
                glides,
                second,
                view,
            ],
        )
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
        face(pen, &self.name, "Stopwatch", "", icon, &passed, TEXT, None);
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

fn flash(cx: &Context, is_on: bool) {
    cx.out.send(FromProvider::Flash {
        item: cx.item.into(),
        is_on,
        color: None,
    });
}

/// Keeps the deck from its standby for this time.
fn wake(cx: &Context, time: Duration) {
    cx.out.send(FromProvider::Wake {
        item: cx.item.into(),
        seconds: time.as_secs() as u32,
    });
}

fn tell(cx: &Context, change: PanelChange) {
    let item = cx.item.to_string();
    cx.out.send(FromProvider::Panel { item, change });
}

/// Until the clock shows another second.
fn second_left(wall: SystemTime) -> Duration {
    let since = wall.duration_since(SystemTime::UNIX_EPOCH);
    let part = since.unwrap_or_default().subsec_nanos();
    Duration::from_nanos(1_000_000_000 - u64::from(part))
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
    let wall = now.wall.checked_sub(before).unwrap_or(now.wall);
    let mut old = Pen::new(pen.width as u32, pen.height as u32).dressed(pen.dress.clone());
    paint(&mut old, Now { boot, wall });
    flip::animate(pen, old.finish(), kinds, passed);
}

/// Digits, an icon that says what a press does, and what is left. `until` is there when it ends at
/// a time of the day. It takes the place of a missing name, and only a wide widget has room for
/// both.
#[allow(clippy::too_many_arguments)]
fn face(
    pen: &mut Pen,
    name: &str,
    kind: &str,
    until: &str,
    icon: &str,
    digits: &str,
    color: &str,
    part: Option<(f32, &str)>,
) {
    let has_both = !name.is_empty() && !until.is_empty();
    let name = if name.is_empty() { until } else { name };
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
        // Inside the ring there is often only room for the time itself.
        let name = match name.strip_prefix("Until ") {
            Some(time) if name == until && measure(name, 13.0, false) > width - 8.0 => time,
            _ => name,
        };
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
        let up = if has_both { 10.0 } else { 0.0 };
        let line = area(left, middle - 15.0 - up, end - 48.0 - left, 30.0);
        pen.name(line, title, size(20.0).bold().right());
        if has_both {
            let line = area(left, middle + 7.0, end - 48.0 - left, 20.0);
            pen.text(line, until, size(15.0).right().color(MUTED));
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin::keyboard::Keyboard;
    use crate::pen::tests::{check, save};
    use crate::worker::Out;
    use serde_json::json;
    use std::sync::mpsc::{Receiver, channel};
    use usrdeck_core::draw::Drawing;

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
            timer.here = Some((TimeZone::UTC, false));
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
                apps: &Default::default(),
            };
            act(&mut self.timer, &cx);
            let sent = self.inbox.try_iter().map(|(_, message)| message);
            // `it_wakes_the_deck` is about that.
            let sent = sent.filter(|message| !matches!(message, FromProvider::Wake { .. }));
            let sent = sent.map(|message| match message {
                FromProvider::Panel { change, .. } => match change {
                    PanelChange::Open => "open".into(),
                    PanelChange::View => "view".into(),
                    PanelChange::Close => "close".into(),
                    PanelChange::Keys { keys } => {
                        format!("keys {}", keys.map_or(0, |keys| keys.len()))
                    }
                    PanelChange::Draw { drawing } => {
                        check(&drawing, 800, 100);
                        let is_end = format!("{drawing:?}").contains("Started");
                        if is_end { "started" } else { "draw" }.into()
                    }
                },
                FromProvider::Flash { is_on, .. } => format!("flash {is_on}"),
                other => panic!("{other:?}"),
            });
            sent.collect()
        }

        /// Of the panel.
        fn drawings(&mut self, seconds: f64) -> Vec<Drawing> {
            let cx = Context {
                item: "a",
                now: at(seconds),
                out: &self.out,
                keyboard: &self.keyboard,
                link: None,
                sound: None,
                apps: &Default::default(),
            };
            self.timer.draw_panel(&cx);
            let sent = self.inbox.try_iter().map(|(_, message)| message);
            sent.filter_map(|message| match message {
                FromProvider::Panel {
                    change: PanelChange::Draw { drawing },
                    ..
                } => Some(drawing),
                _ => None,
            })
            .collect()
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

    use std::sync::atomic::{AtomicBool, Ordering};

    /// Makes no sound.
    struct Fake;

    impl Ring for Fake {
        fn is_over(&self) -> bool {
            false
        }
    }

    impl Stage {
        /// Its time is up, and it calls.
        fn over() -> Self {
            let mut stage = Self::new("toggle");
            stage.timer.start_ring = |settings, _| {
                let is_set = !text(settings, "sound", "").is_empty();
                is_set.then(|| Box::new(Fake) as Box<dyn Ring>)
            };
            stage.timer.settings(&Self::calls("siren"));
            stage.press(0.0);
            assert_eq!(stage.tick(299.0), [""; 0]);
            assert_eq!(stage.tick(300.0), ["flash true"]);
            assert!(stage.timer.ring.is_some());
            stage
        }

        fn calls(sound: &str) -> Value {
            json!({"minutes": 5, "sound": sound, "flash": true, "notify": false})
        }

        fn tick(&mut self, seconds: f64) -> Vec<String> {
            self.act(seconds, |timer, cx| timer.tick(cx))
        }
    }

    #[test]
    fn it_wakes_the_deck() {
        let wakes = |stage: &Stage, act: fn(&mut Timer, &Context), timer: &mut Timer| {
            let cx = Context {
                item: "a",
                now: at(302.0),
                out: &stage.out,
                keyboard: &stage.keyboard,
                link: None,
                sound: None,
                apps: &Default::default(),
            };
            act(timer, &cx);
            let sent = stage.inbox.try_iter().filter_map(|(_, one)| match one {
                FromProvider::Wake { seconds, .. } => Some(seconds),
                _ => None,
            });
            sent.collect::<Vec<_>>()
        };
        let stage = Stage::new("toggle");
        let mut timer = Timer::new();
        timer.start_ring = |_, _| Some(Box::new(Fake));
        let first = |sound: &str, flash: bool| json!({"minutes": 5, "sound": sound, "flash": flash, "notify": false});
        let mut wake = |settings: Value, act| {
            timer.settings(&settings);
            wakes(&stage, act, &mut timer)
        };
        let call: fn(&mut Timer, &Context) = |timer, cx| timer.call(cx);
        assert_eq!(wake(first("", false), call), [0]);
        assert_eq!(wake(first("", true), call), [FLASH.as_secs() as u32]);
        assert_eq!(wake(first("siren", true), call), [600]);
        let press: fn(&mut Timer, &Context) = |timer, cx| timer.press(cx);
        assert_eq!(wake(first("siren", true), press), [0]);
    }

    #[test]
    fn a_press_ends_the_sound_and_does_not_start_it_again() {
        let mut stage = Stage::over();
        assert_eq!(stage.press(302.0), ["flash false"]);
        assert!(stage.timer.ring.is_none());
        assert_eq!(stage.timer.state, State::Ready);
        assert_eq!(stage.timer.whole.as_secs(), 300);
        // Held, tapped or turned, it is the same.
        let mut stage = Stage::over();
        stage.act(302.0, |timer, cx| timer.press(cx));
        stage.tick(304.0);
        assert_eq!(stage.timer.state, State::Ready);
        for act in [
            (|timer, cx| timer.tap(true, cx)) as fn(&mut Timer, &Context),
            |timer, cx| timer.turn(1, false, cx),
        ] {
            let mut stage = Stage::over();
            assert_eq!(stage.act(302.0, act), ["flash false"]);
            assert_eq!(stage.timer.state, State::Ready);
            assert!(stage.timer.ring.is_none());
        }
    }

    #[test]
    fn a_touch_of_the_deck_ends_the_sound_but_a_minute_does_not() {
        let mut stage = Stage::over();
        assert!(
            stage
                .act(310.0, |timer, cx| timer.flash_ended(cx))
                .is_empty()
        );
        assert!(stage.timer.ring.is_none());
        assert_eq!(stage.timer.state, State::Ready);
        let mut stage = Stage::over();
        stage.act(360.0, |timer, cx| timer.flash_ended(cx));
        assert!(stage.timer.ring.is_some());
        assert_eq!(stage.timer.state, State::Over);
        assert!(stage.press(361.0).is_empty());
        assert!(stage.timer.ring.is_none());
    }

    #[test]
    fn a_page_leaves_the_sound_and_a_profile_ends_it() {
        let mut stage = Stage::over();
        assert!(stage.timer.stays());
        stage.timer.settings(&Stage::calls("siren"));
        assert!(stage.timer.ring.is_some());
        stage.timer.settings(&Stage::calls("bell"));
        assert!(stage.timer.ring.is_none());
        let mut stage = Stage::over();
        stage.timer.away();
        assert!(stage.timer.ring.is_none());
        assert_eq!(stage.timer.state, State::Over);
    }

    #[test]
    fn it_calls_once_after_the_computer_slept() {
        static DROPPED: AtomicBool = AtomicBool::new(false);
        struct Drops;
        impl Ring for Drops {
            fn is_over(&self) -> bool {
                false
            }
        }
        impl Drop for Drops {
            fn drop(&mut self) {
                DROPPED.store(true, Ordering::Relaxed);
            }
        }
        let mut stage = Stage::new("toggle");
        stage.timer.start_ring = |_, _| Some(Box::new(Drops));
        stage.press(0.0);
        // Two hours too late, because nothing ran in between.
        assert!(stage.tick(7500.0).is_empty());
        assert_eq!(stage.timer.state, State::Over);
        assert!(stage.timer.ring.is_some());
        assert!(stage.tick(7501.0).is_empty() && !DROPPED.load(Ordering::Relaxed));
        // Without the item there is no sound.
        drop(stage);
        assert!(DROPPED.load(Ordering::Relaxed));
    }

    #[test]
    fn several_timers_call_and_end_on_their_own() {
        let (mut one, two) = (Stage::over(), Stage::over());
        one.press(301.0);
        assert!(one.timer.ring.is_none() && two.timer.ring.is_some());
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
        assert_eq!(stage.timer.left(at(12.0)).as_secs(), 890);
        // One picture stays for three seconds.
        assert_eq!(stage.timer.next(at(2.0), false), Some(at(5.0).wall));
        assert!(stage.tick(4.99).is_empty());
        assert_eq!(stage.tick(5.0), ["close"]);
        assert!(stage.panel(5.0, PanelEvent::Closed).is_empty());
        assert!(stage.tick(5.04).is_empty());
        assert_eq!(stage.timer.next(at(5.04), false), Some(at(902.0).wall));
        // Now a press pauses and continues.
        assert!(stage.press(6.0).is_empty());
        assert!(matches!(stage.timer.state, State::Paused { .. }));
        assert!(stage.press(7.0).is_empty());
        assert!(matches!(stage.timer.state, State::Runs { .. }));
    }

    fn opened(width: u32) -> PanelEvent {
        PanelEvent::Opened {
            width,
            height: 100,
            dials: 4,
            columns: 4,
            rows: 2,
            key_size: 120,
        }
    }

    impl Stage {
        fn twice(&mut self, seconds: f64) -> Vec<String> {
            self.act(seconds, |timer, cx| timer.press_twice(cx))
        }

        fn view(settings: Value) -> Self {
            let mut stage = Self::new("toggle");
            stage.timer.settings(&settings);
            assert_eq!(stage.twice(0.0), ["view"]);
            assert_eq!(stage.panel(0.0, opened(800)), ["draw"]);
            stage
        }
    }

    #[test]
    fn a_double_press_shows_it_large_for_a_while() {
        let mut stage = Stage::view(json!({"minutes": 5, "notify": false}));
        // The timer itself did not start, and a press starts it as always.
        assert_eq!(stage.timer.state, State::Ready);
        assert_eq!(stage.timer.next(at(0.0), true), Some(at(5.0).wall));
        assert_eq!(stage.press(1.0), ["draw"]);
        assert!(matches!(stage.timer.state, State::Runs { .. }));
        // Also for a timer on a dial, which has no picture of its own.
        assert_eq!(stage.timer.next(at(1.0), false), Some(at(2.0).wall));
        assert_eq!(stage.tick(2.0), ["draw"]);
        assert_eq!(stage.press(3.0), ["draw"]);
        assert_eq!(
            stage.act(3.0, |timer, cx| timer.turn(1, false, cx)),
            ["draw"]
        );
        assert_eq!(stage.press(3.0), ["draw"]);
        assert_eq!(stage.tick(5.0), ["close"]);
        assert!(stage.panel(5.0, PanelEvent::Closed).is_empty());
        assert!(stage.tick(6.0).is_empty());
        assert!(matches!(stage.timer.state, State::Runs { .. }));
    }

    #[test]
    fn the_large_view_can_stay_until_a_double_press_a_touch_or_the_end() {
        let open = json!({"minutes": 5, "large": "open", "notify": false, "flash": true});
        let mut stage = Stage::view(open.clone());
        assert_eq!(stage.timer.next(at(0.0), true), None);
        assert_eq!(stage.tick(4000.0), ["draw"]);
        assert_eq!(stage.twice(4001.0), ["close"]);
        assert_eq!(stage.timer.view, None);
        // The deck closes it after a touch.
        let mut stage = Stage::view(open.clone());
        stage.panel(1.0, PanelEvent::Closed);
        assert!(stage.tick(2.0).is_empty());
        let mut stage = Stage::view(open);
        stage.press(0.0);
        assert_eq!(stage.tick(300.0), ["close", "flash true"]);
        // While it calls, a double press only ends that.
        assert_eq!(stage.twice(301.0), ["flash false"]);
        assert_eq!(stage.timer.state, State::Ready);
    }

    #[test]
    fn a_double_press_can_be_turned_off_with_its_setting() {
        let setting = timer_info().presses_twice.unwrap().setting.unwrap();
        assert!(timer_info().fields.iter().any(|field| field.key == setting));
    }

    #[test]
    fn the_large_view_can_be_off_and_goes_with_setting_the_time() {
        let mut stage = Stage::new("toggle");
        stage.timer.settings(&json!({"large": "off"}));
        assert!(stage.twice(0.0).is_empty());
        let mut stage = Stage::view(json!({"press": "set"}));
        assert_eq!(stage.press(1.0), ["close"]);
        stage.panel(1.0, PanelEvent::Closed);
        assert_eq!(stage.press(2.0), ["open"]);
        // Without a strip nothing happens, and presses stay as they are.
        let mut stage = Stage::new("set");
        assert_eq!(stage.twice(0.0), ["view"]);
        let message = String::new();
        assert!(stage.panel(0.0, PanelEvent::Refused { message }).is_empty());
        assert_eq!(stage.timer.state, State::Ready);
        assert_eq!(stage.press(1.0), ["open"]);
    }

    #[test]
    fn the_large_view_fits_all_strips() {
        for (name, width, before, now) in [
            ("ready", 800, vec![], 0.0),
            ("running", 800, vec![0.0], 80.0),
            ("paused", 1200, vec![0.0, 200.0], 210.0),
        ] {
            let mut stage = Stage::new("toggle");
            let settings = json!({"minutes": 725, "seconds": 9, "name": "Bread in the oven"});
            stage.timer.settings(&settings);
            for seconds in before {
                stage.press(seconds);
            }
            stage.timer.view = Some(View {
                size: Some((width, 100)),
                until: None,
            });
            let cx = Context {
                item: "a",
                now: at(now),
                out: &stage.out,
                keyboard: &stage.keyboard,
                link: None,
                sound: None,
                apps: &Default::default(),
            };
            stage.timer.draw_view(&cx);
            let sent = stage.inbox.try_iter().last().unwrap().1;
            let FromProvider::Panel {
                change: PanelChange::Draw { drawing },
                ..
            } = sent
            else {
                panic!("{sent:?}");
            };
            check(&drawing, width, 100);
            save(&drawing, &format!("timer-large-{name}"), width, 100);
        }
    }

    #[test]
    fn the_bar_glides_to_the_new_time() {
        let mut stage = Stage::new("set");
        stage.open();
        let filled = |stage: &Stage, seconds| {
            let panel = stage.timer.panel.unwrap();
            let today = Today::new(at(seconds).wall, TimeZone::UTC, false);
            panel.part(panel.strip(&[], 60, &today), at(seconds).boot)
        };
        let start = filled(&stage, 0.9);
        let swipe = PanelEvent::Swipe {
            from: (120, 50),
            to: (500, 50),
        };
        assert_eq!(stage.panel(1.0, swipe), ["draw"]);
        assert!((filled(&stage, 1.0) - start).abs() < 0.001);
        let parts: Vec<f32> = (0..=6)
            .map(|step| filled(&stage, 1.0 + f64::from(step) * 0.04))
            .collect();
        assert!(parts.is_sorted() && parts[6] > start + 0.05, "{parts:?}");
        assert!(stage.timer.next(at(1.04), false).unwrap() <= at(1.09).wall);
        assert_eq!(stage.tick(1.04), ["draw"]);
        // The last picture is exactly on the mark, and then it rests.
        assert_eq!(stage.tick(1.25), ["draw"]);
        assert_eq!(stage.timer.panel.unwrap().glide, None);
        assert!(stage.tick(1.3).is_empty());
    }

    #[test]
    fn each_digit_can_be_set_with_the_keys() {
        let mut stage = Stage::new("set");
        stage.open();
        // "Edit" is next to "Done".
        assert_eq!(stage.panel(1.0, tap(690)), ["keys 8", "draw"]);
        assert_eq!(stage.panel(1.0, PanelEvent::KeyDown { key: 0 }), ["draw"]);
        assert_eq!(stage.timer.next(at(1.0), false), Some(at(1.5).wall));
        assert_eq!(stage.tick(1.5), ["draw"]);
        stage.panel(1.6, PanelEvent::KeyUp { key: 0 });
        assert_eq!(stage.timer.next(at(1.6), false), None);
        assert_eq!(stage.timer.whole.as_secs(), 300);
        assert_eq!(stage.panel(2.0, tap(780)), ["keys 0", "started"]);
        assert_eq!(stage.timer.left(at(2.0)).as_secs(), 1500);
        assert_eq!(stage.panel(2.1, PanelEvent::KeyUp { key: 0 }), [""; 0]);
        // Closed while a key is held: nothing repeats, and nothing has changed.
        let mut stage = Stage::new("set");
        stage.open();
        stage.panel(1.0, tap(690));
        stage.panel(1.0, PanelEvent::KeyDown { key: 1 });
        stage.panel(1.1, PanelEvent::Closed);
        assert_eq!(stage.timer.next(at(1.1), false), None);
        assert_eq!(stage.timer.whole.as_secs(), 300);
    }

    #[test]
    fn it_shows_no_time_before_one_is_set() {
        let shows = |timer: &mut Timer| {
            let mut found = Vec::new();
            for (width, height) in [(120, 120), (100, 100), (200, 100), (400, 100), (800, 100)] {
                let mut pen = Pen::new(width, height);
                timer.draw(&mut pen, at(1.0));
                let drawing = pen.finish();
                check(&drawing, width, height);
                let has_time = format!("{drawing:?}").contains("5:00");
                save(&drawing, &format!("timer-asks-{has_time}"), width, height);
                found.push(has_time);
            }
            assert!(found.iter().all(|one| *one == found[0]));
            found[0]
        };
        let mut stage = Stage::new("set");
        assert!(!shows(&mut stage.timer));
        // Nor can a dial change it.
        stage.act(0.0, |timer, cx| timer.turn(1, false, cx));
        assert_eq!(stage.timer.whole.as_secs(), 300);
        stage.open();
        stage.panel(0.0, PanelEvent::Press { dial: 0 });
        assert!(shows(&mut stage.timer) || stage.timer.left(at(1.0)).as_secs() == 299);
        // Without a strip there is only the time of the settings.
        let mut stage = Stage::new("set");
        stage.press(0.0);
        let message = String::new();
        stage.panel(0.0, PanelEvent::Refused { message });
        stage.timer.reset();
        assert!(shows(&mut stage.timer));
        assert!(shows(&mut Stage::new("toggle").timer));
    }

    #[test]
    fn a_short_timer_calls_after_the_strip_is_free() {
        for (seconds, closes) in [(1, 0.5), (2, 1.5), (3, 2.5), (4, 3.0)] {
            let mut stage = Stage::new("set");
            stage.timer.settings(&json!({
                "press": "set", "minutes": 0, "seconds": seconds, "flash": true, "notify": false,
            }));
            stage.open();
            let press = PanelEvent::Press { dial: 0 };
            assert_eq!(stage.panel(0.0, press), ["started"]);
            assert_eq!(stage.timer.whole.as_secs(), seconds);
            assert!(stage.tick(closes - 0.01).is_empty());
            assert_eq!(stage.tick(closes), ["close"]);
            assert_eq!(stage.tick(seconds as f64), ["flash true"]);
        }
    }

    #[test]
    fn a_touch_of_the_success_only_closes_it() {
        let turn = PanelEvent::Turn {
            dial: 0,
            steps: 1,
            pressed: false,
        };
        for event in [
            Some(tap(400)),
            Some(turn),
            Some(PanelEvent::Press { dial: 1 }),
            None,
        ] {
            let mut stage = Stage::new("set");
            stage.open();
            assert_eq!(stage.panel(1.0, tap(780)), ["started"]);
            let sent = match event {
                Some(event) => stage.panel(2.0, event),
                None => stage.press(2.0),
            };
            assert_eq!(sent, ["close"]);
            assert_eq!(stage.timer.left(at(11.0)).as_secs(), 290);
            assert!(matches!(stage.timer.state, State::Runs { .. }));
            assert!(stage.tick(2.1).is_empty());
        }
    }

    #[test]
    fn the_success_fits_in_every_width() {
        for (name, seconds) in [("short", 5), ("long", 86_399)] {
            for width in [400, 800, 1200] {
                let mut stage = Stage::new("set");
                stage.open();
                stage.panel(0.0, tap(780));
                stage.timer.whole = Duration::from_secs(seconds);
                if let Some(panel) = &mut stage.timer.panel {
                    panel.size = Some((width, 100));
                }
                let drawings = stage.drawings(0.5);
                let [drawing] = drawings.as_slice() else {
                    panic!("{drawings:?}");
                };
                check(drawing, width, 100);
                save(drawing, &format!("set-started-{name}"), width, 100);
                let text = format!("{drawing:?}");
                assert!(text.contains(&duration(seconds)), "{text}");
            }
        }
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

    /// 0:16:40 at the start, so 1:00 is 43 minutes and 20 seconds away.
    impl Stage {
        fn until(at: &str, press: &str) -> Self {
            let mut stage = Self::new(press);
            let settings = json!({"ends": "clock", "at": at, "press": press, "notify": false});
            stage.timer.settings(&settings);
            stage
        }

        fn now(&mut self, now: Now, act: impl FnOnce(&mut Timer, &Context)) {
            let cx = Context {
                item: "a",
                now,
                out: &self.out,
                keyboard: &self.keyboard,
                link: None,
                sound: None,
                apps: &Default::default(),
            };
            act(&mut self.timer, &cx);
        }

        /// What the widget shows.
        fn face(&mut self, now: Now, width: u32, height: u32) -> String {
            let mut pen = Pen::new(width, height);
            self.timer.draw(&mut pen, now);
            let drawing = pen.finish();
            check(&drawing, width, height);
            save(
                &drawing,
                &format!("timer-until-{:?}", now.boot),
                width,
                height,
            );
            format!("{drawing:?}")
        }
    }

    #[test]
    fn it_ends_exactly_at_a_time_of_the_day() {
        let mut stage = Stage::until("1:00", "toggle");
        for size in [(120, 120), (200, 100), (400, 100), (800, 100)] {
            let face = stage.face(at(0.0), size.0, size.1);
            assert!(face.contains("1:00") && face.contains("Until"), "{face}");
        }
        // A dial has nothing to change before it runs.
        stage.act(0.0, |timer, cx| timer.turn(1, false, cx));
        stage.press(0.3);
        let end = at(2600.0);
        assert_eq!(stage.timer.next(at(0.3), false), Some(end.wall));
        assert_eq!(stage.timer.left(at(0.3)), Duration::from_millis(2_599_700));
        assert_eq!(stage.timer.next(at(0.3), true), Some(at(1.0).wall));
        for size in [(120, 120), (200, 100), (400, 100), (800, 100)] {
            let face = stage.face(at(1.5), size.0, size.1);
            assert!(face.contains("1:00\""), "{face}");
            assert_eq!(face.contains("Until 1:00"), size.0 != 120);
        }
        stage.timer.name = "Bread in the oven".into();
        for size in [(120, 120), (200, 100), (400, 100), (800, 100)] {
            let face = stage.face(at(2.5), size.0, size.1);
            assert_eq!(face.contains("Until 1:00"), size.0 >= 400);
        }
        assert!(stage.tick(2599.9).is_empty());
        assert!(matches!(stage.timer.state, State::Runs { .. }));
        stage.tick(2600.0);
        assert_eq!(stage.timer.state, State::Over);
    }

    #[test]
    fn it_follows_a_clock_that_somebody_sets() {
        let mut stage = Stage::until("1:00", "toggle");
        stage.press(0.0);
        // Ten minutes later on the clock, but only one second has passed.
        let later = Now {
            wall: at(600.0).wall,
            boot: at(1.0).boot,
        };
        stage.now(later, |timer, cx| timer.tick(cx));
        assert_eq!(stage.timer.left(later).as_secs(), 2000);
        assert_eq!(stage.timer.next(later, false), Some(at(2600.0).wall));
        // Back again, so it takes longer than it was meant to.
        let before = Now {
            wall: at(0.0).wall - Duration::from_secs(300),
            boot: at(2.0).boot,
        };
        stage.now(before, |timer, cx| timer.tick(cx));
        assert_eq!(stage.timer.left(before).as_secs(), 2900);
        assert_eq!(stage.timer.whole.as_secs(), 2900);
        // The computer slept, or the clock went over the end.
        let after = Now {
            wall: at(9000.0).wall,
            boot: at(3.0).boot,
        };
        stage.now(after, |timer, cx| timer.tick(cx));
        assert_eq!(stage.timer.state, State::Over);
        // A usual timer does not care about the clock.
        let mut stage = Stage::new("toggle");
        stage.press(0.0);
        assert_eq!(stage.timer.left(later).as_secs(), 299);
    }

    #[test]
    fn a_pause_or_more_time_makes_it_a_usual_timer() {
        let mut stage = Stage::until("1:00", "toggle");
        stage.press(0.0);
        stage.press(600.0);
        assert_eq!(
            stage.timer.state,
            State::Paused {
                left: Duration::from_secs(2000)
            }
        );
        assert!(!stage.face(at(601.0), 800, 100).contains("Until"));
        stage.press(1000.0);
        assert_eq!(stage.timer.next(at(1000.0), false), Some(at(3000.0).wall));
        assert!(stage.timer.until.is_none());
        let mut stage = Stage::until("1:00", "toggle");
        stage.press(0.0);
        stage.act(600.0, |timer, cx| timer.turn(2, false, cx));
        assert!(stage.timer.until.is_none());
        assert_eq!(stage.timer.next(at(600.0), false), Some(at(2720.0).wall));
        // The next start is until the same time again.
        stage.timer.reset();
        stage.press(700.0);
        assert_eq!(stage.timer.next(at(700.0), false), Some(at(2600.0).wall));
    }

    #[test]
    fn a_time_that_nobody_can_read_starts_nothing() {
        let mut stage = Stage::until("tea", "toggle");
        assert!(stage.face(at(0.0), 120, 120).contains("--:--"));
        stage.now(at(0.0), |timer, cx| {
            timer.press(cx);
            timer.release(cx);
        });
        assert_eq!(stage.timer.state, State::Ready);
        let sent = stage.inbox.try_iter().last().unwrap().1;
        assert!(matches!(sent, FromProvider::Failed { .. }), "{sent:?}");
    }

    #[test]
    fn a_time_of_the_day_can_be_set_on_the_strip() {
        let mut stage = Stage::new("set");
        stage.open();
        // The time beside the bar goes to "Until", and it begins with 0:30.
        assert_eq!(stage.panel(0.2, tap(130)), ["draw"]);
        // "in 13 min 20 s" changes with each second.
        assert_eq!(stage.timer.next(at(0.5), false), Some(at(0.54).wall));
        assert_eq!(stage.tick(0.5), ["draw"]);
        assert_eq!(stage.timer.next(at(0.5), false), Some(at(1.0).wall));
        assert_eq!(stage.tick(1.0), ["draw"]);
        // "Edit" keeps what it is, and a word slides to its place.
        assert_eq!(stage.panel(1.0, tap(690)), ["keys 8", "draw"]);
        stage.panel(1.0, PanelEvent::KeyDown { key: 1 });
        stage.panel(1.1, PanelEvent::KeyUp { key: 1 });
        let swipe = |from, to| PanelEvent::Swipe {
            from: (from, 50),
            to: (to, 50),
        };
        assert_eq!(stage.panel(1.2, swipe(300, 500)), ["draw"]);
        assert_eq!(stage.timer.next(at(1.2), false), Some(at(1.24).wall));
        assert_eq!(stage.tick(1.45), ["draw"]);
        assert_eq!(stage.timer.next(at(1.45), false), None);
        assert_eq!(stage.panel(1.5, swipe(500, 300)), ["draw"]);
        assert_eq!(stage.timer.whole.as_secs(), 300);
        stage.now(at(2.4), |timer, cx| timer.panel(tap(780), cx));
        // It is remembered in the settings, with all that was there.
        let sent: Vec<_> = stage.inbox.try_iter().collect();
        let saved = sent.into_iter().find_map(|(_, sent)| match sent {
            FromProvider::Settings { settings, .. } => Some(settings),
            _ => None,
        });
        let saved = saved.unwrap();
        assert_eq!(
            (&saved[MODE], &saved["minutes"]),
            (&json!("until"), &json!(5))
        );
        // 1:30 of the clock, although it took a moment.
        let end = at(4400.0);
        assert_eq!(stage.timer.next(at(2.4), false), Some(at(5.4).wall));
        assert_eq!(stage.tick(5.4), ["close"]);
        stage.panel(5.4, PanelEvent::Closed);
        assert_eq!(stage.timer.next(at(30.0), false), Some(end.wall));
        // The next time it begins with a time of the day, also after the item was forgotten.
        let mut stage = Stage::new("set");
        stage.timer.settings(&saved);
        stage.open();
        assert!(stage.timer.panel.unwrap().choice.is_until);
        let started = |stage: &mut Stage| {
            let sent = stage.drawings(3.0);
            format!("{sent:?}").contains("Started until 0:30")
        };
        assert_eq!(stage.panel(2.0, tap(780)), ["started"]);
        assert!(started(&mut stage));
    }

    #[test]
    fn the_large_view_says_until_when() {
        for (press, words) in [
            (false, "Ready, until this time"),
            (true, "Running until 1:00"),
        ] {
            let mut stage = Stage::until("1:00", "toggle");
            if press {
                stage.press(0.0);
            }
            stage.timer.view = Some(View {
                size: Some((800, 100)),
                until: None,
            });
            stage.now(at(1.0), |timer, cx| timer.draw_view(cx));
            let sent = format!("{:?}", stage.inbox.try_iter().last().unwrap().1);
            assert!(sent.contains(words), "{sent}");
        }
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
                    face(&mut pen, name, "Timer", "", "play", "23:59:59", TEXT, part);
                    let drawing = pen.finish();
                    check(&drawing, width, height);
                    let file = format!("timer-{progress}-{number}");
                    save(&drawing, &file, width, height);
                }
            }
        }
    }
}
