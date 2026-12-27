// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What providers send.

use super::*;

impl Daemon {
    pub(super) fn read_mail(&mut self) {
        let mail = self.mailbox.take();
        let mut are_actions_new = false;
        for (name, mut actions) in mail.actions {
            actions.retain(|action| provider_of(&action.id) == name);
            if !self.workers.iter().any(|worker| worker.name == name) {
                // A plugin that was started later.
                let new = self.plugins.take_providers();
                self.add_providers(new, true);
            }
            if let Some(worker) = self.workers.iter_mut().find(|worker| worker.name == name)
                && worker.actions.as_ref() != Some(&actions)
            {
                worker.actions = Some(actions);
                are_actions_new = true;
            }
        }
        if are_actions_new {
            self.tell_actions();
            self.arrange();
        }
        for ((name, id), settings) in mail.settings {
            self.settings_from(&name, &id, settings);
        }
        for ((name, id), drawing) in mail.drawings {
            if let Some(shown) = self.shown.get_mut(&id)
                && shown.is_told
                && provider_of(&shown.slot.item.action) == name
                && shown.drawing.as_ref() != Some(&drawing)
            {
                shown.drawing = Some(drawing);
                shown.is_outdated = true;
            }
        }
        for (name, message) in mail.others {
            match message {
                FromProvider::Done { item } => self.mark(&name, &item, false),
                FromProvider::Failed { item, message } => {
                    eprintln!("usrdeckd: {name}: {message}");
                    self.mark(&name, &item, true);
                    self.tell(&Told::Failed { item, message });
                }
                FromProvider::Command { command } => {
                    if let Err(error) = self.command(command) {
                        eprintln!("usrdeckd: {name}: {error}");
                    }
                }
                FromProvider::Log { message } => eprintln!("usrdeckd: {name}: {message}"),
                // The plugin host passes these on itself.
                FromProvider::Page { .. }
                // Nobody asks for these yet.
                | FromProvider::Options(_)
                | FromProvider::Call { .. }
                | FromProvider::Answer { .. }
                | FromProvider::Emit { .. }
                | FromProvider::Console(_) => {}
                FromProvider::Actions { .. }
                | FromProvider::Draw { .. }
                | FromProvider::Settings { .. } => {}
            }
        }
    }

    pub(super) fn settings_from(&mut self, provider: &str, id: &str, settings: Value) {
        let Some((profile, item)) = self.store.item_mut(id) else {
            return;
        };
        if provider_of(&item.action) != provider || item.settings == settings {
            return;
        }
        item.settings = settings.clone();
        self.unsaved.insert(profile.to_owned());
        self.save_soon();
        // It knows them already, so `arrange` should not see a difference.
        if let Some(shown) = self.shown.get_mut(id) {
            shown.slot.item.settings = settings;
        }
    }

    pub(super) fn mark(&mut self, provider: &str, id: &str, has_failed: bool) {
        if let Some(shown) = self.shown.get_mut(id)
            && provider_of(&shown.slot.item.action) == provider
        {
            shown.mark = Some((has_failed, Instant::now() + MARK));
            shown.is_outdated = true;
        }
    }
}
