// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Which items are on the deck. Their providers hear about every change.

use super::code::pass_of;
use super::*;

impl Daemon {
    /// Compares the open page with what is shown, and tells the providers about the differences.
    pub(super) fn arrange(&mut self) {
        let deck = self.layout_deck();
        let is_visible = self.is_visible();
        let open = self.profile().zip(self.page());
        let open = open.map(|(profile, page)| {
            let pinned = profile.pinned.clone();
            (page.with_pinned(&pinned, deck.grid()), pinned)
        });
        let (base, pinned) = open.unwrap_or_default();
        self.drop_old_layer(&base.id);
        let is_other_page = base.id != self.desk.base.id;
        if is_other_page && self.desk.menu.take().is_some() {
            self.desk.is_strip_outdated = true;
        }
        self.check_panel(is_other_page, &deck);
        self.arrange_blocks(base.blocks.clone());
        let blocks = &self.desk.blocks;
        self.desk.base = base.with_blocks(&pinned, deck.grid(), |block| blocks.index(block));
        self.arrange_shows(&deck);
        self.desk.now = self
            .desk
            .base
            .with_slides(|show| self.desk.shows.index(&show.id));
        self.desk.layer.lie_over(&mut self.desk.now);
        let spaces = self.desk.base.shows.iter().map(|show| show.keys.as_slice());
        self.desk.spread = Spread::new(&self.desk.now.keys, spaces, deck.grid());
        let slots = if is_visible {
            layout::of(&self.desk.now, &self.desk.spread, &deck)
        } else {
            Vec::new()
        };
        let mut new: BTreeMap<String, Slot> = slots
            .into_iter()
            .map(|slot| (slot.item.id.clone(), slot))
            .collect();

        let mut passes: BTreeMap<String, Pass> = new
            .iter()
            .filter_map(|(id, slot)| {
                let info = self.info(&slot.item.action)?;
                let settings = &slot.item.settings;
                let pass = pass_of(id, settings, &info.fields, &self.grants)?;
                Some((id.clone(), pass))
            })
            .collect();

        let gone: Vec<String> = self
            .desk
            .shown
            .iter()
            .filter(|(id, shown)| !new.get(*id).is_some_and(|slot| slot.is_like(&shown.slot)))
            .map(|(id, _)| id.clone())
            .collect();
        let moved: Vec<String> = self
            .desk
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
        let mut hidden = gone.clone();
        for id in gone {
            self.release_item(&id);
            if let Some(shown) = self.desk.shown.remove(&id) {
                self.hide(&shown);
                self.let_go_of(&id);
                self.clear(&shown.slot);
            }
        }
        for (id, shown) in &mut self.desk.shown {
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
            let pass = passes.remove(id);
            if pass != shown.pass {
                // Other code, or it may do something else now. The old page has to go first.
                shown.pass = pass;
                if std::mem::take(&mut shown.is_told) {
                    hidden.push(id.clone());
                    let name = provider_of(&old.item.action);
                    let message = ToProvider::Hide { item: id.clone() };
                    if let Some(worker) = self.workers.iter_mut().find(|one| one.name == name) {
                        worker.send(named(self.desk.number, message));
                    }
                }
                (shown.drawing, shown.wait, shown.mark) = (None, None, None);
                shown.is_outdated = true;
            }
            if old.item.settings != slot.item.settings && shown.is_told {
                let name = provider_of(&slot.item.action);
                if let Some(worker) = self.workers.iter_mut().find(|worker| worker.name == name) {
                    let message = ToProvider::Settings {
                        item: id.clone(),
                        settings: slot.item.settings.clone(),
                    };
                    worker.send(named(self.desk.number, message));
                }
            }
            match old.spot {
                Spot::Key(_) if old.spot != slot.spot => {
                    self.desk.dirty_keys.extend(old.keys());
                }
                Spot::Strip(_) | Spot::Behind if old.spot != slot.spot => {
                    self.desk.is_strip_outdated = true
                }
                _ => {}
            }
        }
        for (id, slot) in new {
            let name = provider_of(&slot.item.action);
            let mut workers = self.workers.iter();
            let is_starting = workers.any(|worker| worker.name == name && !worker.is_ready());
            let shown = Shown {
                slot,
                is_told: false,
                pass: passes.remove(&id),
                drawing: None,
                wait: is_starting.then(|| Instant::now() + FIRST_DRAWING),
                mark: None,
                picture: None,
                is_clear: false,
                is_outdated: true,
            };
            self.desk.shown.insert(id, shown);
        }

        for (id, shown) in &mut self.desk.shown {
            let item = &shown.slot.item;
            let name = provider_of(&item.action);
            let worker = self
                .workers
                .iter_mut()
                .find(|worker| worker.name == name && worker.offers(&item.action));
            let is_allowed = shown
                .pass
                .as_ref()
                .is_none_or(|pass| pass.granted.is_some());
            let worker = worker.filter(|worker| is_allowed && worker.is_ready());
            match worker {
                Some(worker) if !shown.is_told => {
                    shown.is_told = true;
                    shown.is_outdated = true;
                    shown.wait = Some(Instant::now() + FIRST_DRAWING);
                    if let Some(pass) = &shown.pass {
                        let message = ToProvider::Granted {
                            item: Some(id.clone()),
                            hash: pass.hash.clone(),
                            permissions: pass.granted.clone().unwrap_or_default(),
                        };
                        worker.send(named(self.desk.number, message));
                    }
                    let message = ToProvider::Show {
                        item: id.clone(),
                        action: item.action.clone(),
                        settings: item.settings.clone(),
                        place: shown.slot.place(),
                        position: shown.slot.position(&deck),
                        width: shown.slot.width,
                        height: shown.slot.height,
                        look: item.look.clone(),
                    };
                    worker.send(named(self.desk.number, message));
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
        let shown = self.desk.shown.iter();
        let changed = shown.filter(|(_, shown)| shown.is_clear != is_clear(shown));
        let changed: Vec<String> = changed.map(|(id, _)| id.clone()).collect();
        for id in changed {
            if let Some(shown) = self.desk.shown.get_mut(&id) {
                shown.is_clear = !shown.is_clear;
                shown.is_outdated = true;
            }
        }
        self.draw_menu();
        self.arrange_hints(&deck);
        self.check_flash();
        self.say_who_is_away();
        self.drop_panel_of(&hidden);
    }

    /// After hiding: an item that comes back with its page is not away.
    fn say_who_is_away(&mut self) {
        let mut away = Vec::new();
        let told = self.desk.shown.iter().filter(|(_, shown)| shown.is_told);
        for (id, shown) in told {
            let provider = provider_of(&shown.slot.item.action).to_owned();
            if self.desk.known.get(id) != Some(&provider)
                && let Some(old) = self.desk.known.insert(id.clone(), provider)
            {
                away.push((id.clone(), old, true));
            }
        }
        let (store, shown, open) = (&self.store, &self.desk.shown, &self.desk.state.profile);
        self.desk.known.retain(|id, provider| {
            if shown.contains_key(id) {
                return true;
            }
            let found = store.item(id);
            let found = found.filter(|(_, item)| provider_of(&item.action) == provider);
            let is_here = found.is_some_and(|(profile, _)| profile.id == *open);
            if !is_here {
                away.push((id.clone(), provider.clone(), found.is_none()));
            }
            is_here
        });
        for (item, provider, is_deleted) in away {
            self.send_to(&provider, ToProvider::Away { item, is_deleted });
        }
    }

    /// With nobody to see it, the actions can rest.
    pub(super) fn is_visible(&self) -> bool {
        (self.desk.deck.is_some() && !self.is_resting()) || self.is_watched(self.desk.number)
    }

    pub(super) fn release_item(&mut self, item: &str) {
        let is_same = |held: &Held| held.items.iter().any(|held| held == item);
        for key in keys_of(&self.desk.keys, is_same) {
            // Still down, but nobody waits for the release.
            if let Some(held) = self.desk.keys.get_mut(&key) {
                held.items.retain(|held| held != item);
                let message = held.key_up(item);
                self.send(item, message);
            }
        }
        for dial in keys_of(&self.desk.dials, is_same) {
            let message = ToProvider::DialUp {
                item: item.into(),
                dial,
            };
            self.send(item, message);
            if let Some(held) = self.desk.dials.get_mut(&dial) {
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
        let message = ToProvider::Hide {
            item: item.id.clone(),
        };
        self.send_to(name, message);
    }

    pub(super) fn clear(&mut self, slot: &Slot) {
        match slot.spot {
            Spot::Key(_) => self.desk.dirty_keys.extend(slot.keys()),
            Spot::Strip(_) | Spot::Behind => self.desk.is_strip_outdated = true,
            Spot::Dial(_) | Spot::Extra(_) => {}
        }
    }
}
