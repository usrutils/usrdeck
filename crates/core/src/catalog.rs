// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The plugin browser: what the daemon tells about a collection of plugins, and the two steps of an
//! installation. All texts of others in here went through `clean`.
//!
//! Whether the browser is on and where its list comes from is not in `ipc::Settings`, because
//! plugins and pages can get the permission to change those.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::grant::Permission;

/// The list of the collection that belongs to usrdeck.
pub const SOURCE: &str =
    "https://raw.githubusercontent.com/usrutils/usrdeck-plugins/main/index.json";
/// Seconds until a `Question` cannot be answered any more.
pub const PATIENCE: u64 = 10 * 60;
/// The error while the browser is off. No request was made then.
pub const IS_OFF: &str = "the plugin browser is off";

/// The reply to `Call::Browser`. It asks no server.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Browser {
    /// Off at first. Without it usrdeck makes no request for plugins.
    pub enabled: bool,
    /// The address of the list.
    pub source: String,
    /// It is not `SOURCE`, so nobody from usrutils has looked at what is there. To be shown with
    /// the address on the page and in each question.
    pub is_custom: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EntryKind {
    /// A program.
    Native,
    /// HTML widgets.
    Html,
    /// Code for the widget Custom.
    Custom,
    Icons,
    /// A program that the author has built. Only a link.
    Compiled,
    /// In the format of another app. Only a link when it is in the list, but can be installed from
    /// a file.
    OtherApp,
    /// Comes with usrdeck, so there is nothing to install or to update. `Entry::id` is the one of
    /// the plugin.
    Included,
}

impl EntryKind {
    pub const ALL: [Self; 7] = [
        Self::Native,
        Self::Html,
        Self::Custom,
        Self::Icons,
        Self::Compiled,
        Self::OtherApp,
        Self::Included,
    ];

    /// As it is written in the list.
    pub fn id(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Html => "html",
            Self::Custom => "custom",
            Self::Icons => "icons",
            Self::Compiled => "compiled",
            Self::OtherApp => "other-app",
            Self::Included => "included",
        }
    }

    /// For people.
    pub fn text(self) -> &'static str {
        match self {
            Self::Native => "Native plugin",
            Self::Html => "HTML widget",
            Self::Custom => "Code for Custom",
            Self::Icons => "Icon pack",
            Self::Compiled => "Compiled plugin",
            Self::OtherApp => "Plugin in Elgato's format",
            Self::Included => "Comes with usrdeck",
        }
    }

    /// The list has only a link, and usrdeck does not load it.
    pub fn is_link(self) -> bool {
        matches!(self, Self::Compiled | Self::OtherApp)
    }

    /// It can do everything that the user can.
    pub fn is_program(self) -> bool {
        matches!(self, Self::Native | Self::Compiled | Self::OtherApp)
    }
}

/// The reply to `Call::PluginCatalog`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catalog {
    pub source: String,
    pub is_custom: bool,
    /// The page of the collection.
    pub homepage: Option<String>,
    pub commit: String,
    /// When the collection was last changed, such as `2026-12-28T20:15:00Z`.
    pub date: String,
    /// When this list was loaded, in seconds since 1970.
    pub loaded: i64,
    /// This is the last list that could be loaded, and here is why there is no newer one.
    pub offline: Option<String>,
    pub categories: Vec<Category>,
    pub entries: Vec<Entry>,
    pub removed: Vec<Removed>,
    /// What could not be read.
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Category {
    pub id: String,
    pub name: String,
}

/// One of the list. Addresses always start with `https://`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub kind: EntryKind,
    pub author: String,
    pub version: String,
    pub description: String,
    pub category: String,
    /// Of the code. None: it is only artwork.
    pub license: Option<String>,
    pub artwork: Vec<Work>,
    /// Code of others in it.
    pub parts: Vec<Work>,
    pub tags: Vec<String>,
    /// `linux`, `windows`
    pub platforms: Vec<String>,
    /// Where the author says to have tried it.
    pub tested: Vec<String>,
    /// The oldest version of usrdeck that it works with.
    pub usrdeck: String,
    /// Programs that have to be there.
    pub needs: Vec<String>,
    /// What kind of account it needs.
    pub account: Option<String>,
    pub permissions: Vec<Reason>,
    /// Servers that a program talks to, as its author says.
    pub hosts: Vec<Reason>,
    /// The page of the entry in the collection.
    pub page: Option<String>,
    pub homepage: Option<String>,
    pub source: Option<String>,
    /// `Call::PluginPreview` has a picture.
    pub has_preview: bool,
    pub files: usize,
    pub bytes: u64,
    /// None: nobody from the collection has read this version, only its automatic checks ran.
    pub reviewed: Option<Reviewed>,
    /// Something is wrong with it, for people. It cannot be installed.
    pub problem: Option<String>,
    /// Why it cannot be installed here, for people. Also set when there is a problem.
    pub blocked: Option<String>,
    /// The version that came from this list and is here now.
    pub installed: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reason {
    /// A permission or a server.
    pub name: String,
    pub why: String,
}

/// Something that is in an entry and has an author or license of its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Work {
    pub license: String,
    pub author: String,
    pub source: Option<String>,
    pub license_url: Option<String>,
    /// What was changed. None: nothing.
    pub changes: Option<String>,
    /// What the license asks for.
    #[serde(default)]
    pub noncommercial: bool,
    #[serde(default)]
    pub no_changes: bool,
    #[serde(default)]
    pub share_alike: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reviewed {
    pub version: String,
    pub date: String,
}

/// Not in the collection any more.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Removed {
    pub id: String,
    pub name: String,
    pub versions: String,
    pub date: String,
    /// `harmful`, `rights`, `broken` or `author`
    pub why: String,
    pub what: String,
    /// What to do when it is installed.
    pub todo: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InstallFrom {
    /// The id of an entry.
    Catalog(String),
    /// The whole path of a file or folder on this computer.
    File(String),
}

/// The reply to `Call::PrepareInstall`: everything that somebody has to know before saying yes.
/// Nothing is installed yet and nothing has run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    /// For `ConfirmInstall`, once, and only from the same connection.
    pub ticket: String,
    pub id: String,
    pub name: String,
    pub kind: EntryKind,
    pub author: String,
    pub version: String,
    pub description: String,
    pub license: Option<String>,
    pub artwork: Vec<Work>,
    pub parts: Vec<Work>,
    /// What it asks for. It gets nothing from this installation, see `Call::Grant`.
    pub permissions: Vec<Asked>,
    pub hosts: Vec<AskedHost>,
    pub needs: Vec<String>,
    pub account: Option<String>,
    pub page: Option<String>,
    pub reviewed: Option<Reviewed>,
    pub files: usize,
    pub bytes: u64,
    /// The address of the list, or the path of the file.
    pub source: String,
    pub commit: Option<String>,
    /// What is there now and will be replaced. The settings of its items stay.
    pub replaces: Option<Replaced>,
    /// Never empty for a program or something from another source. To be shown before the button.
    pub warnings: Vec<Warning>,
    /// `ConfirmInstall` has to say `trust`: for a program and for something from another source. Not
    /// for an update from the same list with the same author, license, permissions and servers. An
    /// update of a program needs it too, unless a person from usrutils has read exactly this version.
    pub needs_trust: bool,
    /// Why it would not run now, such as a program that is missing.
    pub problem: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    pub permission: Permission,
    /// What the author says, or empty.
    pub why: String,
    /// The version that is here did not ask for it.
    pub is_new: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskedHost {
    pub name: String,
    pub why: String,
    pub is_new: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Replaced {
    pub version: String,
    pub author: String,
    /// As the list said it. None: nobody knows, or it had none.
    pub license: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "warning", rename_all = "kebab-case")]
pub enum Warning {
    /// It can do everything that the user can.
    Program,
    /// The list is not the one of usrutils.
    OtherSource {
        source: String,
    },
    /// It is from a file and no list.
    File,
    /// Nobody from the collection has read this version.
    NotReviewed,
    /// What is there now has another author.
    OtherAuthor {
        old: String,
    },
    /// What is there now did not come from this list.
    OtherOrigin,
    /// The files of what is there were changed. The changes go away.
    Changed,
    Older {
        installed: String,
    },
    /// The author has not tried it on this system.
    NotTested,
}

impl Warning {
    /// For people.
    pub fn text(&self) -> String {
        match self {
            Self::Program => {
                "This is a program. It can do on this computer what you can do: read and delete \
                 your files, and send them away. Install it only if you trust its author."
            }
            Self::OtherSource { source } => {
                return format!(
                    "This comes from {source} and not from the collection of usrutils. Nobody from \
                     usrutils has looked at it."
                );
            }
            Self::File => {
                "This comes from a file. usrdeck does not know who made it or whether somebody \
                 changed it."
            }
            Self::NotReviewed => {
                "Nobody from the collection has read this version. Only automatic checks have run."
            }
            Self::OtherAuthor { old } => {
                return format!("What you have now is by {old}. This is by somebody else.");
            }
            Self::OtherOrigin => "What you have now has the same name but came from elsewhere.",
            Self::Changed => {
                "Somebody changed the files of what you have now. These changes will be gone."
            }
            Self::Older { installed } => {
                return format!("This is older than the version {installed} that you have now.");
            }
            Self::NotTested => "The author does not say that it was tried on this system.",
        }
        .into()
    }
}

/// The reply to `Call::ConfirmInstall`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installed {
    pub id: String,
    pub name: String,
    pub version: String,
    pub kind: EntryKind,
    /// Only for `EntryKind::Custom`, of which nothing is kept: the settings for a new item with the
    /// action `web/custom`. Its code runs when the user has allowed it there.
    pub code: Option<Value>,
    /// What was left out, for people.
    pub notes: Vec<String>,
}

/// How far `Call::PrepareInstall` is. Only its connection gets it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub entry: String,
    /// In bytes.
    pub done: u64,
    pub total: u64,
}

/// One in the reply to `Call::PluginUpdates`: something that was installed from a list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Update {
    /// The id of the entry, for `InstallFrom::Catalog`.
    pub id: String,
    pub name: String,
    pub kind: EntryKind,
    pub version: String,
    /// Where it came from.
    pub source: String,
    pub commit: String,
    /// It came from another list than the one that is set now, so nothing else is known.
    pub is_from_elsewhere: bool,
    /// The version in the list, if it is newer.
    pub newer: Option<String>,
    /// What only the newer one asks for.
    pub new_permissions: Vec<Reason>,
    pub new_hosts: Vec<Reason>,
    /// The author of the newer one, if it is somebody else.
    pub new_author: Option<String>,
    /// Something is wrong with it, for people.
    pub problem: Option<String>,
    /// It is not in the list any more. It stays here until the user removes it.
    pub is_gone: bool,
    pub removed: Option<Removed>,
}

/// A text of somebody else in one line, without what could hide or turn something around.
pub fn clean(text: &str, most: usize) -> String {
    let mut clean = String::new();
    let mut count = 0;
    let visible = text.chars().map(|letter| {
        let is_hidden = letter.is_control()
            || matches!(
                letter,
                '\u{ad}'
                    | '\u{61c}'
                    | '\u{115f}'..='\u{1160}'
                    | '\u{180b}'..='\u{180f}'
                    | '\u{200b}'..='\u{200f}'
                    | '\u{2028}'..='\u{202e}'
                    | '\u{2060}'..='\u{206f}'
                    | '\u{3164}'
                    | '\u{feff}'
                    | '\u{ffa0}'
                    | '\u{fff0}'..='\u{fffb}'
                    | '\u{e0000}'..='\u{e0fff}'
            );
        if is_hidden { ' ' } else { letter }
    });
    let mut was_space = true;
    for letter in visible {
        let is_space = letter.is_whitespace();
        if is_space && was_space {
            continue;
        }
        if count == most {
            if is_space {
                was_space = true;
                continue;
            }
            clean.truncate(clean.trim_end().len());
            clean.push('…');
            return clean;
        }
        clean.push(if is_space { ' ' } else { letter });
        count += 1;
        was_space = is_space;
    }
    clean.truncate(clean.trim_end().len());
    clean
}

/// Whether the first version is newer. Numbers count as numbers, so 1.10 is newer than 1.9.
pub fn is_newer(version: &str, than: &str) -> bool {
    parts(version) > parts(than)
}

/// Zeros at the end say nothing: 1.0 is 1. After the numbers come the letters.
fn parts(version: &str) -> (Vec<u64>, String) {
    let version = version.trim();
    let version = version.strip_prefix(['v', 'V']).unwrap_or(version);
    let end = version.find(|letter: char| !letter.is_ascii_digit() && letter != '.');
    let (numbers, letters) = version.split_at(end.unwrap_or(version.len()));
    let numbers = numbers.split('.').filter(|part| !part.is_empty());
    let mut numbers: Vec<u64> = numbers
        .map(|part| part.parse().unwrap_or(u64::MAX))
        .collect();
    while numbers.last() == Some(&0) {
        numbers.pop();
    }
    (
        numbers,
        letters.trim_start_matches(['-', '.']).to_lowercase(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_texts_are_harmless() {
        for (text, most, expected) in [
            (" a\n\tb \u{202e}c\u{200b}", 9, "a b c"),
            ("\u{1b}[31mred", 9, "[31mred"),
            ("abcdefgh", 6, "abcdef…"),
            ("abc defgh", 4, "abc…"),
            ("abcdef  ", 6, "abcdef"),
            ("\u{feff}\u{e0041}", 9, ""),
            ("<b>&", 9, "<b>&"),
            ("Grüße", 5, "Grüße"),
        ] {
            assert_eq!(clean(text, most), expected);
        }
    }

    #[test]
    fn versions_have_an_order() {
        for (new, old) in [
            ("1.10", "1.9"),
            ("2", "1.9.9"),
            ("1.0.1", "1.0"),
            ("1-rw", "1-r"),
            ("1.1-r", "1-rwx"),
            ("v2", "1"),
        ] {
            assert!(is_newer(new, old), "{new} {old}");
            assert!(!is_newer(old, new), "{old} {new}");
        }
        for (one, other) in [("1", "1.0"), ("1.0.0-rw", "1-rw"), ("v1", "1"), ("", "0")] {
            assert!(
                !is_newer(one, other) && !is_newer(other, one),
                "{one} {other}"
            );
        }
    }

    #[test]
    fn kinds_are_written_like_in_the_list() {
        for kind in EntryKind::ALL {
            assert_eq!(serde_json::to_value(kind).unwrap(), kind.id());
        }
    }
}
