// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Which profile and page is open, and saving.

use super::shows::Step;
use super::*;

impl Daemon {
    pub(super) fn profile(&self) -> Option<&Profile> {
        self.profile_of(&self.desk)
    }

    pub(super) fn page(&self) -> Option<&Page> {
        self.page_of(&self.desk)
    }

    pub(super) fn profile_of(&self, desk: &Desk) -> Option<&Profile> {
        self.store.get(&desk.state.profile)
    }

    pub(super) fn page_of(&self, desk: &Desk) -> Option<&Page> {
        let profile = self.profile_of(desk)?;
        let open = desk.state.pages.get(&profile.id);
        let page = profile.pages.iter().find(|page| Some(&page.id) == open);
        page.or(profile.pages.first())
    }

    /// Makes sure that the open profile exists.
    pub(super) fn settle(&mut self) {
        if self.profile().is_none()
            && !self.desk.is_for_standby()
            && let Some(first) = self.store.all().first()
        {
            self.desk.state.profile = first.id.clone();
            self.state_changed();
        }
    }

    pub(super) fn after_change(&mut self) {
        self.on_all(|daemon| {
            let profiles = daemon.store.all();
            let is_there = |id: &str| {
                let mut pages = profiles.iter().flat_map(|profile| profile.all_pages());
                pages.any(|page| page.show(id).is_some())
            };
            daemon.desk.state.slides.retain(|id, _| is_there(id));
            let before = daemon.desk.state.profile.clone();
            daemon.settle();
            if before != daemon.desk.state.profile {
                daemon.tell_status();
            }
        });
        self.arrange_all();
        // A profile for standby may be gone.
        self.draw_clocks(&ZonedDateTime::now());
        self.wait_for_mark();
        // A name may be new.
        self.show_tray();
    }

    pub(super) fn command(&mut self, command: Command) -> Result<(), String> {
        if let Some(result) = self.command_in_standby(&command) {
            return result;
        }
        match command {
            Command::Profile { id } => {
                let Some(profile) = self.store.get(&id) else {
                    return Err(format!("there is no profile {id}"));
                };
                if id != self.desk.state.profile {
                    self.mark_used(profile);
                }
                self.desk.state.profile = id;
            }
            Command::Page { id } => {
                let profile = self.profile().ok_or("no profile is open")?;
                if !profile.pages.iter().any(|page| page.id == id) {
                    return Err(format!("there is no page {id} in {}", profile.name));
                }
                self.desk
                    .state
                    .pages
                    .insert(self.desk.state.profile.clone(), id);
            }
            Command::NextSlide { show } => {
                return self.change_slides(show.as_deref(), &Step::Next);
            }
            Command::PreviousSlide { show } => {
                return self.change_slides(show.as_deref(), &Step::Previous);
            }
            Command::Slide { show, index } => {
                return self.change_slides(show.as_deref(), &Step::To(index as usize));
            }
            Command::ParentPage => {
                let parent = self.page().and_then(|page| page.parent.clone());
                if let Some(parent) = parent {
                    self.desk
                        .state
                        .pages
                        .insert(self.desk.state.profile.clone(), parent);
                }
            }
            Command::NextPage => self.turn_page(true),
            Command::PreviousPage => self.turn_page(false),
            Command::Brightness { value } => self.set_brightness(value),
            Command::ChangeBrightness { by } => {
                self.set_brightness(self.desk.state.brightness.saturating_add_signed(by));
            }
            Command::Routine { .. } => return Err("routines are not there yet".into()),
            // `command_in_standby` has done it.
            Command::Standby { .. } => return Ok(()),
        }
        self.state_changed();
        self.arrange();
        self.tell_status();
        Ok(())
    }

    /// From the last page to the first one, and back. In a folder, only the pages next to it.
    pub(super) fn turn_page(&mut self, is_forward: bool) {
        let (Some(profile), Some(page)) = (self.profile(), self.page()) else {
            return;
        };
        let pages: Vec<_> = profile.level(page).collect();
        let count = pages.len();
        let position = pages.iter().position(|other| other.id == page.id);
        let step = if is_forward { 1 } else { count - 1 };
        let next = (position.unwrap_or_default() + step) % count;
        let next = pages[next].id.clone();
        self.desk
            .state
            .pages
            .insert(self.desk.state.profile.clone(), next);
    }

    pub(super) fn set_brightness(&mut self, percent: u8) {
        self.desk.state.brightness = percent.min(100);
        self.send_brightness();
    }

    /// Pictures that no profile uses can be deleted some day, so somebody has to know which are used.
    pub(super) fn mark_used(&self, profile: &Profile) {
        if let Some(used) = &self.used {
            let _ = used.send(usrdeck_pictures::names_in(profile));
        }
    }

    pub(super) fn state_changed(&mut self) {
        let desk = &self.desk;
        if desk.is_for_standby() {
            // After a restart the deck is as before.
            return;
        }
        self.state.decks.insert(desk.id.clone(), desk.state.clone());
        self.is_state_unsaved = true;
        self.save_soon();
    }

    pub(super) fn save_soon(&mut self) {
        self.save_at.get_or_insert_with(|| Instant::now() + SAVE);
    }

    pub(super) fn save(&mut self) {
        self.save_at = None;
        for id in std::mem::take(&mut self.unsaved) {
            if let Err(error) = self.store.write_again(&id) {
                eprintln!("usrdeckd: {error}");
            }
            self.tell_profile(&id);
        }
        if std::mem::take(&mut self.is_state_unsaved) {
            self.state.save(&self.state_path);
        }
    }
}
