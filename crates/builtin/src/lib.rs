// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The actions that come with usrdeck. Each provider has a thread of its own that sleeps until
//! something happens, and connects to other programs only while one of its items is shown.
//! The public modules are for other providers that come with usrdeck.

pub mod alarms;
mod audio;
mod builtin;
pub mod change;
pub mod dress;
mod equalizer;
pub mod fields;
mod flip;
mod known;
mod listen;
pub mod message;
#[cfg(target_os = "linux")]
mod openxlr;
pub mod pen;
mod player;
pub mod services;
pub mod signal;
pub mod slider;
mod soundboard;
mod spectrum;
pub mod standby;
mod system;
mod when;
mod widths;
pub mod worker;

use usrdeck_core::provider::{Outbox, Provider};

pub use builtin::volume::{PRESSES, level_fields, stepped};

/// Names and notes.
pub type Apis = &'static [(&'static str, &'static str)];

/// Comes with usrdeck like the others, but the user can remove it and add it again.
pub struct Bundled {
    /// The name of the provider.
    pub id: &'static str,
    pub name: &'static str,
    /// What pages and other plugins can use, each with a note for people who write them.
    pub apis: Apis,
    pub start: fn(Outbox) -> Box<dyn Provider>,
}

pub const SPOTIFY: Bundled = Bundled {
    id: "spotify",
    name: "Spotify",
    apis: player::SPOTIFY_APIS,
    start: |outbox| player::start(&player::SPOTIFY, outbox),
};

pub const TIDAL: Bundled = Bundled {
    id: "tidal",
    name: "Tidal",
    apis: player::TIDAL_APIS,
    start: |outbox| player::start(&player::TIDAL, outbox),
};

/// It needs the sound system of Linux, so there is no version for Windows.
#[cfg(target_os = "linux")]
pub const OPENXLR: Bundled = Bundled {
    id: openxlr::NAME,
    name: "OpenXLR",
    apis: openxlr::APIS,
    start: openxlr::start,
};

/// The actions that are always there.
pub fn start_system(outbox: Outbox) -> Box<dyn Provider> {
    builtin::start(outbox)
}

/// The actions for soundboards, of usrdeck itself and of plugins.
pub fn start_soundboard(outbox: Outbox) -> Box<dyn Provider> {
    soundboard::start(outbox)
}

/// The conditions for if blocks that are always there.
pub fn start_conditions(outbox: Outbox) -> Box<dyn Provider> {
    when::start(outbox)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::mpsc::{RecvTimeoutError, channel};
    use std::time::Duration;
    use usrdeck_core::provider::FromProvider;

    const BUNDLED: &[Bundled] = &[
        SPOTIFY,
        TIDAL,
        #[cfg(target_os = "linux")]
        OPENXLR,
    ];

    /// All providers of this crate.
    fn start(outbox: Outbox) -> Vec<Box<dyn Provider>> {
        let bundled = BUNDLED.iter().map(|one| (one.start)(outbox.clone()));
        let mut all: Vec<_> = bundled.collect();
        all.push(start_system(outbox));
        all
    }

    /// The anchor that MkDocs makes for a heading, or the one that the heading names itself.
    fn anchor(heading: &str) -> String {
        if let Some((_, own)) = heading.split_once("{ #") {
            return own.trim_end_matches(['}', ' ']).into();
        }
        let words = heading.trim_start_matches('#').trim().to_lowercase();
        let kept = words
            .chars()
            .filter(|letter| letter.is_alphanumeric() || " -_".contains(*letter));
        kept.collect::<String>().replace(' ', "-")
    }

    #[test]
    fn bundled_providers_start_again_after_a_stop() {
        for one in BUNDLED {
            for _ in 0..2 {
                let (outbox, inbox) = channel();
                let mut provider = (one.start)(outbox);
                assert_eq!(provider.name(), one.id);
                let (name, message) = inbox.recv_timeout(Duration::from_secs(10)).unwrap();
                assert!(matches!(message, FromProvider::Actions { .. }));
                assert_eq!(name, one.id);
                provider.stop();
                // Every thread that could still send something is gone.
                let end = inbox.recv_timeout(Duration::from_secs(10));
                assert_eq!(end, Err(RecvTimeoutError::Disconnected));
            }
        }
    }

    #[test]
    fn help_leads_to_pages_that_exist() {
        let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
        let (outbox, inbox) = channel();
        let mut providers = start(outbox);
        let mut pages = Vec::new();
        for _ in 0..providers.len() {
            let (_, message) = inbox.recv_timeout(Duration::from_secs(10)).unwrap();
            let FromProvider::Actions { actions } = message else {
                continue;
            };
            for action in actions {
                pages.extend(action.help);
                pages.extend(action.fields.into_iter().filter_map(|field| field.help));
            }
        }
        providers.iter_mut().for_each(|provider| provider.stop());
        assert!(pages.len() >= 3);
        for page in pages {
            let place = page.strip_prefix("https://deck.usrutils.org/").unwrap();
            let (path, heading) = place.split_once('#').unwrap_or((place, ""));
            let file = docs.join(format!("{}.md", path.trim_end_matches('/')));
            let text = std::fs::read_to_string(&file).unwrap_or_else(|_| panic!("no page {page}"));
            let mut headings = text.lines().filter(|line| line.starts_with('#'));
            assert!(
                heading.is_empty() || headings.any(|line| anchor(line) == heading),
                "no heading {page}"
            );
        }
    }
}
