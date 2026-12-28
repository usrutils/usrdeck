// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Shows the time shortly before an hour, half hour or quarter, and how it changes, as TV
//! stations do. It lies over the strip, or over the last key of the first row, and what is below
//! goes on and gets all input.

use jiff::{Timestamp, ZonedDateTime};
use usrdeck_builtin::signal::{self, Alarm, Local};
use usrdeck_core::units::TimeStyle;

use super::paint::clear;
use super::*;
use crate::marks;

pub(super) const FADE: Duration = Duration::from_millis(600);
/// The most before the change for somebody who tries it out.
const SHORT_LEAD: Duration = Duration::from_secs(3);
/// When the clock and the announcement are further apart, somebody set the clock or the computer
/// slept.
const TOLERANCE: Duration = Duration::from_millis(200);
/// How dark it gets behind the digits, and at the ends of the strip.
const DARK: [f32; 2] = [0.99, 0.78];

/// What the daemon needs to know the time of day.
#[derive(Default)]
pub(super) struct TimeOfDay {
    pub(super) local: Local,
    /// None until somebody wants announcements.
    alarm: Option<Alarm>,
}

#[cfg(test)]
impl TimeOfDay {
    pub(super) fn is_resting(&self) -> bool {
        self.alarm.is_none()
    }
}

/// An announcement on one deck.
pub(super) struct Signal {
    part: Part,
    /// The last second before the mark, and the mark.
    times: [ZonedDateTime; 2],
    is_trial: bool,
    starts: Instant,
    /// When the digits change.
    change: Instant,
    /// How long the new time stays.
    stay: Duration,
    /// What the deck shows of it. None: nothing yet.
    stage: Option<Stage>,
    /// The digits, for the time since the change.
    digits: Option<(Option<Duration>, RgbaImage)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Stage {
    /// How much of it is there, up to 1.
    level: f32,
    /// Since the change of the digits. None: before it.
    passed: Option<Duration>,
}

impl Signal {
    fn new(
        part: Part,
        mark: ZonedDateTime,
        now: Instant,
        [left, stay]: [Duration; 2],
        is_trial: bool,
    ) -> Self {
        let before = mark.timestamp() - Duration::from_secs(1);
        let before = ZonedDateTime::new(before, mark.time_zone().clone());
        Self {
            part,
            times: [before, mark],
            is_trial,
            starts: now,
            change: now + left,
            stay,
            stage: None,
            digits: None,
        }
    }

    fn leaves(&self) -> Instant {
        self.change + self.stay
    }

    fn end(&self) -> Instant {
        self.leaves() + FADE
    }

    fn stage(&self, now: Instant) -> Stage {
        Stage {
            level: progress(self.starts, now).min(1. - progress(self.leaves(), now)),
            passed: now
                .checked_duration_since(self.change)
                .map(|passed| passed.min(signal::CHANGE)),
        }
    }

    /// The next time at which something begins or ends.
    pub(super) fn due(&self) -> Option<Instant> {
        let now = Instant::now();
        let mut times = [self.change, self.leaves(), self.end()].into_iter();
        // One that is over by now is seen as a movement.
        times.find(|time| *time > now)
    }

    /// The deck shows something else than it should at this time.
    fn is_moving(&self, now: Instant) -> bool {
        self.stage != Some(self.stage(now)) || now >= self.leaves()
    }

    /// Whether it still ends at its mark, by the clock.
    fn is_exact(&self, clock: Timestamp, now: Instant) -> bool {
        let passed = |from, to: Instant| to.saturating_duration_since(from).as_nanos() as i128;
        let left = passed(now, self.change) - passed(self.change, now);
        let wanted = self.times[1].timestamp().as_nanosecond() - clock.as_nanosecond();
        (left - wanted).unsigned_abs() <= TOLERANCE.as_nanos()
    }
}

/// How far something is that fades since then, up to 1.
pub(super) fn progress(since: Instant, now: Instant) -> f32 {
    let passed = now.saturating_duration_since(since).as_secs_f32();
    let part = (passed / FADE.as_secs_f32()).min(1.);
    part * part * (3. - 2. * part)
}

impl Daemon {
    fn lead(&self) -> Duration {
        Duration::from_secs(self.settings.time_signal_before.into())
    }

    /// Sets the alarm for the next announcement.
    pub(super) fn wait_for_mark(&mut self) {
        let is_wanted = self.settings.time_signal.minutes().is_some();
        let has_clock = self.has_clock();
        if (is_wanted || has_clock) && self.time.alarm.is_none() {
            let events = self.events.clone();
            let ring = move || events.send(Event::Time).is_ok();
            self.time.alarm = Some(Alarm::start(ring));
        }
        let zone = self.time.local.zone();
        if let Some(alarm) = &self.time.alarm {
            let now = ZonedDateTime::now().with_time_zone(zone);
            let wake = is_wanted.then(|| marks::wake(&now, self.lead())).flatten();
            let minute = has_clock.then(|| marks::next_minute(&now)).flatten();
            alarm.set(wake.into_iter().chain(minute).min());
        }
    }

    /// The alarm rang. It also does that when somebody sets the clock, and after a sleep.
    pub(super) fn time_has_come(&mut self, clock: ZonedDateTime, now: Instant) {
        let clock = clock.with_time_zone(self.time.local.zone());
        self.announce(&clock, now);
        self.draw_clocks(&clock);
        self.wait_for_mark();
    }

    /// `clock` and `now` are the same moment.
    pub(super) fn announce(&mut self, clock: &ZonedDateTime, now: Instant) {
        let minutes = self.settings.time_signal.minutes();
        let mark = minutes.and_then(|minutes| marks::begins(clock, minutes, self.lead()));
        self.on_all(|daemon| {
            let running = daemon.desk.signal.as_ref();
            if running.is_some_and(|one| !one.is_trial && !one.is_exact(clock.timestamp(), now)) {
                daemon.drop_signal();
            }
            let Some(mark) = &mark else { return };
            let running = daemon.desk.signal.as_ref();
            let has_begun = running.is_some_and(|one| !one.is_trial && one.times[1] == *mark);
            if daemon.desk.deck.is_some() && !has_begun {
                let left = marks::until(clock, mark);
                let _ = daemon.begin_signal(mark.clone(), now, left, false);
            }
        });
    }

    /// For somebody who tries it out, also on the deck of the editor.
    pub(super) fn show_time(&mut self) -> Result<(), String> {
        let clock = ZonedDateTime::now().with_time_zone(self.time.local.zone());
        let minutes = self.settings.time_signal.minutes().unwrap_or(60);
        let mark = marks::next(&clock, minutes).ok_or("there is no next hour")?;
        let lead = SHORT_LEAD.min(self.lead());
        let mut result = Err("no deck is connected".to_owned());
        self.on_all(|daemon| {
            if daemon.is_visible() {
                let one = daemon.begin_signal(mark.clone(), Instant::now(), lead, true);
                if result.is_err() {
                    result = one.map_err(Into::into);
                }
            }
        });
        result
    }

    /// Why nothing can be shown over the deck now.
    pub(super) fn problem_with_signal(&self) -> Option<&'static str> {
        let desk = &self.desk;
        if desk.state.brightness == 0 {
            Some("the deck is dark")
        } else if self.is_asleep() {
            Some("the deck is in standby")
        } else if desk.menu.is_some() || desk.panel.is_some() || desk.flash.is_on() {
            Some("something else is over the deck")
        } else {
            None
        }
    }

    fn begin_signal(
        &mut self,
        mark: ZonedDateTime,
        now: Instant,
        left: Duration,
        is_trial: bool,
    ) -> Result<(), &'static str> {
        if let Some(problem) = self.problem_with_signal() {
            return Err(problem);
        }
        let deck = self.layout_deck();
        let part = match deck.strip {
            Some(_) => Part::Strip,
            None if deck.columns == 0 || deck.key_size == 0 => {
                return Err("the deck has no pictures");
            }
            None => Part::Key(deck.columns - 1),
        };
        let stay = Duration::from_secs(self.settings.time_signal_after.into());
        self.desk.signal = Some(Signal::new(part, mark, now, [left, stay], is_trial));
        Ok(())
    }

    fn drop_signal(&mut self) {
        self.redraw_below_signal();
        self.desk.signal = None;
    }

    pub(super) fn is_signal_moving(&self, now: Instant) -> bool {
        let signal = self.desk.signal.as_ref();
        signal.is_some_and(|signal| signal.is_moving(now))
    }

    pub(super) fn redraw_below_signal(&mut self) {
        if let Some(part) = self.desk.signal.as_ref().map(|signal| signal.part) {
            self.redraw(part);
        }
    }

    pub(super) fn has_signal_on(&self, part: Part) -> bool {
        let signal = self.desk.signal.as_ref();
        signal.is_some_and(|signal| signal.part == part)
    }

    pub(super) fn do_what_is_due_for_signal(&mut self, now: Instant) {
        let Some(signal) = &self.desk.signal else {
            return;
        };
        if now >= signal.end() || self.problem_with_signal().is_some() {
            self.drop_signal();
        }
    }

    pub(super) fn lay_signal_over(&mut self, part: Part, picture: &mut RgbaImage, now: Instant) {
        if !self.has_signal_on(part) {
            return;
        }
        let (accent, font) = self.accent_and_font(&Look::default());
        let Some(signal) = &mut self.desk.signal else {
            return;
        };
        let stage = signal.stage(now);
        signal.stage = Some(stage);
        let (width, height) = picture.dimensions();
        // Only as wide as the digits can be.
        let field = (width.min(height * 4), height);
        let is_new = |(passed, digits): &(Option<Duration>, RgbaImage)| {
            *passed != stage.passed || digits.dimensions() != field
        };
        if signal.digits.as_ref().is_none_or(is_new) {
            let [old, new] = &signal.times;
            let animation = self.settings.time_signal_animation;
            let style = TimeStyle::system();
            let mut drawing = signal::face([old, new], style, animation, stage.passed, field);
            drawing.set_accent(&accent);
            drawing.font = font;
            let digits = clear(self.painter.as_mut(), drawing, field.0, field.1);
            signal.digits = Some((stage.passed, digits));
        }
        if let Some((_, digits)) = &signal.digits {
            darken(picture, stage.level);
            // The digits come last and go first, so they never mix with other text.
            lay_part_over(picture, digits, ((stage.level - 0.4) / 0.6).max(0.));
        }
    }
}

/// Most in the middle, where the digits are.
fn darken(picture: &mut RgbaImage, level: f32) {
    let (width, height) = picture.dimensions();
    let is_wide = width > 2 * height;
    let left = |column: u32| {
        let away = ((column as f32 + 0.5) / width as f32 * 2. - 1.).abs();
        // The digits are in the inner half.
        let away = if is_wide {
            (away * 2. - 1.).max(0.)
        } else {
            0.
        };
        let dark = DARK[0] + (DARK[1] - DARK[0]) * away * away * (3. - 2. * away);
        ((1. - dark * level) * 256.) as u32
    };
    let left: Vec<u32> = (0..width).map(left).collect();
    for row in picture.chunks_exact_mut(width as usize * 4) {
        for (pixel, left) in row.as_chunks_mut::<4>().0.iter_mut().zip(&left) {
            for color in &mut pixel[..3] {
                *color = (u32::from(*color) * left / 256) as u8;
            }
        }
    }
}

/// In the middle, as `lay_over`, but only a part of it.
pub(super) fn lay_part_over(ground: &mut RgbaImage, picture: &RgbaImage, level: f32) {
    let x = (ground.width().saturating_sub(picture.width())) / 2;
    let level = (level * 256.) as u32;
    if level >= 256 {
        return crate::slides::lay_over(ground, picture, x);
    }
    let mut thin = picture.clone();
    for value in thin.iter_mut() {
        *value = (u32::from(*value) * level / 256) as u8;
    }
    crate::slides::lay_over(ground, &thin, x);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn begin(now: Instant) -> Signal {
        let mark = "2026-05-04T15:00+02[Europe/Berlin]".parse().unwrap();
        Signal::new(
            Part::Strip,
            mark,
            now,
            [7, 2].map(Duration::from_secs),
            false,
        )
    }

    #[test]
    fn it_comes_changes_stays_and_goes() {
        let start = Instant::now();
        let signal = begin(start);
        assert_eq!(signal.times[0].strftime("%H:%M").to_string(), "14:59");
        let stage = |ms| signal.stage(start + Duration::from_millis(ms));
        let level = |ms| stage(ms).level;
        assert_eq!((level(0), level(600), level(9000)), (0., 1., 1.));
        assert!((level(300) - 0.5).abs() < 0.01 && (level(9300) - 0.5).abs() < 0.01);
        assert_eq!(level(9600), 0.);
        assert_eq!(stage(6999).passed, None);
        assert_eq!(stage(7000).passed, Some(Duration::ZERO));
        // From there on nothing moves.
        assert_eq!(stage(8000), stage(8500));
        assert_eq!(signal.end(), start + Duration::from_millis(9600));
    }

    #[test]
    fn it_notices_a_clock_that_was_set() {
        let start = Instant::now();
        let signal = begin(start);
        let clock =
            |second: &str| -> Timestamp { format!("2026-05-04T{second}+02:00").parse().unwrap() };
        let later = |seconds| start + Duration::from_secs(seconds);
        assert!(signal.is_exact(clock("14:59:53"), start));
        assert!(signal.is_exact(clock("15:00:01.1"), later(8)));
        assert!(!signal.is_exact(clock("15:00:01"), later(7)));
        assert!(!signal.is_exact(clock("14:59:50"), start));
    }

    #[test]
    fn what_is_below_still_shows_a_little() {
        let mut strip = RgbaImage::from_pixel(800, 100, image::Rgba([200, 200, 200, 255]));
        darken(&mut strip, 1.);
        let at = |x| strip.get_pixel(x, 50)[0];
        assert!(at(400) < 15 && at(0) > 40 && at(0) < 50);
        assert_eq!(
            (at(0), at(250), strip.get_pixel(0, 0)[3]),
            (at(799), at(400), 255)
        );
    }
}
