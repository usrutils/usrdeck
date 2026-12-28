// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Plugins that come with usrdeck. The plugin host runs them and knows them by their folders. What
//! they have to set for themselves is kept here, and which of them the user removed, in case that
//! the plugin folder is lost.

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Map;
use usrdeck_core::action::{Field, FieldKind};
use usrdeck_core::file::kinds::BUNDLED;
use usrdeck_core::ipc::PluginKind;
use usrdeck_core::provider::Options;

use super::*;
use crate::settings::report;

/// For one text in the options.
const MOST_LETTERS: usize = 4000;

/// What the file has. Unknown plugins stay in it, so that going back to an older version and
/// forward again loses nothing.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    removed: BTreeSet<String>,
    options: BTreeMap<String, Map<String, Value>>,
}

#[derive(Default)]
pub struct Bundle {
    path: PathBuf,
    kept: Kept,
    /// As the plugins sent them, by id.
    options: HashMap<String, Options>,
    /// Those with a worker, in the order of the lists.
    running: Vec<String>,
}

impl Bundle {
    fn save(&self) -> Result<(), String> {
        BUNDLED
            .save(&self.path, &self.kept)
            .map_err(|error| format!("cannot save {}: {error}", self.path.display()))
    }

    pub(super) fn is_running(&self, id: &str) -> bool {
        self.running.iter().any(|one| one == id)
    }

    /// The kept values, and defaults for the others.
    fn values(&self, options: &Options, id: &str) -> Map<String, Value> {
        let kept = self.kept.options.get(id);
        let values = options.fields.iter().map(|field| {
            let value = kept.and_then(|kept| kept.get(&field.key));
            let value = value.filter(|value| is_kept(field, value));
            (field.key.clone(), value.unwrap_or(&field.default).clone())
        });
        values.collect()
    }

    fn full_options(&self, id: &str) -> Option<Options> {
        let mut options = self.options.get(id)?.clone();
        options.values = self.values(&options, id);
        Some(options)
    }
}

/// The plugins that the user removed, by the file at `path`.
pub fn removed_plugins(path: &Path) -> BTreeSet<String> {
    BUNDLED
        .load(path)
        .map_or_else(|_| BTreeSet::new(), |kept: Kept| kept.removed)
}

fn load(path: &Path) -> Kept {
    BUNDLED.load(path).unwrap_or_else(|problem| {
        report(path, &problem);
        Kept::default()
    })
}

/// The values come from programs that may not know the fields.
fn is_right(field: &Field, value: &Value) -> bool {
    match &field.kind {
        FieldKind::Switch => value.is_boolean(),
        FieldKind::Number { min, max, .. } => value
            .as_f64()
            .is_some_and(|value| (*min..=*max).contains(&value)),
        FieldKind::Choice {
            options,
            search: None,
        } => options.iter().any(|option| option.value == *value),
        // With a search, there are more than those in the list.
        _ => value
            .as_str()
            .is_some_and(|text| text.chars().count() <= MOST_LETTERS),
    }
}

/// A choice may be missing only for now, such as before the plugin has asked a server.
fn is_kept(field: &Field, value: &Value) -> bool {
    let is_text = |value: &Value| {
        let text = value.as_str();
        text.is_some_and(|text| text.chars().count() <= MOST_LETTERS)
    };
    matches!(field.kind, FieldKind::Choice { .. }) && is_text(value) || is_right(field, value)
}

/// It comes with usrdeck and is neither removed nor changed.
fn is_ours(info: &PluginInfo) -> bool {
    info.kind == PluginKind::BuiltIn && !info.removed && !info.changed
}

impl Daemon {
    /// `path` is the file with what is kept.
    pub fn keep_options(&mut self, path: PathBuf) {
        self.bundle.kept = load(&path);
        self.bundle.path = path;
        self.note_removed();
    }

    /// The folders of the plugins count. The file only follows them.
    fn note_removed(&mut self) {
        let mut removed = self.bundle.kept.removed.clone();
        for info in self.plugins.list() {
            if info.kind != PluginKind::BuiltIn {
                continue;
            }
            if info.removed {
                removed.insert(info.id);
            } else {
                removed.remove(&info.id);
            }
        }
        if removed != self.bundle.kept.removed {
            self.bundle.kept.removed = removed;
            if let Err(error) = self.bundle.save() {
                eprintln!("usrdeckd: {error}");
            }
        }
    }

    /// Takes the new providers of the plugin host.
    pub(super) fn add_plugins(&mut self) {
        let list = self.plugins.list();
        let ours: Vec<String> = list
            .into_iter()
            .filter(is_ours)
            .map(|info| info.id)
            .collect();
        for provider in self.plugins.take_providers() {
            let id = provider.name().to_owned();
            let is_ours = ours.contains(&id);
            self.add_providers(vec![provider], !is_ours);
            if is_ours {
                // Before the first item, see `ToProvider::Options`.
                let values = self.bundle.kept.options.get(&id).cloned();
                let values = values.unwrap_or_default();
                self.send_to(&id, ToProvider::Options { values });
                if self.is_awake() {
                    self.send_as_is(&id, ToProvider::Awake { is_on: true });
                }
            }
        }
        // The place in the list of actions: after what is always there.
        self.workers.sort_by_key(|worker| {
            let place = ours.iter().position(|id| *id == worker.name);
            place.map_or(if worker.is_plugin { usize::MAX } else { 0 }, |ix| ix + 1)
        });
        self.bundle.running = ours;
        self.note_removed();
    }

    pub(super) fn options_of(&self, info: &PluginInfo) -> Option<Options> {
        if !is_ours(info) {
            return None;
        }
        let mut options = self.bundle.full_options(&info.id)?;
        if !info.running {
            // From its last run. The settings are still right, but not how it is.
            options.status.clear();
        }
        Some(options)
    }

    pub(super) fn remove_plugin(&mut self, id: &str) -> Result<(), String> {
        self.plugins.remove(id)?;
        self.note_removed();
        self.bundle.options.remove(id);
        self.bundle.running.retain(|one| one != id);
        self.api.stopped(id);
        self.forget_sky(id);
        if let Some(ix) = self.workers.iter().position(|worker| worker.name == id) {
            let worker = self.workers.remove(ix);
            self.arrange_all();
            if !worker.stop(Instant::now() + STOP) {
                eprintln!("usrdeckd: {id} did not stop in time");
            }
        }
        self.tell_actions();
        self.tell_soundboards();
        self.tell_plugins();
        Ok(())
    }

    pub(super) fn add_plugin(&mut self, id: &str) -> Result<(), String> {
        self.plugins.restore(id)?;
        self.add_plugins();
        self.arrange_all();
        self.tell_soundboards();
        self.tell_plugins();
        Ok(())
    }

    /// Only as long as its folder is right.
    pub(super) fn is_bundled(&self, id: &str) -> bool {
        self.bundle.is_running(id)
    }

    /// Those that run.
    pub(super) fn bundled(&self) -> Vec<String> {
        self.bundle.running.clone()
    }

    fn check_bundled(&self, id: &str) -> Result<(), String> {
        let info = self.plugins.list().into_iter().find(|info| info.id == id);
        match info {
            Some(info) if info.kind == PluginKind::BuiltIn => Ok(()),
            Some(info) => Err(format!("{} did not come with usrdeck", info.name)),
            None => Err(format!("there is no plugin {id}")),
        }
    }

    /// One whose settings somebody has open runs, so that it can say how it is.
    pub(super) fn look_at_plugins(&mut self) {
        let open = self.connections.values();
        let ids = open.flat_map(|one| one.looks_at.iter().cloned()).collect();
        self.plugins.look_at(ids);
    }

    /// A plugin says what it has to set.
    pub(super) fn options_from(&mut self, id: &str, options: Options) {
        if !self.is_bundled(id) {
            return;
        }
        let values = self.bundle.values(&options, id);
        let old = self.bundle.options.insert(id.into(), options);
        // Its fields are new to it only when they changed, not with every new status.
        let old_values = old.as_ref().map(|old| self.bundle.values(old, id));
        if old_values.as_ref() != Some(&values) {
            self.send_to(id, ToProvider::Options { values });
        }
        if old.as_ref() != self.bundle.options.get(id) {
            self.tell_soundboards();
            self.tell_plugins();
        }
    }

    pub(super) fn set_options(&mut self, id: &str, new: Map<String, Value>) -> Result<(), String> {
        self.check_bundled(id)?;
        let options = self.bundle.options.get(id);
        let options = options.ok_or_else(|| format!("{id} has no settings now"))?;
        for (key, value) in &new {
            let field = options.fields.iter().find(|field| field.key == *key);
            let field = field.ok_or_else(|| format!("{id} has no setting {key}"))?;
            if !is_right(field, value) {
                return Err(format!("{key} does not take this value"));
            }
            // Turning it off always works.
            let Some(needs) = field.needs.as_ref().filter(|_| *value == Value::Bool(true)) else {
                continue;
            };
            let old = self.bundle.values(options, id);
            let other = new.get(needs).or_else(|| old.get(needs));
            if other.is_none_or(|other| *other == Value::Null || other.as_str() == Some("")) {
                let mut fields = options.fields.iter();
                let label = fields.find(|field| field.key == *needs);
                let label = label.map_or(needs, |field| &field.label);
                return Err(format!("{} needs a value for {label} first", field.label));
            }
        }
        let old = self.bundle.kept.options.clone();
        let kept = self.bundle.kept.options.entry(id.into()).or_default();
        kept.extend(new);
        if let Err(error) = self.bundle.save() {
            self.bundle.kept.options = old;
            return Err(error);
        }
        let values = self.bundle.values(&self.bundle.options[id], id);
        self.send_to(id, ToProvider::Options { values });
        self.tell_soundboards();
        self.tell_plugins();
        Ok(())
    }

    pub(super) fn press_option(&mut self, id: &str, button: String) -> Result<(), String> {
        self.check_bundled(id)?;
        let options = self.bundle.options.get(id);
        let buttons = options.map_or(&[][..], |options| &options.buttons);
        match buttons.iter().find(|own| own.id == button) {
            Some(own) if own.is_on => {
                self.send_to(id, ToProvider::Button { id: button });
                Ok(())
            }
            Some(own) => Err(format!("{} cannot be used now", own.label)),
            None => Err(format!("{id} has no button {button}")),
        }
    }

    pub(super) fn tell_plugins(&self) {
        if self.connections.values().any(|one| one.is_subscribed) {
            self.tell(&Told::Plugins(self.plugin_list()));
        }
    }
}
