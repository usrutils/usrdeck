// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Notifications of the computer that come up on the deck.
//!
//! Only these settings are kept. What a notification says is in the memory of the daemon until
//! it was shown, and goes to nobody but the deck.

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

/// How long one can stay.
pub const SECONDS: RangeInclusive<u8> = 2..=30;
/// The most names in `Notices::without`, and their longest length in letters.
pub const MOST_APPS: usize = 200;
pub const LONGEST_APP: usize = 60;

/// Why nothing can be shown on this system. None: it works.
///
/// Windows gives the notifications of others only to programs with a package identity, which needs
/// a package that is signed with a certificate that the computer trusts:
/// https://learn.microsoft.com/en-us/windows/apps/develop/notifications/app-notifications/notification-listener
pub const PROBLEM: Option<&str> = if cfg!(windows) {
    Some(
        "Windows shows the notifications of other apps only to programs from a signed package, and usrdeck does not have one yet.",
    )
} else {
    None
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notices {
    pub on: bool,
    pub seconds: u8,
    /// Shows the app and its picture, but nothing of the text.
    pub private: bool,
    /// Decks without a touch strip show them on the last key of the first row.
    pub on_key: bool,
    /// One that comes in standby wakes the deck. Otherwise nobody sees it there.
    pub wake: bool,
    /// The names of apps that stay away from the deck.
    pub without: Vec<String>,
}

impl Default for Notices {
    fn default() -> Self {
        Self {
            on: false,
            seconds: 5,
            private: false,
            on_key: false,
            wake: false,
            without: Vec::new(),
        }
    }
}

impl Notices {
    /// Programs do not always write their name in the same way.
    pub fn leaves_out(&self, app: &str) -> bool {
        let app = app.to_lowercase();
        self.without.iter().any(|name| name.to_lowercase() == app)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_comes_without_being_asked_for() {
        let notices: Notices = serde_json::from_str("{}").unwrap();
        assert_eq!(notices, Notices::default());
        assert!(!notices.on && SECONDS.contains(&notices.seconds));
    }

    #[test]
    fn an_app_is_left_out_in_any_case() {
        let notices = Notices {
            without: vec!["Chat".into()],
            ..Notices::default()
        };
        assert!(notices.leaves_out("chat") && !notices.leaves_out("Chats"));
    }
}
