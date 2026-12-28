// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What stays on the decks when the daemon ends, and a preview of it.

use usrdeck_core::closed::{Closed, ClosedShows, Front};
use usrdeck_device::End;
use usrdeck_render::{part_of, spread};

use super::standby::has_pictures;
use super::*;
use crate::settings::check_closed;

/// How long a preview is there.
const PREVIEW: Duration = Duration::from_secs(5);
/// The dial that ends it often turns a little further.
const QUIET: Duration = Duration::from_millis(500);

/// On the desk for normal use, also in standby.
#[derive(Default)]
pub(super) struct Preview {
    /// None: there is none now.
    until: Option<Instant>,
    /// They ended it, and their release has nobody.
    keys: BTreeSet<u8>,
    dials: BTreeSet<u8>,
    /// Until then, dials do nothing.
    quiet_until: Option<Instant>,
}

impl Preview {
    pub(super) fn due(&self) -> Option<Instant> {
        self.until
    }
}

impl Daemon {
    /// The decks get their last pictures, all at the same time.
    pub(super) fn leave_decks(&mut self) {
        self.on_all(|daemon| {
            let Some(screen) = daemon.any_screen() else {
                return;
            };
            if daemon.desk.is_for_standby() {
                // The desk for normal use does it.
                return;
            }
            screen.end(daemon.end(daemon.closed(), screen.info()));
        });
    }

    pub(super) fn mark_closed_used(&self) {
        let own = self.settings.decks.values();
        let own = own.filter_map(|deck| deck.closed.as_ref());
        let all = own.chain([&self.settings.closed]);
        let names: BTreeSet<String> = all.filter_map(|closed| closed.picture.clone()).collect();
        if let Some(used) = self.used.as_ref().filter(|_| !names.is_empty()) {
            let _ = used.send(names);
        }
    }

    /// The settings of the current deck.
    fn closed(&self) -> &Closed {
        let own = self.settings.decks.get(&self.desk.id);
        let own = own.and_then(|own| own.closed.as_ref());
        own.unwrap_or(&self.settings.closed)
    }

    /// For somebody who tries it out, maybe with settings that are not saved yet.
    pub(super) fn show_closed(&mut self, closed: Option<Closed>) -> Result<(), String> {
        if let Some(closed) = &closed {
            check_closed(closed)?;
        }
        let Some(screen) = self.any_screen() else {
            let problem = self.status(&self.desk).problem;
            return Err(problem.unwrap_or_else(|| "no deck is connected".into()));
        };
        if !has_pictures(screen.info()) {
            return Err("the deck has no pictures".into());
        }
        let closed = closed.as_ref().unwrap_or_else(|| self.closed());
        screen.cover(Some(self.end(closed, screen.info())));
        self.note_use();
        self.desk.preview.until = Some(Instant::now() + PREVIEW);
        Ok(())
    }

    fn end_preview(&mut self) {
        self.desk.preview.until = None;
        if let Some(screen) = self.any_screen() {
            screen.cover(None);
        }
    }

    pub(super) fn do_what_is_due_for_preview(&mut self, now: Instant) {
        if self.desk.preview.until.is_some_and(|until| until <= now) {
            self.end_preview();
        }
    }

    /// True: it was for the preview, and does nothing else.
    pub(super) fn preview_input(&mut self, input: Input) -> bool {
        let now = Instant::now();
        let preview = &mut self.desk.preview;
        let is_on = preview.until.is_some();
        let is_for_it = match input {
            // Somebody may have held it since before the preview.
            Input::KeyUp { key } => return preview.keys.remove(&key),
            Input::DialUp { dial } => return preview.dials.remove(&dial),
            Input::KeyDown { key } if is_on => preview.keys.insert(key),
            Input::DialDown { dial } if is_on => preview.dials.insert(dial),
            // The release before never came.
            Input::KeyDown { key } => {
                preview.keys.remove(&key);
                false
            }
            Input::DialDown { dial } => {
                preview.dials.remove(&dial);
                false
            }
            Input::DialTurn { dial, .. } => {
                let is_quiet = preview.quiet_until.is_some_and(|until| now < until);
                is_quiet || preview.dials.contains(&dial)
            }
            Input::Tap { .. } | Input::Swipe { .. } => false,
        };
        if is_on {
            preview.quiet_until = Some(now + QUIET);
            self.note_use();
            self.end_preview();
        }
        is_on || is_for_it
    }

    fn end(&self, closed: &Closed, deck: &DeckInfo) -> End {
        let brightness = closed.brightness.unwrap_or(self.desk.state.brightness);
        match closed.shows {
            ClosedShows::Logo => End::Logo,
            ClosedShows::Black => End::Pictures(0, BTreeMap::new()),
            ClosedShows::Picture => match self.picture_over(closed, deck) {
                Ok(pictures) => End::Pictures(brightness, pictures),
                Err(problem) => {
                    eprintln!("usrdeckd: no picture for the end: {problem}");
                    End::Logo
                }
            },
            // In standby too, it is the page for normal use. A clock that stands still is no help.
            ClosedShows::Last => {
                let pictures = self.pictures_without_fall().into_iter();
                let pictures = pictures.map(|(part, picture)| (number(part), picture));
                End::Pictures(brightness, pictures.collect())
            }
        }
    }

    fn picture_over(
        &self,
        closed: &Closed,
        deck: &DeckInfo,
    ) -> Result<BTreeMap<Option<u8>, Arc<RgbaImage>>, String> {
        let name = closed.picture.as_ref().ok_or("none is chosen")?;
        let store = self.pictures.as_ref().ok_or("there is no store")?;
        let front = Front::new(deck);
        let whole = spread(&store.open(name)?, &front);
        let keys = front.keys.iter().zip(0..);
        let keys = keys.map(|(place, key)| (Some(key), *place));
        let parts = keys.chain(front.strip.map(|place| (None, place)));
        Ok(parts
            .map(|(part, place)| (part, Arc::new(part_of(&whole, place))))
            .collect())
    }
}

fn number(part: Part) -> Option<u8> {
    match part {
        Part::Key(key) => Some(key),
        Part::Strip => None,
    }
}
