// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Which profile and page is open, and saving.

use super::shows::Step;
use super::*;

impl Daemon {
    pub(super) fn profile(&self) -> Option<&Profile> {
        self.store.get(&self.state.profile)
    }

    pub(super) fn page(&self) -> Option<&Page> {
        let profile = self.profile()?;
        let open = self.state.pages.get(&profile.id);
        let page = profile.pages.iter().find(|page| Some(&page.id) == open);
        page.or(profile.pages.first())
    }

    /// Makes sure that the open profile exists.
    pub(super) fn settle(&mut self) {
        if self.profile().is_none()
            && let Some(first) = self.store.all().first()
        {
            self.state.profile = first.id.clone();
            self.state_changed();
        }
    }

    pub(super) fn after_change(&mut self) {
        let before = self.state.profile.clone();
        self.settle();
        self.arrange();
        if before == self.state.profile {
            // A name may be new.
            self.show_tray();
        } else {
            self.tell_status();
        }
    }

    pub(super) fn command(&mut self, command: Command) -> Result<(), String> {
        match command {
            Command::Profile { id } => {
                if self.store.get(&id).is_none() {
                    return Err(format!("there is no profile {id}"));
                }
                self.state.profile = id;
            }
            Command::Page { id } => {
                let profile = self.profile().ok_or("no profile is open")?;
                if !profile.pages.iter().any(|page| page.id == id) {
                    return Err(format!("there is no page {id} in {}", profile.name));
                }
                self.state.pages.insert(self.state.profile.clone(), id);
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
                    self.state.pages.insert(self.state.profile.clone(), parent);
                }
            }
            Command::NextPage => self.turn_page(true),
            Command::PreviousPage => self.turn_page(false),
            Command::Brightness { value } => self.set_brightness(value),
            Command::ChangeBrightness { by } => {
                self.set_brightness(self.state.brightness.saturating_add_signed(by));
            }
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
        self.state.pages.insert(self.state.profile.clone(), next);
    }

    pub(super) fn set_brightness(&mut self, percent: u8) {
        self.state.brightness = percent.min(100);
        self.screen.set_brightness(self.state.brightness);
    }

    pub(super) fn state_changed(&mut self) {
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
