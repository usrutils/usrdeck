// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Shows notifications of the computer over the strip, or over the last key of the first row.
//!
//! They lie only on the picture that goes to the deck. The editor, `Desk::pictures` and what stays
//! on a closed deck never have them, because what they say is private.

use usrdeck_builtin::message::{Message, face};
use usrdeck_core::notice::Notices;

use super::paint::{BUSY, clear, size};
use super::signal::{lay_part_over, progress};
use super::*;
use crate::notices::Notice;
use crate::notices::queue::{Queue, Waiting};
use crate::slides::blend;

/// After somebody used the deck, nothing comes up for this long.
const PAUSE: Duration = Duration::from_secs(2);
/// A finger that comes this shortly after the start wanted what was there before.
const SURPRISE: Duration = Duration::from_millis(400);
/// One that was interrupted earlier comes again.
const READ: Duration = Duration::from_millis(1500);
/// How dark it gets behind the text.
const DARK: f32 = 0.96;
/// The most apps to choose from.
const MOST_KNOWN: usize = 50;

/// Starts to listen, and ends that when the value is dropped.
pub type Listen = Box<dyn Fn(SyncSender<Event>) -> Result<Box<dyn Send>, String>>;

/// What belongs to no deck.
#[derive(Default)]
pub(super) struct Hearing {
    /// None: nobody can listen here, or a test does not want to.
    listen: Option<Listen>,
    listener: Option<Box<dyn Send>>,
    /// The apps that sent something since the start.
    apps: BTreeSet<String>,
    last_id: u64,
}

/// On one deck.
#[derive(Default)]
pub(super) struct Board {
    queue: Queue,
    showing: Option<Showing>,
    /// When somebody used the deck.
    used: Option<Instant>,
    /// It closed one, and its release has nobody.
    key: Option<u8>,
}

struct Showing {
    waiting: Waiting,
    part: Part,
    starts: Instant,
    leaves: Instant,
    /// How much of it the deck shows, up to 1.
    level: f32,
    /// When to look at it again.
    next: Instant,
    /// The text and the picture.
    face: Option<RgbaImage>,
}

impl Showing {
    fn level_at(&self, now: Instant) -> f32 {
        progress(self.starts, now).min(1. - progress(self.leaves, now))
    }

    fn is_leaving(&self, now: Instant) -> bool {
        now >= self.leaves
    }

    /// Fades out from where it is.
    fn leave(&mut self, now: Instant) {
        if self.is_leaving(now) {
            return;
        }
        let came = now.saturating_duration_since(self.starts);
        let missing = super::signal::FADE.saturating_sub(came);
        self.leaves = now.checked_sub(missing).unwrap_or(now);
        self.next = now;
    }
}

impl Board {
    pub(super) fn due(&self) -> Option<Instant> {
        if let Some(showing) = &self.showing {
            return Some(showing.next);
        }
        let used = self.used.filter(|_| !self.queue.is_empty())?;
        // Everything else that is in the way tells when it ends.
        Some(used + PAUSE).filter(|end| *end > Instant::now())
    }

    /// The one on the deck makes room, and comes again if nobody could read it.
    fn step_aside(&mut self, now: Instant) {
        if let Some(showing) = &mut self.showing
            && !showing.is_leaving(now)
        {
            if now.saturating_duration_since(showing.starts) < READ {
                self.queue.put_back(showing.waiting.clone());
            }
            showing.leave(now);
        }
    }

    fn close(&mut self, id: u64, now: Instant) {
        self.queue.forget(id);
        if let Some(showing) = &mut self.showing
            && showing.waiting.id == id
        {
            showing.leave(now);
        }
    }

    fn close_all(&mut self, now: Instant) {
        self.queue.clear();
        if let Some(showing) = &mut self.showing {
            showing.leave(now);
        }
    }

    /// A clock that stands still never gets to the next picture.
    #[cfg(test)]
    pub(super) fn look_again(&mut self, now: Instant) {
        if let Some(showing) = &mut self.showing {
            showing.next = now;
        }
    }

    #[cfg(test)]
    pub(super) fn is_showing(&self) -> bool {
        self.showing.is_some()
    }
}

impl Daemon {
    pub fn set_notices(&mut self, listen: Listen) {
        self.hearing.listen = Some(listen);
        self.listen_for_notices();
    }

    fn listen_for_notices(&mut self) {
        if !self.settings.notices.on {
            self.hearing.listener = None;
        } else if self.hearing.listener.is_none()
            && let Some(listen) = &self.hearing.listen
        {
            match listen(self.events.clone()) {
                Ok(listener) => self.hearing.listener = Some(listener),
                Err(problem) => eprintln!("usrdeckd: cannot hear notifications: {problem}"),
            }
        }
    }

    pub(super) fn change_notices(&mut self, old: &Notices) {
        let new = &self.settings.notices;
        if new == old {
            return;
        }
        let is_less = !new.on || new.private != old.private || new.without != old.without;
        self.listen_for_notices();
        if is_less {
            let now = Instant::now();
            self.on_all(|daemon| daemon.desk.board.close_all(now));
        }
    }

    /// The names of the apps, for somebody who wants to leave one out.
    pub(super) fn notice_apps(&self) -> Vec<&String> {
        self.hearing.apps.iter().collect()
    }

    pub(super) fn notice_came(&mut self, notice: Notice, now: Instant) {
        let settings = &self.settings.notices;
        if !settings.on {
            // It was on its way when somebody turned it off.
            return;
        }
        let apps = &mut self.hearing.apps;
        if apps.len() < MOST_KNOWN && !apps.contains(&notice.app) {
            apps.insert(notice.app.clone());
        }
        if !settings.leaves_out(&notice.app) {
            self.put_on_decks(notice, now);
        }
    }

    fn put_on_decks(&mut self, notice: Notice, now: Instant) {
        self.hearing.last_id += 1;
        let id = self.hearing.last_id;
        let notice = Arc::new(notice);
        let wakes = self.settings.notices.wake;
        self.on_all(|daemon| {
            if daemon.desk.is_for_standby() || daemon.part_for_notice().is_none() {
                return;
            }
            if daemon.is_resting() {
                if !wakes {
                    return;
                }
                daemon.wake();
            }
            daemon.desk.board.queue.push(id, notice.clone(), now);
        });
    }

    /// For somebody who wants to see how it looks.
    pub(super) fn try_notice(&mut self) -> Result<(), String> {
        if let Some(problem) = usrdeck_core::notice::PROBLEM {
            return Err(problem.into());
        }
        if self.desk.screen.is_none() {
            return Err(match self.is_resting() {
                true => "the deck is in standby".into(),
                false => "no deck is connected".into(),
            });
        }
        if self.part_for_notice().is_none() {
            return Err("this deck has no touch strip, and the setting for a key is off".into());
        }
        if let Some(problem) = self.problem_with_signal() {
            return Err(problem.into());
        }
        let mut notice = Notice::new(
            "usrdeck",
            "This is a notification",
            "It goes after a few seconds. Tap it to close it now, or swipe to close all.",
        );
        notice.is_urgent = true;
        self.put_on_decks(notice, Instant::now());
        Ok(())
    }

    /// Where notifications come up on the current deck.
    fn part_for_notice(&self) -> Option<Part> {
        let deck = self.desk.deck.as_ref()?;
        if deck.strip.is_some() {
            return Some(Part::Strip);
        }
        let has_keys = deck.columns > 0 && deck.key_size > 0;
        (has_keys && self.settings.notices.on_key).then(|| Part::Key(deck.columns - 1))
    }

    /// Something else needs the place of a notification, or nobody would see it.
    fn is_place_taken(&self) -> bool {
        let desk = &self.desk;
        desk.screen.is_none()
            || desk.signal.is_some()
            || desk.preview.due().is_some()
            || self.problem_with_signal().is_some()
    }

    pub(super) fn do_what_is_due_for_notices(&mut self, now: Instant) {
        if self.desk.screen.is_none() {
            // The next picture is a whole one, without it.
            self.desk.board.showing = None;
            return;
        }
        if self.desk.board.showing.is_some() && self.is_place_taken() {
            self.desk.board.step_aside(now);
        }
        let Some(showing) = &self.desk.board.showing else {
            return self.begin_notice(now);
        };
        if now < showing.next {
            return;
        }
        let part = showing.part;
        let is_over = showing.is_leaving(now) && showing.level_at(now) <= 0.;
        let is_busy = self.desk.screen.as_ref().is_some_and(|one| one.is_busy());
        let pause = if is_busy { BUSY } else { self.frame() };
        let Some(showing) = &mut self.desk.board.showing else {
            return;
        };
        if is_over {
            self.desk.board.showing = None;
        } else {
            let level = showing.level_at(now);
            // While nothing moves, only the end is next.
            let rests = level >= 1. && !showing.is_leaving(now);
            showing.next = if rests { showing.leaves } else { now + pause };
            if is_busy && !rests {
                return;
            }
            if std::mem::replace(&mut showing.level, level) == level {
                return;
            }
        }
        if let Some(picture) = self.desk.pictures.get(&part).cloned() {
            self.send_picture(part, picture);
        }
    }

    fn begin_notice(&mut self, now: Instant) {
        if self.desk.board.queue.is_empty() || self.is_place_taken() {
            return;
        }
        let board = &self.desk.board;
        let is_used = board.used.is_some_and(|used| now < used + PAUSE);
        let is_held = !self.desk.dials.is_empty() || !self.desk.keys.is_empty();
        let Some(part) = self.part_for_notice() else {
            return self.desk.board.queue.clear();
        };
        if is_used || is_held {
            return;
        }
        let Some(waiting) = self.desk.board.queue.next(now) else {
            return;
        };
        let seconds = Duration::from_secs(self.settings.notices.seconds.into());
        let face = self.face_of(&waiting, part);
        self.desk.board.showing = Some(Showing {
            waiting,
            part,
            starts: now,
            leaves: now + super::signal::FADE + seconds,
            level: 0.,
            next: now + self.frame(),
            face: Some(face),
        });
    }

    fn face_of(&mut self, waiting: &Waiting, part: Part) -> RgbaImage {
        let notice = &waiting.notice;
        let is_private = self.settings.notices.private;
        let many = format!("{} messages from {}", waiting.count, notice.app);
        let newest = match notice.title.is_empty() {
            true => notice.text.clone(),
            false => format!("{}: {}", notice.title, notice.text),
        };
        let (app, title, text) = match (is_private, waiting.count) {
            (true, 1) => (&*notice.app, "", ""),
            (true, _) => (&*many, "", ""),
            (false, 1) if notice.title.is_empty() => (&*notice.app, &*notice.text, ""),
            (false, 1) => (&*notice.app, &*notice.title, &*notice.text),
            (false, _) => ("", &*many, newest.trim_end_matches([':', ' '])),
        };
        // An app that sends no text at all.
        let app = if app.is_empty() && title.is_empty() {
            &*notice.app
        } else {
            app
        };
        let message = Message {
            app,
            title,
            text,
            has_picture: notice.picture.is_some(),
        };
        let (width, height) = size(part, &self.layout_deck());
        let (mut drawing, place) = face(&message, (width, height));
        let (accent, font) = self.accent_and_font(&Look::default());
        drawing.set_accent(&accent);
        drawing.font = font;
        let mut whole = clear(self.painter.as_mut(), drawing, width, height);
        if let Some(picture) = &notice.picture {
            let (wide, high) = picture.dimensions();
            let scale = (place.width / wide as f32).min(place.height / high as f32);
            let side = |side: u32| ((side as f32 * scale) as u32).max(1);
            let filter = imageops::FilterType::Triangle;
            let mut picture = imageops::resize(picture, side(wide), side(high), filter);
            // As the texts are.
            for pixel in picture.pixels_mut() {
                let alpha = u16::from(pixel[3]);
                for color in &mut pixel.0[..3] {
                    *color = (u16::from(*color) * alpha / 255) as u8;
                }
            }
            let x = place.x + (place.width - picture.width() as f32) / 2.;
            let y = place.y + (place.height - picture.height() as f32) / 2.;
            imageops::replace(&mut whole, &picture, x as i64, y as i64);
        }
        whole
    }

    /// The picture for the deck, with the notification on it.
    pub(super) fn notice_over(&self, part: Part, picture: Arc<RgbaImage>) -> Arc<RgbaImage> {
        let showing = self.desk.board.showing.as_ref();
        let Some(showing) = showing.filter(|one| one.part == part && one.level > 0.) else {
            return picture;
        };
        let mut new = Arc::unwrap_or_clone(picture);
        let (width, height) = new.dimensions();
        let black = RgbaImage::from_pixel(width, height, image::Rgba([0, 0, 0, 255]));
        blend(&mut new, &black, DARK * showing.level);
        if let Some(face) = &showing.face {
            // The text comes last and goes first, so it never mixes with another one.
            lay_part_over(&mut new, face, ((showing.level - 0.4) / 0.6).max(0.));
        }
        Arc::new(new)
    }

    /// True: it was for a notification, and does nothing else.
    pub(super) fn notice_input(&mut self, input: Input, now: Instant) -> bool {
        let board = &mut self.desk.board;
        if let Input::KeyUp { key } = input
            && board.key == Some(key)
        {
            board.key = None;
            return true;
        }
        if let Input::KeyDown { key } = input {
            board.key.take_if(|own| *own == key);
        }
        let is_on_it = |part: Part| match input {
            Input::Tap { .. } | Input::Swipe { .. } => part == Part::Strip,
            Input::KeyDown { key } => part == Part::Key(key),
            _ => false,
        };
        let is_on_strip = |part: Part| {
            let is_dial = matches!(input, Input::DialTurn { .. } | Input::DialDown { .. });
            is_dial && part == Part::Strip
        };
        if let Some(showing) = &board.showing {
            let is_new = now.saturating_duration_since(showing.starts) < SURPRISE;
            let is_seen = !is_new && showing.level_at(now) > 0.5;
            if is_on_it(showing.part) && is_seen {
                let id = showing.waiting.id;
                if let Input::KeyDown { key } = input {
                    board.key = Some(key);
                }
                let is_swipe = matches!(input, Input::Swipe { .. });
                self.note_use();
                self.on_all(|daemon| match is_swipe {
                    true => daemon.desk.board.close_all(now),
                    false => daemon.desk.board.close(id, now),
                });
                return true;
            }
            if is_on_it(showing.part) || is_on_strip(showing.part) {
                // The hand needs what is below.
                board.step_aside(now);
            }
        }
        board.used = Some(now);
        false
    }
}
