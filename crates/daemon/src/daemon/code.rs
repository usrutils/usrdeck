// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Items and plugins that bring code of their own, and what the user allowed them.
//!
//! Only programs on the socket get here. Nothing that a provider sends can change a grant.

use usrdeck_core::action::{Field, FieldKind};
use usrdeck_core::grant::{CodeState, DATA, Permission, SubjectKind, hash_item, is_code, wants_of};
use usrdeck_core::model::Item;

use super::*;

/// What a page may keep for itself.
const MOST_DATA: usize = 256 * 1024;

/// Which code is in an item, and what the user said about it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Pass {
    pub(super) hash: String,
    /// None: it does not run.
    pub(super) granted: Option<Vec<Permission>>,
}

/// Nothing that somebody else could have written: it is empty, or the example that comes with the
/// action.
fn is_blank(field: &Field, settings: &Value) -> bool {
    match settings.get(&field.key) {
        None | Some(Value::Null) => true,
        Some(Value::String(text)) if text.trim().is_empty() => true,
        Some(value) => *value == field.default,
    }
}

/// None: the item has no code.
pub(super) fn pass_of(item: &Item, info: &ActionInfo, grants: &Grants) -> Option<Pass> {
    if !is_code(info) {
        return None;
    }
    let hash = hash_item(&item.id, &item.settings);
    let granted = grants.get(SubjectKind::Item, &item.id, &hash);
    let mut code = info
        .fields
        .iter()
        .filter(|field| matches!(field.kind, FieldKind::Code { .. }));
    // Without any code there is nothing to ask about. It runs, but gets nothing.
    let is_empty = code.all(|field| is_blank(field, &item.settings));
    let granted = granted.or_else(|| is_empty.then(Vec::new));
    Some(Pass { hash, granted })
}

/// Of the settings that a page sent, only its data counts. Its code stays what the user saw.
pub(super) fn only_data(old: &Value, new: Value) -> Option<Value> {
    let data = match new {
        Value::Object(mut new) => new.remove(DATA),
        _ => return None,
    };
    let is_long = |data: &Value| data.to_string().len() > MOST_DATA;
    if data.as_ref().is_some_and(is_long) {
        return None;
    }
    with_data(old.clone(), data)
}

fn with_data(mut settings: Value, data: Option<Value>) -> Option<Value> {
    if settings.is_null() {
        settings = Value::Object(serde_json::Map::new());
    }
    let map = settings.as_object_mut()?;
    match data {
        Some(data) => map.insert(DATA.into(), data),
        None => map.remove(DATA),
    };
    Some(settings)
}

impl Daemon {
    /// None: no running provider has it.
    pub(super) fn info(&self, action: &str) -> Option<&ActionInfo> {
        let lists = self
            .workers
            .iter()
            .filter_map(|worker| worker.actions.as_ref());
        lists.flatten().find(|info| info.id == action)
    }

    fn item_state(&self, item: &Item, profile: &str) -> Option<CodeState> {
        let info = self.info(&item.action)?;
        let pass = pass_of(item, info, &self.grants)?;
        let title = item.look.title.as_ref();
        let title = title.filter(|title| !title.trim().is_empty());
        Some(CodeState {
            subject: item.id.clone(),
            kind: SubjectKind::Item,
            name: title.unwrap_or(&info.name).clone(),
            profile: Some(profile.into()),
            hash: pass.hash,
            wants: wants_of(&item.settings),
            granted: pass.granted,
        })
    }

    pub(super) fn code(&self) -> Vec<CodeState> {
        let mut all = Vec::new();
        for profile in self.store.all() {
            let items = profile.all_pages().flat_map(|page| page.items());
            for item in items.flat_map(Item::with_extras) {
                all.extend(self.item_state(item, &profile.id));
            }
        }
        for info in self.plugin_list() {
            if info.wants.is_empty() {
                continue;
            }
            all.push(CodeState {
                subject: info.id,
                kind: SubjectKind::Plugin,
                name: info.name,
                profile: None,
                hash: info.hash,
                wants: info.wants,
                granted: info.granted,
            });
        }
        all
    }

    /// The plugins with what the user allowed them.
    pub(super) fn plugin_list(&self) -> Vec<PluginInfo> {
        let mut list = self.list_bundled();
        list.extend(self.plugins.list());
        for info in &mut list {
            // Whatever the host says, only the file of the grants counts.
            info.granted = self.grants.get(SubjectKind::Plugin, &info.id, &info.hash);
        }
        list
    }

    /// The user allowed something. The hash is computed here again, from what is saved now.
    pub(super) fn grant(
        &mut self,
        kind: SubjectKind,
        subject: &str,
        hash: &str,
        permissions: Vec<Permission>,
    ) -> Result<(), String> {
        let mut own = self.code();
        own.retain(|state| state.kind == kind && state.subject == subject);
        if own.is_empty() {
            return Err(format!("{subject} is not there, or has no code to allow"));
        }
        let state = own
            .iter()
            .find(|state| !hash.is_empty() && state.hash == hash)
            .ok_or("the code has changed since it was looked at")?;
        let mut others = permissions.iter();
        if let Some(other) = others.find(|one| !state.wants.contains(one)) {
            return Err(format!("{} does not ask for {other}", state.name));
        }
        self.grants.set(kind, subject, hash, permissions)?;
        self.grants_changed(kind, subject);
        Ok(())
    }

    pub(super) fn revoke(&mut self, kind: SubjectKind, subject: &str) -> Result<(), String> {
        let result = self.grants.remove(kind, subject);
        self.grants_changed(kind, subject);
        result
    }

    fn grants_changed(&mut self, kind: SubjectKind, subject: &str) {
        if kind == SubjectKind::Plugin {
            self.tell_grant(subject);
        }
        self.arrange_all();
    }

    /// Tells a plugin that wants something what it got.
    pub(super) fn tell_grant(&mut self, plugin: &str) {
        let mut list = self.plugin_list().into_iter();
        let info = list.find(|info| info.id == plugin && !info.wants.is_empty());
        let Some(info) = info else { return };
        let message = ToProvider::Granted {
            item: None,
            hash: info.hash,
            permissions: info.granted.unwrap_or_default(),
        };
        self.send_to(plugin, message);
    }

    /// The user typed this. What was allowed stays allowed, new wishes do not come with it.
    pub(super) fn save_code(&mut self, id: &str, mut settings: Value) -> Result<CodeState, String> {
        let missing = || format!("there is no item {id}");
        let (_, item) = self.store.item(id).ok_or_else(missing)?;
        let no_code = || format!("{} has no code, or is not running", item.action);
        let info = self.info(&item.action).ok_or_else(no_code)?;
        let old = pass_of(item, info, &self.grants).ok_or_else(no_code)?;
        if !settings.is_object() {
            return Err("the settings have to be an object".into());
        }
        if settings.get(DATA).is_none() {
            let data = item.settings.get(DATA).cloned();
            settings = with_data(settings, data).unwrap_or_default();
        }
        let hash = hash_item(id, &settings);
        if let Some(granted) = old.granted.filter(|_| old.hash != hash) {
            let wants = wants_of(&settings);
            let kept = granted.into_iter().filter(|one| wants.contains(one));
            self.grants.set(SubjectKind::Item, id, &hash, kept)?;
        }
        let (profile, item) = self.store.item_mut(id).ok_or_else(missing)?;
        item.settings = settings;
        let profile = profile.to_owned();
        self.unsaved.insert(profile.clone());
        self.save_soon();
        self.after_change();
        let state = self.store.item(id);
        let state = state.and_then(|(_, item)| self.item_state(item, &profile));
        state.ok_or_else(missing)
    }

    /// Only when it is something new.
    pub(super) fn tell_code(&mut self) {
        if !self.connections.values().any(|one| one.is_subscribed) {
            return;
        }
        let code = self.code();
        if self.told_code != code {
            self.told_code.clone_from(&code);
            self.tell(&Told::Code(code));
        }
    }
}
