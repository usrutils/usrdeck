// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What stays on the decks when the daemon ends.

use usrdeck_core::closed::{Closed, ClosedShows, Front};
use usrdeck_device::End;
use usrdeck_render::{part_of, spread};

use super::*;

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
            screen.end(daemon.end(screen.info()));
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

    fn end(&self, deck: &DeckInfo) -> End {
        let own = self.settings.decks.get(&self.desk.id);
        let own = own.and_then(|own| own.closed.as_ref());
        let closed = own.unwrap_or(&self.settings.closed);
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
                let pictures = self.desk.pictures.iter();
                let pictures = pictures.map(|(part, picture)| (number(*part), picture.clone()));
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
