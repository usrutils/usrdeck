// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A host with plugins in a temporary folder. `USRDECK_HOME` belongs to the whole process, so
//! each file with tests has one test, or tests that share a host.

// Not every test needs all of it.
#![allow(dead_code)]

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use serde_json::Value;
use usrdeck_core::action::Place;
use usrdeck_core::draw::Drawing;
use usrdeck_core::model::DeckInfo;
use usrdeck_core::provider::{FromProvider, Provider, ToProvider};
use usrdeck_plugins::{Host, Own};

/// The first start of the browser engine takes long on Windows.
pub const SOON: Duration = Duration::from_secs(if cfg!(windows) { 60 } else { 20 });

pub struct Bench {
    pub home: PathBuf,
    pub host: Host,
    pub providers: Vec<Box<dyn Provider>>,
    pub inbox: Receiver<(String, FromProvider)>,
}

pub fn home(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!("usrdeck-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(home.join("data/plugins")).unwrap();
    // SAFETY: the only test of this file starts no thread before this.
    unsafe { std::env::set_var("USRDECK_HOME", &home) };
    home
}

pub fn write(path: PathBuf, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    #[cfg(unix)]
    if text.starts_with("#!") {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

impl Bench {
    pub fn start(home: PathBuf) -> Self {
        Self::start_with(home, Vec::new())
    }

    /// `own` come with usrdeck.
    pub fn start_with(home: PathBuf, own: Vec<Own>) -> Self {
        let deck = DeckInfo {
            id: "TEST1".into(),
            name: "Test deck".into(),
            columns: 4,
            rows: 2,
            key_size: 120,
            dials: 4,
            touch_keys: 0,
            strip: Some((800, 100)),
            simulated: true,
        };
        let (outbox, inbox) = channel();
        let mut host = Host::start(outbox, Some(deck), own, BTreeSet::new());
        let providers = host.take_providers();
        Self {
            home,
            host,
            providers,
            inbox,
        }
    }

    pub fn tell(&mut self, plugin: &str, message: ToProvider) {
        let provider = self.providers.iter_mut().find(|p| p.name() == plugin);
        provider.expect(plugin).handle(message);
    }

    pub fn show(&mut self, item: &str, action: &str, settings: Value, place: Place) {
        let plugin = action.split_once('/').unwrap().0;
        let (width, height) = match place {
            Place::Key => (120, 120),
            Place::Strip => (200, 100),
            Place::Dial => (0, 0),
        };
        let message = ToProvider::Show {
            item: item.into(),
            action: action.into(),
            settings,
            place,
            position: if place == Place::Key { 5 } else { 0 },
            width,
            height,
            look: Default::default(),
        };
        self.tell(plugin, message);
    }

    /// The next message that `pick` wants. Others are left out.
    #[track_caller]
    pub fn wait<T>(&self, what: &str, mut pick: impl FnMut(&str, FromProvider) -> Option<T>) -> T {
        let until = Instant::now() + SOON;
        let mut others = Vec::new();
        while let Ok((name, message)) = self
            .inbox
            .recv_timeout(until.saturating_duration_since(Instant::now()))
        {
            let mut text = format!("{message:?}");
            if let Some(found) = pick(&name, message) {
                return found;
            }
            text.truncate(text.floor_char_boundary(300));
            others.push(text);
        }
        panic!("no {what}, only {others:#?}\n{}", self.logs());
    }

    #[track_caller]
    pub fn drawing(&self, item: &str, mut is_right: impl FnMut(&str) -> bool) -> Drawing {
        self.wait("drawing", |_, message| match message {
            FromProvider::Draw { item: of, drawing } if of == item => {
                is_right(&serde_json::to_string(&drawing).unwrap()).then_some(drawing)
            }
            _ => None,
        })
    }

    #[track_caller]
    pub fn settings(&self, item: &str) -> Value {
        self.wait("settings", |_, message| match message {
            FromProvider::Settings { item: of, settings } if of == item => Some(settings),
            _ => None,
        })
    }

    pub fn log(&self, plugin: &str) -> String {
        let path = self.home.join(format!("state/logs/{plugin}.log"));
        fs::read_to_string(path).unwrap_or_default()
    }

    fn logs(&self) -> String {
        let plugins = self.host.list();
        let logs = plugins.iter().map(|plugin| {
            let log = self.log(&plugin.id);
            format!("{plugin:?}\n{log}")
        });
        // On Windows also those of crashes in WebView2, which happen in our helper.
        let reports = usrdeck_core::crash::reports();
        let reports = reports.iter().map(|path| {
            let text = fs::read_to_string(path).unwrap_or_default();
            format!("\n{}\n{text}", path.display())
        });
        logs.chain(reports).collect()
    }
}

/// Waits until something is true that no message tells.
#[track_caller]
pub fn until(what: &str, mut is_true: impl FnMut() -> bool) {
    let end = Instant::now() + SOON;
    while !is_true() {
        assert!(Instant::now() < end, "{what} did not happen");
        std::thread::sleep(Duration::from_millis(10));
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        for provider in &mut self.providers {
            provider.stop();
        }
        self.host.stop();
        let _ = fs::remove_dir_all(&self.home);
    }
}
