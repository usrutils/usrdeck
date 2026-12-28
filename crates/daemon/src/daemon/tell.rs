// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What programs on the socket are told.

use super::*;

impl Daemon {
    pub(super) fn status(&self, desk: &Desk) -> Status {
        let problem = self.blocked.first().filter(|_| desk.deck.is_none());
        Status {
            version: usrdeck_core::version::version(env!("CARGO_PKG_VERSION")),
            deck: desk.deck.clone(),
            layout: Some(desk.deck.as_ref().unwrap_or(&self.layout).clone()),
            problem: problem.map(|blocked| blocked.problem.clone()),
            profile: desk.state.profile.clone(),
            page: self.page_id(desk),
            brightness: desk.state.brightness,
            standby: self.is_in_standby(desk),
        }
    }

    fn page_id(&self, desk: &Desk) -> String {
        let page = self.page_of(desk);
        page.map(|page| page.id.clone()).unwrap_or_default()
    }

    /// All decks, and those that cannot be used.
    pub(super) fn decks(&self, chosen: usize) -> Vec<DeckStatus> {
        let used = self.in_order().into_iter().filter_map(|desk| {
            Some(DeckStatus {
                deck: desk.deck.clone()?,
                problem: None,
                is_chosen: desk.number == chosen,
                profile: desk.state.profile.clone(),
                page: self.page_id(desk),
            })
        });
        let blocked = self.blocked.iter().filter_map(|blocked| {
            Some(DeckStatus {
                deck: blocked.deck.clone()?,
                problem: Some(blocked.problem.clone()),
                is_chosen: false,
                profile: String::new(),
                page: String::new(),
            })
        });
        used.chain(blocked).collect()
    }

    /// Everything about the deck, or null.
    pub(super) fn details(&self) -> Option<DeckDetails> {
        let screen = self.any_screen()?;
        Some(DeckDetails {
            deck: screen.info().clone(),
            facts: screen.facts().clone(),
            traffic: screen.traffic(),
            limit: self.rate(),
            is_slowed: self.busy.is_slow(),
            processor: self.busy.percent(),
        })
    }

    pub(super) fn actions(&self) -> Vec<ActionInfo> {
        let lists = self
            .workers
            .iter()
            .filter_map(|worker| worker.actions.as_ref());
        lists.flatten().cloned().collect()
    }

    /// The outputs of those who want to know about a deck.
    pub(super) fn watchers(&self, desk: usize) -> impl Iterator<Item = &Output> {
        let connections = self.connections.iter();
        let own = connections.filter(move |(number, connection)| {
            connection.is_subscribed && self.desk_of(**number) == desk
        });
        own.map(|(_, connection)| &connection.output)
    }

    pub(super) fn is_watched(&self, desk: usize) -> bool {
        self.watchers(desk).next().is_some()
    }

    /// Something that is not only about one deck.
    pub(super) fn tell(&self, event: &Told) {
        self.api.overhear(None, event);
        let connections = self.connections.values();
        for connection in connections.filter(|connection| connection.is_subscribed) {
            connection.output.send(&Message::Event(event.clone()));
        }
    }

    /// To those who want to know about the current deck.
    pub(super) fn tell_here(&self, event: &Told) {
        if self.desk.is_for_standby() {
            return;
        }
        self.api.overhear(Some(self.desk.number), event);
        for output in self.watchers(self.desk.number) {
            output.send(&Message::Event(event.clone()));
        }
    }

    pub(super) fn tell_status(&mut self) {
        self.tell_here(&Told::Status(self.status(&self.desk)));
        self.tell_decks();
        self.show_tray();
    }

    /// Only those who do not know it yet.
    pub(super) fn tell_decks(&mut self) {
        let numbers: Vec<u64> = self.connections.keys().copied().collect();
        for number in numbers {
            let decks = self.decks(self.desk_of(number));
            if let Some(connection) = self.connections.get_mut(&number)
                && connection.is_subscribed
                && connection.decks.as_ref() != Some(&decks)
            {
                connection.decks = Some(decks.clone());
                let message = Message::Event(Told::Decks(decks));
                connection.output.send(&message);
            }
        }
    }

    /// Everything that the current deck shows.
    pub(super) fn tell_everything(&self, output: &Output) {
        let deck = self.layout_deck();
        let keys = (0..deck.keys()).map(Part::Key);
        for part in keys.chain(deck.strip.map(|_| Part::Strip)) {
            let picture = self.desk.pictures.get(&part).cloned();
            let picture = picture.unwrap_or_else(|| Arc::new(blank(size(part, &deck))));
            if let Some(line) = line(part, &picture) {
                output.send_picture(part, line);
            }
        }
        self.tell_slides(output);
        for state in self.block_states() {
            output.send(&Message::Event(Told::Block(state)));
        }
        let item = self.item_of_panel();
        output.send(&Message::Event(Told::Panel { item }));
    }

    /// The icon compares, so calling this too often is fine.
    pub(super) fn show_tray(&self) {
        let Some(tray) = &self.tray else { return };
        let view = self.settings.tray.then(|| {
            let desk = self.first();
            let profiles = self.store.all().into_iter();
            // Folders are reached through their page.
            let pages = self
                .profile_of(desk)
                .into_iter()
                .flat_map(|profile| &profile.pages);
            let pages = pages.filter(|page| page.parent.is_none());
            View {
                status: self.status(desk),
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
