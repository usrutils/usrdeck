// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What programs on the socket are told.

use super::*;

impl Daemon {
    pub(super) fn status(&self) -> Status {
        Status {
            version: usrdeck_core::version::version(env!("CARGO_PKG_VERSION")),
            deck: self.deck.clone(),
            problem: self.problem.clone(),
            profile: self.state.profile.clone(),
            page: self.page().map(|page| page.id.clone()).unwrap_or_default(),
            brightness: self.state.brightness,
        }
    }

    pub(super) fn actions(&self) -> Vec<ActionInfo> {
        let lists = self
            .workers
            .iter()
            .filter_map(|worker| worker.actions.as_ref());
        lists.flatten().cloned().collect()
    }

    pub(super) fn is_watched(&self) -> bool {
        self.connections
            .values()
            .any(|connection| connection.is_subscribed)
    }

    pub(super) fn tell(&self, event: &Told) {
        if !self.is_watched() {
            return;
        }
        let message = Message::Event(event.clone());
        for connection in self.connections.values() {
            if connection.is_subscribed {
                connection.output.send(&message);
            }
        }
    }

    pub(super) fn tell_status(&self) {
        self.tell(&Told::Status(self.status()));
        self.show_tray();
    }

    /// The icon compares, so calling this too often is fine.
    pub(super) fn show_tray(&self) {
        let Some(tray) = &self.tray else { return };
        let view = self.settings.tray.then(|| {
            let profiles = self.store.all().into_iter();
            // Folders are reached through their page.
            let pages = self
                .profile()
                .into_iter()
                .flat_map(|profile| &profile.pages);
            let pages = pages.filter(|page| page.parent.is_none());
            View {
                status: self.status(),
                profiles: profiles
                    .map(|profile| (profile.id.clone(), profile.name.clone()))
                    .collect(),
                pages: pages
                    .map(|page| (page.id.clone(), page.name.clone()))
                    .collect(),
            }
        });
        tray.show(view);
    }

    pub(super) fn tell_actions(&self) {
        self.tell(&Told::Actions(self.actions()));
    }

    pub(super) fn tell_profile(&self, id: &str) {
        if let Some(profile) = self.store.get(id) {
            self.tell(&Told::Profile(profile.clone()));
        }
    }
}
