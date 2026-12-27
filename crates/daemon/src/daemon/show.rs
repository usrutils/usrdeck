// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Which items are on the deck. Their providers hear about every change.

use super::*;

impl Daemon {
    /// Compares the open page with what is shown, and tells the providers about the differences.
    pub(super) fn arrange(&mut self) {
        let deck = self.layout_deck();
        let is_visible = self.is_visible();
        let plugin_deck = is_visible.then(|| deck.clone());
        if self.plugin_deck != plugin_deck {
            self.plugins.set_deck(plugin_deck.clone());
            self.plugin_deck = plugin_deck;
        }
        let base = self.profile().zip(self.page());
        let base = base.map(|(profile, page)| page.with_pinned(&profile.pinned));
        let base = base.unwrap_or_default();
        if base.id != self.base.id && self.menu.take().is_some() {
            self.is_strip_outdated = true;
        }
        self.base = base;
        self.arrange_shows(&deck);
        self.now = self.base.with_slides(|show| self.shows.index(&show.id));
        let slots = if is_visible {
            layout::of(&self.now, &deck)
        } else {
            Vec::new()
        };
        let mut new: BTreeMap<String, Slot> = slots
            .into_iter()
            .map(|slot| (slot.item.id.clone(), slot))
            .collect();

        let gone: Vec<String> = self
            .shown
            .iter()
            .filter(|(id, shown)| !new.get(*id).is_some_and(|slot| slot.is_like(&shown.slot)))
            .map(|(id, _)| id.clone())
            .collect();
        let moved: Vec<String> = self
            .shown
            .iter()
            .filter(|(id, shown)| {
                new.get(*id)
                    .is_some_and(|slot| slot.spot != shown.slot.spot)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in moved {
            self.release_item(&id);
        }
        for id in gone {
            self.release_item(&id);
            if let Some(shown) = self.shown.remove(&id) {
                self.hide(&shown);
                self.clear(shown.slot.spot);
            }
        }
        for (id, shown) in &mut self.shown {
            let Some(slot) = new.remove(id) else { continue };
            let old = std::mem::replace(&mut shown.slot, slot);
            let slot = &shown.slot;
            if old.item.look != slot.item.look || old.spot != slot.spot {
                shown.is_outdated = true;
            }
            let look = |slot: &Slot| (slot.item.look.title.clone(), slot.item.look.icon.clone());
            if old.position(&deck) != slot.position(&deck) || look(&old) != look(slot) {
                // Makes it appear again below, with its new settings.
                shown.is_told = false;
            }
            if old.item.settings != slot.item.settings && shown.is_told {
                let name = provider_of(&slot.item.action);
                if let Some(worker) = self.workers.iter_mut().find(|worker| worker.name == name) {
                    worker.send(ToProvider::Settings {
                        item: id.clone(),
                        settings: slot.item.settings.clone(),
                    });
                }
            }
            match old.spot {
                Spot::Key(key) if old.spot != slot.spot => {
                    self.dirty_keys.insert(key);
                }
                Spot::Strip(_) | Spot::Behind if old.spot != slot.spot => {
                    self.is_strip_outdated = true
                }
                _ => {}
            }
        }
        for (id, slot) in new {
            let shown = Shown {
                slot,
                is_told: false,
                drawing: None,
                wait: None,
                mark: None,
                picture: None,
                is_clear: false,
                is_outdated: true,
            };
            self.shown.insert(id, shown);
        }

        for (id, shown) in &mut self.shown {
            let item = &shown.slot.item;
            let name = provider_of(&item.action);
            let worker = self
                .workers
                .iter_mut()
                .find(|worker| worker.name == name && worker.offers(&item.action));
            match worker {
                Some(worker) if !shown.is_told => {
                    shown.is_told = true;
                    shown.is_outdated = true;
                    shown.wait = Some(Instant::now() + FIRST_DRAWING);
                    worker.send(ToProvider::Show {
                        item: id.clone(),
                        action: item.action.clone(),
                        settings: item.settings.clone(),
                        place: shown.slot.place(),
                        position: shown.slot.position(&deck),
                        width: shown.slot.width,
                        height: shown.slot.height,
                        look: item.look.clone(),
                    });
                }
                None if shown.is_told => {
                    shown.is_told = false;
                    shown.is_outdated = true;
                    (shown.drawing, shown.wait, shown.mark) = (None, None, None);
                }
                _ => {}
            }
        }

        let is_clear = |shown: &Shown| {
            shown.slot.item.look.background.is_none() && self.has_ground(&shown.slot)
        };
        let shown = self.shown.iter();
        let changed = shown.filter(|(_, shown)| shown.is_clear != is_clear(shown));
        let changed: Vec<String> = changed.map(|(id, _)| id.clone()).collect();
        for id in changed {
            if let Some(shown) = self.shown.get_mut(&id) {
                shown.is_clear = !shown.is_clear;
                shown.is_outdated = true;
            }
        }
        self.draw_menu();
    }

    /// With nobody to see it, the actions can rest.
    pub(super) fn is_visible(&self) -> bool {
        self.deck.is_some() || self.is_watched()
    }

    pub(super) fn release_item(&mut self, item: &str) {
        let is_same = |held: &Held| held.items.iter().any(|held| held == item);
        for key in keys_of(&self.keys, is_same) {
            self.send(item, ToProvider::KeyUp { item: item.into() });
            // Still down, but nobody waits for the release.
            if let Some(held) = self.keys.get_mut(&key) {
                held.items.retain(|held| held != item);
            }
        }
        for dial in keys_of(&self.dials, is_same) {
            let message = ToProvider::DialUp {
                item: item.into(),
                dial,
            };
            self.send(item, message);
            if let Some(held) = self.dials.get_mut(&dial) {
                held.items.retain(|held| held != item);
            }
        }
    }

    pub(super) fn hide(&mut self, shown: &Shown) {
        if !shown.is_told {
            return;
        }
        let item = &shown.slot.item;
        let name = provider_of(&item.action);
        if let Some(worker) = self.workers.iter_mut().find(|worker| worker.name == name) {
            worker.send(ToProvider::Hide {
                item: item.id.clone(),
            });
        }
    }

    pub(super) fn clear(&mut self, spot: Spot) {
        match spot {
            Spot::Key(key) => {
                self.dirty_keys.insert(key);
            }
            Spot::Strip(_) | Spot::Behind => self.is_strip_outdated = true,
            Spot::Dial(_) | Spot::Extra(_) => {}
        }
    }
}
