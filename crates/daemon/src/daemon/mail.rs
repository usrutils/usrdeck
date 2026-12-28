// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What providers send.

use usrdeck_core::provider::PanelChange;

use super::*;

impl Daemon {
    pub(super) fn read_mail(&mut self) {
        let mail = self.mailbox.take();
        let mut are_actions_new = false;
        let mut started = Vec::new();
        for (name, mut actions) in mail.actions {
            actions.retain(|action| provider_of(&action.id) == name);
            if !self.workers.iter().any(|worker| worker.name == name) {
                // A plugin that was started later.
                self.add_plugins();
            }
            if let Some(worker) = self.workers.iter_mut().find(|worker| worker.name == name)
                && worker.actions.as_ref() != Some(&actions)
            {
                if worker.actions.is_none() {
                    started.push(name);
                }
                worker.actions = Some(actions);
                are_actions_new = true;
            }
        }
        for name in started {
            self.tell_grant(&name);
        }
        if are_actions_new {
            self.tell_actions();
            self.arrange_all();
        }
        for ((name, id), settings) in mail.settings {
            self.settings_from(&name, &id, settings);
        }
        for ((name, id), drawing) in mail.drawings {
            let Some(id) = self.turn_to_item(&id) else {
                continue;
            };
            if let Some(shown) = self.desk.shown.get_mut(&id)
                && shown.is_told
                && provider_of(&shown.slot.item.action) == name
                && shown.drawing.as_ref() != Some(&drawing)
            {
                shown.drawing = Some(drawing);
                shown.is_outdated = true;
            }
        }
        let mut are_plugins_new = false;
        for (name, message) in mail.others {
            match message {
                FromProvider::Done { item } => self.mark(&name, &item, false),
                FromProvider::Failed { item, message } => {
                    eprintln!("usrdeckd: {name}: {message}");
                    self.mark(&name, &item, true);
                    self.action_of_routine_failed(&item, &message);
                    let item = self.split(&item).0;
                    self.tell(&Told::Failed { item, message });
                }
                FromProvider::Command { command } => {
                    // It does not say which deck it means, so it is the one that was used last.
                    let worker = self.workers.iter().find(|worker| worker.name == name);
                    let desk = worker.map(|worker| worker.desk);
                    if !desk.is_some_and(|desk| self.turn_to_or_awake(desk)) {
                        self.turn_to(self.first().number);
                    }
                    if let Err(error) = self.command(command) {
                        eprintln!("usrdeckd: {name}: {error}");
                    }
                }
                FromProvider::Panel { item, change } => self.panel_from(&name, &item, change),
                FromProvider::Flash { item, is_on, color } => {
                    self.flash_from(&name, &item, is_on, color.as_deref());
                }
                FromProvider::Wake { item, seconds } => self.wake_from(&name, &item, seconds),
                // Only one that comes with usrdeck may let something fall over the deck.
                FromProvider::Sky { half, weather } => {
                    if self.is_bundled(&name) {
                        self.sky_from(&name, half, weather);
                    }
                }
                FromProvider::Log { message } => eprintln!("usrdeckd: {name}: {message}"),
                // The plugin host passes these on itself.
                FromProvider::Page { .. } | FromProvider::Busy { .. } => {}
                FromProvider::Listed => are_plugins_new = true,
                FromProvider::Options(options) => self.options_from(&name, options),
                FromProvider::Call { id, item, call } => self.page_calls(&name, id, item, call),
                FromProvider::Answer { id, result } => self.plugin_answers(&name, id, result),
                FromProvider::Found { id, found } => self.has_found(&name, id, found),
                FromProvider::Emit { name: event, with } => {
                    self.plugin_emits(&name, &event, &with);
                }
                FromProvider::Console(mut line) => {
                    line.item = self.split(&line.item).0;
                    self.tell(&Told::Console(line));
                }
                FromProvider::Conditions { mut conditions } => {
                    conditions.retain(|condition| provider_of(&condition.id) == name);
                    let mut workers = self.workers.iter_mut();
                    if let Some(worker) = workers.find(|worker| worker.name == name) {
                        worker.conditions = Some(conditions);
                        self.are_watches_outdated = true;
                        self.tell_conditions();
                    }
                }
                FromProvider::Ended { id, run, error } => {
                    if name == WEB {
                        self.script_ended(&id, run, error.as_deref());
                    }
                }
                FromProvider::Actions { .. }
                | FromProvider::Draw { .. }
                | FromProvider::State { .. }
                | FromProvider::Settings { .. } => {}
            }
        }
        if are_plugins_new {
            self.tell_soundboards();
            self.tell_plugins();
        }
        for ((name, id), (value, message)) in mail.states {
            self.state_from(&name, &id, value, message);
        }
        // Last, because one may have been opened just now.
        for ((name, item), drawing) in mail.panels {
            self.panel_from(&name, &item, PanelChange::Draw { drawing });
        }
        for ((name, item), keys) in mail.panel_keys {
            self.panel_from(&name, &item, PanelChange::Keys { keys });
        }
    }

    pub(super) fn settings_from(&mut self, provider: &str, name: &str, settings: Value) {
        if self.settings_in_layer(provider, name, &settings) {
            return;
        }
        let (id, source) = self.split(name);
        let action = self.store.item(&id).map(|(_, item)| item.action.clone());
        let info = action.and_then(|action| self.info(&action));
        let has_code = info.is_some_and(usrdeck_core::grant::is_code);
        let Some((profile, item)) = self.store.item_mut(&id) else {
            return;
        };
        if provider_of(&item.action) != provider {
            return;
        }
        let settings = if has_code {
            code::only_data(&item.settings, settings)
        } else {
            Some(settings)
        };
        let Some(settings) = settings.filter(|settings| *settings != item.settings) else {
            return;
        };
        item.settings = settings.clone();
        self.unsaved.insert(profile.to_owned());
        self.save_soon();
        self.on_all(|daemon| {
            // `arrange` should not see a difference.
            let Some(shown) = daemon.desk.shown.get_mut(&id) else {
                return;
            };
            shown.slot.item.settings = settings.clone();
            // The same item on another deck does not know them yet.
            if shown.is_told && daemon.desk.number != source {
                let message = ToProvider::Settings {
                    item: id.clone(),
                    settings: settings.clone(),
                };
                daemon.send_to(provider, message);
            }
        });
    }

    pub(super) fn mark(&mut self, provider: &str, name: &str, has_failed: bool) {
        if let Some(id) = self.turn_to_item(name)
            && let Some(shown) = self.desk.shown.get_mut(&id)
            && provider_of(&shown.slot.item.action) == provider
        {
            shown.mark = Some((has_failed, Instant::now() + MARK));
            shown.is_outdated = true;
        }
    }
}
