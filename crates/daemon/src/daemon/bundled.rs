// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Plugins that come with usrdeck. The user can remove them and add them again, and what they
//! have to set for themselves is kept here.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Map;
use usrdeck_builtin::Bundled;
use usrdeck_core::action::{Field, FieldKind};
use usrdeck_core::ipc::PluginKind;
use usrdeck_core::provider::{Options, Outbox};
use usrdeck_core::version::version;

use super::*;
use crate::store::{keep_aside, write};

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
    all: Vec<Bundled>,
    outbox: Option<Outbox>,
    path: PathBuf,
    kept: Kept,
    /// As the plugins sent them, by id.
    options: HashMap<String, Options>,
}

impl Bundle {
    fn save(&self) -> Result<(), String> {
        let mut text = serde_json::to_vec_pretty(&self.kept).map_err(|error| error.to_string())?;
        text.push(b'\n');
        let folder = self.path.parent();
        folder
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| write(&self.path, &text))
            .map_err(|error| format!("cannot save {}: {error}", self.path.display()))
    }

    fn position(&self, id: &str) -> Option<usize> {
        self.all.iter().position(|one| one.id == id)
    }

    /// The kept values, and defaults for the others.
    fn values(&self, options: &Options, id: &str) -> Map<String, Value> {
        let kept = self.kept.options.get(id);
        let values = options.fields.iter().map(|field| {
            let value = kept.and_then(|kept| kept.get(&field.key));
            let value = value.filter(|value| is_right(field, value));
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

fn load(path: &Path) -> Kept {
    let text = match fs::read(path) {
        Ok(text) => text,
        Err(error) => {
            if error.kind() != std::io::ErrorKind::NotFound {
                eprintln!("usrdeckd: cannot read {}: {error}", path.display());
            }
            return Kept::default();
        }
    };
    serde_json::from_slice(&text).unwrap_or_else(|error| {
        eprintln!("usrdeckd: {} is broken: {error}", path.display());
        keep_aside(path);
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
        FieldKind::Choice { options } => options.iter().any(|option| option.value == *value),
        _ => value
            .as_str()
            .is_some_and(|text| text.chars().count() <= MOST_LETTERS),
    }
}

impl Daemon {
    /// Starts all that the user did not remove. `path` is the file with what is kept.
    pub fn add_bundled(&mut self, all: Vec<Bundled>, outbox: Outbox, path: PathBuf) {
        self.bundle = Bundle {
            all,
            outbox: Some(outbox),
            kept: load(&path),
            path,
            options: HashMap::new(),
        };
        let ids: Vec<_> = self.bundle.all.iter().map(|one| one.id).collect();
        for id in ids {
            if !self.bundle.kept.removed.contains(id) {
                self.start_bundled(id);
            }
        }
    }

    fn start_bundled(&mut self, id: &str) {
        let (Some(ix), Some(outbox)) = (self.bundle.position(id), &self.bundle.outbox) else {
            return;
        };
        let provider = (self.bundle.all[ix].start)(outbox.clone());
        self.add_providers(vec![provider], false);
        // Before the first item, see `ToProvider::Options`.
        let values = self.bundle.kept.options.get(id).cloned();
        let values = values.unwrap_or_default();
        self.send_to(id, ToProvider::Options { values });
        // Keeps their place in the list of actions: after what is always there.
        let bundle = &self.bundle;
        self.workers.sort_by_key(|worker| {
            let place = bundle.position(&worker.name);
            place.map_or(if worker.is_plugin { usize::MAX } else { 0 }, |ix| ix + 1)
        });
    }

    /// The plugins that come with usrdeck.
    pub(super) fn list_bundled(&self) -> Vec<PluginInfo> {
        let all = self.bundle.all.iter().map(|one| {
            let removed = self.bundle.kept.removed.contains(one.id);
            let running = self.workers.iter().any(|worker| worker.name == one.id);
            let has_ended = !removed && !running;
            PluginInfo {
                id: one.id.into(),
                name: one.name.into(),
                version: version(env!("CARGO_PKG_VERSION")),
                author: "usrdeck".into(),
                kind: PluginKind::BuiltIn,
                running,
                problem: has_ended.then(|| "It crashed, and is off until the next start".into()),
                removed,
                options: self.bundle.full_options(one.id).filter(|_| running),
                wants: Vec::new(),
                granted: None,
                hash: String::new(),
                apis: Vec::new(),
            }
        });
        all.collect()
    }

    pub(super) fn remove_plugin(&mut self, id: &str) -> Result<(), String> {
        self.check_bundled(id)?;
        if !self.bundle.kept.removed.insert(id.into()) {
            return Ok(());
        }
        if let Err(error) = self.bundle.save() {
            self.bundle.kept.removed.remove(id);
            return Err(error);
        }
        self.bundle.options.remove(id);
        if let Some(ix) = self.workers.iter().position(|worker| worker.name == id) {
            let worker = self.workers.remove(ix);
            self.arrange_all();
            if !worker.stop(Instant::now() + STOP) {
                eprintln!("usrdeckd: {id} did not stop in time");
            }
        }
        self.tell_actions();
        self.tell_plugins();
        Ok(())
    }

    pub(super) fn add_plugin(&mut self, id: &str) -> Result<(), String> {
        self.check_bundled(id)?;
        if !self.bundle.kept.removed.remove(id) {
            return Ok(());
        }
        if let Err(error) = self.bundle.save() {
            self.bundle.kept.removed.insert(id.into());
            return Err(error);
        }
        self.start_bundled(id);
        self.arrange_all();
        self.tell_plugins();
        Ok(())
    }

    fn check_bundled(&self, id: &str) -> Result<(), String> {
        if self.bundle.position(id).is_some() {
            return Ok(());
        }
        let is_folder = self.plugins.list().iter().any(|plugin| plugin.id == id);
        Err(if is_folder {
            format!("{id} did not come with usrdeck. Delete its folder in the plugin folder")
        } else {
            format!("there is no plugin {id}")
        })
    }

    /// A plugin says what it has to set.
    pub(super) fn options_from(&mut self, id: &str, options: Options) {
        let is_running = self.workers.iter().any(|worker| worker.name == id);
        if self.bundle.position(id).is_none() || !is_running {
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
