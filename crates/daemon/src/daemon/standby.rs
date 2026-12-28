// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A deck that nobody uses gets dark, and shows the time, nothing or another profile.
//!
//! For that, a second desk takes over the screen. The one for normal use stays as it is, so the
//! editor still shows it, and nothing of it can reach the deck until somebody wakes it.

use usrdeck_builtin::standby;
use usrdeck_core::grant::Permission;
use usrdeck_core::standby::{NEVER, Standby, StandbyShows};
use usrdeck_core::units::TimeStyle;

use super::notice::Board;
use super::*;
use crate::state::Open;

/// The desk for the standby of desk 2 has the number 1002. No computer has that many decks.
pub(super) const STANDBY: usize = 1000;
/// The dial that wakes the deck often turns further. A longer pause than this ends the turn.
const PAUSE: Duration = Duration::from_millis(500);
/// How bright the clock is, next to what is on a deck in normal use.
const DIM: f32 = 0.65;
/// The longest time that an item can keep a deck awake with one message.
const LONGEST: Duration = Duration::from_secs(60 * 60);

/// On the desk for normal use: what leads to standby and out of it.
pub(super) struct Rest {
    /// When somebody used the deck last.
    used: Instant,
    /// Until when items keep it awake.
    calls: HashMap<String, Instant>,
    /// This dial woke the deck and may still turn until then.
    turns: Option<(u8, Instant)>,
    /// They are down since before the deck woke.
    dials: BTreeSet<u8>,
}

impl Default for Rest {
    fn default() -> Self {
        Self {
            used: Instant::now(),
            calls: HashMap::new(),
            turns: None,
            dials: BTreeSet::new(),
        }
    }
}

/// On the desk that has the screen in the meantime.
pub(super) struct Night {
    shows: StandbyShows,
    items_work: bool,
    /// The clock, where there is something of it.
    clock: HashMap<Part, RgbaImage>,
}

impl Desk {
    pub(super) fn is_for_standby(&self) -> bool {
        self.night.is_some()
    }

    /// What lies below everything.
    pub(super) fn ground(&self, part: Part, deck: &DeckInfo) -> RgbaImage {
        let clock = self.night.as_ref().and_then(|night| night.clock.get(&part));
        clock.cloned().unwrap_or_else(|| blank(size(part, deck)))
    }
}

impl Daemon {
    /// The current deck is in standby, and this is its desk for normal use.
    pub(super) fn is_resting(&self) -> bool {
        self.is_in_standby(&self.desk)
    }

    pub(super) fn is_in_standby(&self, desk: &Desk) -> bool {
        let number = desk.number + STANDBY;
        self.desk.number == number || self.others.iter().any(|other| other.number == number)
    }

    /// Nobody sees this desk, not even in the editor. Its pictures stay as they are for the moment
    /// when it wakes.
    pub(super) fn is_asleep(&self) -> bool {
        self.is_resting() && !self.is_watched(self.desk.number)
    }

    /// The screen of the current deck, whoever has it.
    pub(super) fn any_screen(&self) -> Option<&Screen> {
        let number = self.desk.number + STANDBY;
        let mut others = self.others.iter();
        let other = others.find(|other| other.number == number);
        let screen = self.desk.screen.as_ref();
        screen
            .or(other.and_then(|other| other.screen.as_ref()))
            .map(|screen| &**screen)
    }

    /// To the desk with this number. When that was for a standby that is over, to the one for
    /// normal use.
    pub(super) fn turn_to_or_awake(&mut self, number: usize) -> bool {
        self.turn_to(number) || self.turn_to(number % STANDBY)
    }

    fn standby_of(&self, settings: &Settings) -> Standby {
        let own = settings.decks.get(&self.desk.id);
        let own = own.and_then(|own| own.standby.as_ref());
        own.unwrap_or(&settings.standby).clone()
    }

    /// Somebody did something with the current deck.
    pub(super) fn note_use(&mut self) {
        self.desk.rest.used = Instant::now();
    }

    /// When the current deck goes into standby, if nothing happens until then.
    pub(super) fn due_for_standby(&self) -> Option<Instant> {
        let screen = self.desk.screen.as_ref()?;
        if self.desk.is_for_standby() || !has_pictures(screen.info()) {
            return None;
        }
        let standby = self.standby_of(&self.settings);
        let after = Duration::from_secs(u64::from(standby.minutes) * 60);
        let starts = standby.on && standby.minutes != NEVER;
        starts.then(|| self.desk.rest.used + after)
    }

    pub(super) fn do_what_is_due_for_standby(&mut self, now: Instant) {
        if self.due_for_standby().is_none_or(|due| now < due) {
            return;
        }
        let rest = &mut self.desk.rest;
        rest.calls.retain(|_, until| now < *until);
        let is_called = !rest.calls.is_empty();
        let is_down = !self.desk.keys.is_empty() || !self.desk.dials.is_empty();
        if is_called || is_down || self.problem_with_standby().is_some() {
            // That is use as well.
            self.desk.rest.used = now;
        } else if let Err(problem) = self.start_standby(now) {
            eprintln!("usrdeckd: no standby: {problem}");
            self.desk.rest.used = now;
        }
    }

    fn problem_with_standby(&self) -> Option<&'static str> {
        let desk = &self.desk;
        let is_covered = desk.menu.is_some() || desk.panel.is_some() || desk.flash.is_on();
        is_covered.then_some("something else is over the deck")
    }

    /// Because somebody wants it now.
    pub(super) fn turn_standby(&mut self, is_on: bool) -> Result<(), String> {
        if self.desk.is_for_standby() || !is_on {
            // The action for standby is on the profile for standby, too.
            self.wake();
            return Ok(());
        }
        if self.is_resting() {
            return Ok(());
        }
        if let Some(problem) = self.problem_with_standby() {
            return Err(problem.into());
        }
        self.start_standby(Instant::now())
    }

    fn start_standby(&mut self, now: Instant) -> Result<(), String> {
        let screen = self.desk.screen.as_ref().ok_or("no deck is connected")?;
        let info = screen.info().clone();
        if !has_pictures(&info) {
            return Err("the deck has no pictures".into());
        }
        // Nobody waits for the release of what is down.
        self.release(|_| true);
        self.desk.waiting.clear();
        let standby = self.standby_of(&self.settings);
        let number = self.desk.number;
        let is_profile = standby.shows == StandbyShows::Profile;
        let profile = standby.profile.filter(|_| is_profile);
        let profile = profile.filter(|id| self.store.get(id).is_some());
        let open = Open {
            profile: profile.unwrap_or_default(),
            brightness: match standby.shows {
                StandbyShows::Black => 0,
                _ => standby.brightness.min(self.desk.state.brightness),
            },
            ..Open::default()
        };
        let mut desk = Desk::new(number + STANDBY, self.desk.id.clone(), open);
        desk.deck = Some(info);
        desk.screen = self.desk.screen.take();
        self.desk.board = Board::default();
        desk.night = Some(Night {
            shows: standby.shows,
            items_work: standby.items_work,
            clock: HashMap::new(),
        });
        self.others.push(desk);
        self.turn_to(number + STANDBY);
        self.send_brightness();
        self.draw_clock(&ZonedDateTime::now());
        self.desk.next_paint = now;
        self.paint_all();
        self.turn_to(number);
        self.arrange_all();
        self.wait_for_mark();
        self.tell_status();
        Ok(())
    }

    /// Gives the screen back. False: the current deck is not in standby.
    pub(super) fn end_standby(&mut self) -> bool {
        let number = self.desk.number % STANDBY;
        if !self.turn_to(number + STANDBY) {
            return false;
        }
        let keys: Vec<u8> = self.desk.keys.keys().copied().collect();
        let dials: Vec<u8> = self.desk.dials.keys().copied().collect();
        self.empty();
        for (item, provider) in std::mem::take(&mut self.desk.known) {
            let is_deleted = false;
            self.send_to(&provider, ToProvider::Away { item, is_deleted });
        }
        let screen = self.desk.screen.take();
        self.turn_to(number);
        self.others.retain(|desk| desk.number != number + STANDBY);
        self.desk.screen = screen;
        for key in keys {
            self.hold_for_nobody(Input::KeyDown { key }, None);
        }
        for dial in dials {
            self.hold_for_nobody(Input::DialDown { dial }, None);
        }
        true
    }

    /// Everything is as it was before the standby.
    pub(super) fn wake(&mut self) {
        if !self.end_standby() {
            return;
        }
        self.note_use();
        self.send_brightness();
        // They may be a little old, and new ones follow as soon as the items have drawn.
        self.send_all_pictures();
        self.arrange_all();
        self.paint_all();
        self.wait_for_mark();
        self.tell_status();
    }

    /// The release and the rest of the turn do nothing.
    fn hold_for_nobody(&mut self, input: Input, connection: Option<u64>) {
        let held = Held::new(Vec::new(), connection);
        match input {
            Input::KeyDown { key } => {
                self.desk.keys.entry(key).or_insert(held);
            }
            Input::DialDown { dial } => {
                self.desk.dials.entry(dial).or_insert(held);
                self.desk.rest.dials.insert(dial);
            }
            Input::DialTurn { dial, .. } => {
                self.desk.rest.turns = Some((dial, Instant::now() + PAUSE));
            }
            _ => {}
        }
    }

    /// True: it was for the standby, and does nothing on the page for normal use.
    pub(super) fn standby_input(&mut self, input: Input, connection: Option<u64>) -> bool {
        if self.desk.is_for_standby() {
            return false;
        }
        self.note_use();
        let number = self.desk.number;
        if !self.turn_to(number + STANDBY) {
            return self.belongs_to_waking(input);
        }
        let is_release = matches!(input, Input::KeyUp { .. } | Input::DialUp { .. });
        // Who sees the normal page does not mean something on another one.
        let connected = connection.and_then(|number| self.connections.get(&number));
        let is_editor = connected.is_some_and(|connection| connection.is_subscribed);
        if is_release || (!is_editor && self.is_for_item(input)) {
            self.input(input, connection);
            self.turn_to_or_awake(number);
            return true;
        }
        self.wake();
        self.hold_for_nobody(input, connection);
        true
    }

    fn belongs_to_waking(&mut self, input: Input) -> bool {
        let rest = &mut self.desk.rest;
        match input {
            Input::DialUp { dial } => {
                rest.dials.remove(&dial);
                false
            }
            Input::DialTurn { dial, .. } => {
                let now = Instant::now();
                let goes_on = |(own, until): (u8, Instant)| own == dial && now < until;
                if rest.turns.is_some_and(goes_on) {
                    rest.turns = Some((dial, now + PAUSE));
                    return true;
                }
                rest.dials.contains(&dial)
            }
            _ => false,
        }
    }

    /// Whether something on the profile for standby wants it. A press on what only shows something
    /// is as good as one on an empty place.
    fn is_for_item(&self, input: Input) -> bool {
        let desk = &self.desk;
        if !desk.night.as_ref().is_some_and(|night| night.items_work) {
            return false;
        }
        if desk.flash.is_on() || desk.panel.is_some() || desk.menu.is_some() {
            return true;
        }
        let reacts = |id: &String| {
            let item = desk.now.find(id);
            item.is_some_and(|item| {
                let info = self.info(&item.action);
                !item.extras.is_empty() || info.is_none_or(|info| !info.ignores_press)
            })
        };
        match input {
            Input::KeyDown { key } => {
                let own = desk.item_on_key(key).map(|item| item.id.clone());
                self.widget_of_key(key)
                    .or(own)
                    .is_some_and(|id| reacts(&id))
            }
            Input::DialDown { dial } => self.dial_item(dial).is_some_and(|id| reacts(&id)),
            Input::DialTurn { dial, .. } => self.dial_item(dial).is_some(),
            Input::Tap { x, .. } => self.widget_at(x).is_some_and(|(id, ..)| reacts(&id)),
            Input::Swipe { from, .. } => self.widget_at(from.0).is_some_and(|(id, ..)| reacts(&id)),
            Input::KeyUp { .. } | Input::DialUp { .. } => true,
        }
    }

    /// An item wants somebody to look, for example a timer that is over.
    pub(super) fn wake_from(&mut self, provider: &str, name: &str, seconds: u32) {
        let Some(id) = self.turn_to_item(name) else {
            return;
        };
        if self.desk.is_for_standby() {
            // It is there already, and a touch has to find it.
            return;
        }
        if let Err(problem) = self.may_take_deck(provider, &id) {
            eprintln!("usrdeckd: {provider}: cannot wake the deck: {problem}");
            return;
        }
        self.wake();
        self.note_use();
        let time = Duration::from_secs(seconds.into()).min(LONGEST);
        if time.is_zero() {
            self.desk.rest.calls.remove(&id);
        } else {
            self.desk.rest.calls.insert(id, Instant::now() + time);
        }
    }

    /// Whether an item may take the whole deck from its user, with a flash or by waking it.
    pub(super) fn may_take_deck(&self, provider: &str, id: &str) -> Result<(), String> {
        let item = self.profile().and_then(|profile| profile.find(id));
        let item = item.ok_or("this item is not in the open profile")?;
        if provider_of(&item.action) != provider {
            return Err("this item belongs to somebody else".into());
        }
        let mut workers = self.workers.iter();
        if workers.any(|worker| worker.name == provider && worker.is_plugin) {
            let granted = self.granted_to(provider)?;
            if !granted.contains(&Permission::Deck) {
                return Err("it needs the permission deck".into());
            }
        }
        Ok(())
    }

    /// A person wants this, with the tray icon or `usrdeckctl`. What programs do by themselves
    /// wakes nothing.
    pub(super) fn command_by_hand(&mut self, command: Command) -> Result<(), String> {
        self.note_use();
        let is_about_standby = matches!(
            command,
            Command::Standby { .. } | Command::Brightness { .. } | Command::ChangeBrightness { .. }
        );
        if !is_about_standby {
            self.wake();
        }
        self.command(command)
    }

    /// What is different in standby. None: the command does the same as always.
    pub(super) fn command_in_standby(&mut self, command: &Command) -> Option<Result<(), String>> {
        match command {
            Command::Standby { is_on } => return Some(self.turn_standby(*is_on)),
            Command::Brightness { .. } | Command::ChangeBrightness { .. } => {}
            Command::Profile { id } if self.desk.is_for_standby() => {
                // From an item there. Somebody wants to go on with that one.
                if *id != self.desk.state.profile {
                    self.wake();
                }
                return None;
            }
            _ => return None,
        }
        let number = self.desk.number % STANDBY;
        let current = self.desk.number;
        if !self.turn_to(number + STANDBY) {
            return None;
        }
        // Only until it wakes.
        let shows = self.desk.night.as_ref().map(|night| night.shows);
        let old = self.desk.state.brightness;
        match command {
            _ if shows == Some(StandbyShows::Black) => {}
            Command::Brightness { value } => self.set_brightness(*value),
            Command::ChangeBrightness { by } => self.set_brightness(old.saturating_add_signed(*by)),
            _ => {}
        }
        self.turn_to(current);
        Some(Ok(()))
    }

    /// Decks with new settings start over with them.
    pub(super) fn change_standby(&mut self, old: &Settings) {
        self.on_all(|daemon| {
            let new = daemon.standby_of(&daemon.settings);
            if daemon.desk.is_for_standby() || new == daemon.standby_of(old) {
                return;
            }
            daemon.note_use();
            if daemon.is_resting() {
                daemon.wake();
                if new.on {
                    let _ = daemon.start_standby(Instant::now());
                }
            }
        });
    }

    /// Some deck shows the time in standby.
    pub(super) fn has_clock(&self) -> bool {
        let mut desks = std::iter::once(&self.desk).chain(&self.others);
        desks.any(|desk| self.is_clock(desk))
    }

    /// Also when its profile was deleted.
    fn is_clock(&self, desk: &Desk) -> bool {
        let night = desk.night.as_ref();
        night.is_some_and(|night| night.shows != StandbyShows::Black)
            && self.profile_of(desk).is_none()
    }

    /// At every minute, and when somebody sets the clock.
    pub(super) fn draw_clocks(&mut self, clock: &ZonedDateTime) {
        self.on_all(|daemon| {
            if daemon.is_clock(&daemon.desk) {
                daemon.draw_clock(clock);
                daemon.paint_all();
            }
        });
    }

    fn draw_clock(&mut self, clock: &ZonedDateTime) {
        if !self.is_clock(&self.desk) {
            return;
        }
        let deck = self.layout_deck();
        let clock = clock.with_time_zone(self.time.local.zone());
        let style = TimeStyle::system();
        let minute = clock.timestamp().as_second().div_euclid(60);
        let drawings = match deck.strip {
            Some((width, height)) => {
                let (wide, high) = (width.min(height * 4), height - height / 10);
                let drawing = standby::clock(&clock, style, (wide, high));
                let room = ((width - wide) / 6, height - high);
                vec![(Part::Strip, drawing, (wide, high), room)]
            }
            None => {
                let side = deck.key_size - deck.key_size / 8;
                let row = deck.rows.saturating_sub(1) / 2;
                let drawings = standby::on_keys(&clock, style, deck.columns, side);
                let first = row * deck.columns + (deck.columns - drawings.len() as u8) / 2;
                let room = deck.key_size - side;
                let keys = (first..).zip(drawings);
                let keys = keys
                    .map(|(key, drawing)| (Part::Key(key), drawing, (side, side), (room, room)));
                keys.collect()
            }
        };
        let (accent, font) = self.accent_and_font(&Look::default());
        let mut pictures = HashMap::new();
        for (part, mut drawing, (wide, high), room) in drawings {
            drawing.set_accent(&accent);
            drawing.font = font.clone();
            let mut digits = self.painter.paint(&drawing, wide, high);
            for pixel in digits.pixels_mut() {
                for color in &mut pixel.0[..3] {
                    *color = (f32::from(*color) * DIM) as u8;
                }
            }
            let mut picture = blank(size(part, &deck));
            let (right, down) = moved(minute, room);
            let left = (picture.width() - wide - room.0) / 2;
            imageops::replace(&mut picture, &digits, (left + right).into(), down.into());
            pictures.insert(part, picture);
        }
        if let Some(night) = &mut self.desk.night {
            night.clock = pictures;
        }
    }
}

pub(super) fn has_pictures(deck: &DeckInfo) -> bool {
    deck.columns > 0 && deck.key_size > 0
}

/// The digits stand somewhere else in each minute, so that no pixel always shows the same.
fn moved(minute: i64, (right, down): (u32, u32)) -> (u32, u32) {
    // Both go through all of their steps, and together it takes more than two hours.
    let step = |factor: i64, steps: i64, room: u32| {
        let step = (minute * factor).rem_euclid(steps) as u32;
        room * step / (steps as u32 - 1)
    };
    (step(5, 13, right), step(4, 11, down))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_moves_every_minute_and_stays_inside() {
        let room = (66, 10);
        let places: Vec<_> = (0..143).map(|minute| moved(minute, room)).collect();
        for pair in places.windows(2) {
            assert_ne!(pair[0], pair[1]);
        }
        assert!(places.iter().all(|(x, y)| *x <= 66 && *y <= 10));
        assert!(places.iter().any(|(x, _)| *x == 66) && places.contains(&(0, 0)));
    }
}
