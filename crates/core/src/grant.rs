// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What code of others may do, once the user allowed it. The answer of the user belongs to a
//! hash of the code, so changed code has to ask again. Grants are kept on this computer only,
//! never in a profile or an export.

use std::fmt::Write as _;
use std::path::Path;
use std::{fs, io};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::action::{ActionInfo, FieldKind};

/// The setting of a code item with the permissions it wants, as a list of names.
pub const WANTS: &str = "wants";
/// The only setting of a code item that its own page may change. It is not part of the hash.
pub const DATA: &str = "data";
/// A folder with more is not hashed, so its plugin gets nothing.
const MOST_BYTES: u64 = 64 * 1024 * 1024;
const MOST_FILES: usize = 5000;
const DEEPEST: usize = 16;

/// Written as `system` or `network:example.org`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Permission {
    /// The values of the system monitor.
    System,
    /// What plays, and control of it.
    Player,
    /// Volumes and mutes.
    Sound,
    Notify,
    /// The names of profiles and pages, and switching between them. Also slides and brightness.
    Deck,
    /// Acts like a hand on the deck: it starts what the user put there.
    Actions,
    /// Opens an address in the browser. Data can leave the computer in the address.
    Open,
    /// Profiles and settings. This is as much as `Commands`: a saved item can run a program.
    Profiles,
    Commands,
    /// `example.org`, `*.example.org` or `localhost:8080`
    Network(String),
    /// The API of the plugin with this id.
    Plugin(String),
}

impl Permission {
    /// The user has to be warned clearly: this gives away the whole account.
    pub fn is_dangerous(&self) -> bool {
        matches!(self, Self::Profiles | Self::Commands)
    }

    /// For the question to the user.
    pub fn text(&self) -> String {
        let text = match self {
            Self::System => "Read the values of this computer, such as load and temperatures",
            Self::Player => "See what plays, and control it",
            Self::Sound => "Read and change volumes and mutes",
            Self::Notify => "Show notifications",
            Self::Deck => {
                "See the names of profiles and pages, change page, slides and brightness, and \
                 make the whole deck flash. A routine can also see what is on the deck, \
                 clear places and change icons and titles"
            }
            Self::Actions => "Press keys and turn dials of the deck like you, and see when you do",
            Self::Open => "Open pages in your browser, and send data with their address",
            Self::Profiles => {
                "Read and change all profiles and settings. This way it can run any program, \
                 and read all addresses and passwords in your items"
            }
            Self::Commands => "Run any program as you. It can read and delete your files",
            Self::Network(server) => return format!("Talk to {server}"),
            Self::Plugin(id) if id == "discord" => {
                "Mute and deafen you in Discord, move you between voice channels, and see the \
                 names of the people in your call and who speaks. Together with a server it could \
                 send those names there"
            }
            Self::Plugin(id) if id == "weather" => {
                "See the weather at your place, but not where it is. Together with a server it could \
                 send the weather there, and somebody could guess your region from it"
            }
            Self::Plugin(id) => return format!("Use everything that the plugin {id} offers"),
        };
        text.into()
    }
}

impl std::fmt::Display for Permission {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(match self {
            Self::System => "system",
            Self::Player => "player",
            Self::Sound => "sound",
            Self::Notify => "notify",
            Self::Deck => "deck",
            Self::Actions => "actions",
            Self::Open => "open",
            Self::Profiles => "profiles",
            Self::Commands => "commands",
            Self::Network(server) => return write!(out, "network:{server}"),
            Self::Plugin(id) => return write!(out, "plugin:{id}"),
        })
    }
}

impl std::str::FromStr for Permission {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        Ok(match text {
            "system" => Self::System,
            "player" => Self::Player,
            "sound" => Self::Sound,
            "notify" => Self::Notify,
            "deck" => Self::Deck,
            "actions" => Self::Actions,
            "open" => Self::Open,
            "profiles" => Self::Profiles,
            "commands" => Self::Commands,
            _ => match text.split_once(':') {
                Some(("network", server)) if is_server(server) => Self::Network(server.into()),
                Some(("plugin", id)) if is_id(id) => Self::Plugin(id.into()),
                _ => return Err(format!("There is no permission {text:?}")),
            },
        })
    }
}

impl TryFrom<String> for Permission {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        text.parse()
    }
}

impl From<Permission> for String {
    fn from(permission: Permission) -> Self {
        permission.to_string()
    }
}

/// It ends up in a Content-Security-Policy and in front of the user, so nothing else gets in.
fn is_server(server: &str) -> bool {
    let (host, port) = server.split_once(':').unwrap_or((server, "1"));
    let host = host.strip_prefix("*.").unwrap_or(host);
    let is_label = |label: &str| {
        let is_fine = |letter: char| letter.is_ascii_alphanumeric() || letter == '-';
        !label.is_empty() && label.chars().all(is_fine)
    };
    host.len() <= 253
        && host.split('.').all(is_label)
        && port.parse::<u16>().is_ok_and(|port| port > 0)
}

fn is_id(id: &str) -> bool {
    let is_fine = |letter: char| letter.is_ascii_alphanumeric() || "-_.".contains(letter);
    !id.is_empty() && id.len() <= 200 && id.chars().all(is_fine)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SubjectKind {
    Item,
    Plugin,
    /// A script of `core::routine`.
    Routine,
}

/// Code that needs the word of the user, and what the user said.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeState {
    /// `Item::id`, `PluginInfo::id` or `Routine::id`
    pub subject: String,
    pub kind: SubjectKind,
    /// For people.
    pub name: String,
    /// Where the item is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Of the code as it is now. `Call::Grant` has to repeat it.
    pub hash: String,
    pub wants: Vec<Permission>,
    /// None: nobody allowed this code yet, or it changed since. An item does not run then.
    pub granted: Option<Vec<Permission>>,
}

/// Its settings are code. Such an item runs only after the user allowed it.
pub fn is_code(action: &ActionInfo) -> bool {
    let mut kinds = action.fields.iter().map(|field| &field.kind);
    kinds.any(|kind| matches!(kind, FieldKind::Code { .. }))
}

/// Names that do not exist are left out, so nobody can allow them.
pub fn wants_of(settings: &Value) -> Vec<Permission> {
    let list = settings.get(WANTS).and_then(Value::as_array);
    let names = list.into_iter().flatten().filter_map(Value::as_str);
    let mut wants: Vec<Permission> = names.filter_map(|name| name.parse().ok()).collect();
    wants.sort();
    wants.dedup();
    wants
}

/// Covers the id and all settings except `DATA`: the code, what it wants, and every other setting,
/// because the code may read an address or more code from it.
pub fn hash_item(id: &str, settings: &Value) -> String {
    let mut hash = Hasher::new("item");
    hash.add(id.as_bytes());
    let mut settings = settings.clone();
    if let Some(settings) = settings.as_object_mut() {
        settings.remove(DATA);
        if let Some(Value::Array(wants)) = settings.get_mut(WANTS) {
            // Another order is no other wish.
            wants.sort_by_key(Value::to_string);
            wants.dedup();
        }
    }
    hash.add_value(&settings);
    hash.finish()
}

/// Of a plugin: its id and all files in its folder. A link is an error, because what it points to
/// can change unseen.
pub fn hash_files(id: &str, folder: &Path) -> io::Result<String> {
    let mut files = Vec::new();
    list(folder, "", 0, &mut files)?;
    files.sort();
    let mut hash = Hasher::new("plugin");
    hash.add(id.as_bytes());
    let mut left = MOST_BYTES;
    for name in files {
        let path = folder.join(&name);
        let size = fs::symlink_metadata(&path)?.len();
        let too_large = || io::Error::other("the files are too large");
        left = left.checked_sub(size).ok_or_else(too_large)?;
        hash.add(name.as_bytes());
        hash.add(&fs::read(&path)?);
    }
    Ok(hash.finish())
}

fn list(folder: &Path, inside: &str, depth: usize, files: &mut Vec<String>) -> io::Result<()> {
    if depth > DEEPEST {
        return Err(io::Error::other("the folders are too deep"));
    }
    for entry in fs::read_dir(folder.join(inside))? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            return Err(io::Error::other("a file name is not UTF-8"));
        };
        let path = match inside {
            "" => name.to_owned(),
            _ => format!("{inside}/{name}"),
        };
        let kind = entry.file_type()?;
        if kind.is_dir() {
            list(folder, &path, depth + 1, files)?;
        } else if kind.is_file() {
            files.push(path);
        } else {
            return Err(io::Error::other(format!("{path} is not a plain file")));
        }
        if files.len() > MOST_FILES {
            return Err(io::Error::other("there are too many files"));
        }
    }
    Ok(())
}

/// Every part has its length in front, so nothing can move from one part into the next.
struct Hasher(Sha256);

impl Hasher {
    fn new(kind: &str) -> Self {
        let mut new = Self(Sha256::new());
        new.add(b"usrdeck grant 1");
        new.add(kind.as_bytes());
        new
    }

    fn add(&mut self, part: &[u8]) {
        self.0.update((part.len() as u64).to_le_bytes());
        self.0.update(part);
    }

    /// The same for the same content, whatever the order of the keys.
    fn add_value(&mut self, value: &Value) {
        match value {
            Value::Object(map) => {
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort();
                self.add(format!("object {}", keys.len()).as_bytes());
                for key in keys {
                    self.add(key.as_bytes());
                    self.add_value(&map[key]);
                }
            }
            Value::Array(list) => {
                self.add(format!("array {}", list.len()).as_bytes());
                for value in list {
                    self.add_value(value);
                }
            }
            plain => self.add(plain.to_string().as_bytes()),
        }
    }

    fn finish(self) -> String {
        let mut text = String::with_capacity(64);
        for byte in self.0.finalize() {
            let _ = write!(text, "{byte:02x}");
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn permissions_keep_their_names() {
        let good = "system player sound notify deck actions open profiles commands network:example.org \
            network:*.example.org network:localhost:8080 plugin:org.example.lights";
        for name in good.split_whitespace() {
            assert_eq!(name.parse::<Permission>().unwrap().to_string(), name);
        }
        let bad = "all network: network:* network:a.org;script-src network:a.org:0 \
            network:a.org/x network:a..org plugin: plugin:../x System";
        for name in bad.split_whitespace().chain(["", "network:a b"]) {
            assert!(name.parse::<Permission>().is_err(), "{name}");
        }
    }

    #[test]
    fn the_hash_follows_everything_except_data() {
        let settings = json!({"html": "a", "js": "b", "wants": ["system", "deck"], "data": 1});
        let hash = hash_item("i", &settings);
        let with = |key: &str, value: Value| {
            let mut settings = settings.clone();
            settings[key] = value;
            hash_item("i", &settings)
        };
        assert_eq!(with("data", json!({"js": "c"})), hash);
        assert_ne!(with("js", json!("c")), hash);
        assert_ne!(with("wants", json!(["system", "commands"])), hash);
        assert_eq!(with("wants", json!(["deck", "system", "deck"])), hash);
        assert_ne!(with("address", json!("https://example.org")), hash);
        assert_ne!(hash_item("other", &settings), hash);
        let moved = json!({"html": "ab", "js": "", "wants": ["system", "deck"]});
        assert_ne!(hash_item("i", &moved), hash);
        let turned = r#"{"wants":["system","deck"],"js":"b","html":"a"}"#;
        assert_eq!(hash_item("i", &serde_json::from_str(turned).unwrap()), hash);
    }

    #[test]
    fn a_changed_or_linked_file_changes_the_hash_of_a_plugin() {
        let folder = std::env::temp_dir().join(format!("usrdeck-grant-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("lib")).unwrap();
        fs::write(folder.join("plugin.toml"), "a").unwrap();
        fs::write(folder.join("lib/a.js"), "a").unwrap();
        let hash = hash_files("p", &folder).unwrap();
        assert_eq!(hash_files("p", &folder).unwrap(), hash);
        assert_ne!(hash_files("q", &folder).unwrap(), hash);
        fs::write(folder.join("lib/a.js"), "b").unwrap();
        assert_ne!(hash_files("p", &folder).unwrap(), hash);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/etc/hostname", folder.join("link")).unwrap();
            assert!(hash_files("p", &folder).is_err());
        }
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_question_about_discord_says_what_it_gives_away() {
        let text = |id: &str| Permission::Plugin(id.into()).text();
        assert!(text("discord").contains("names of the people"));
        assert!(text("discord").contains("send those names"));
        assert!(text("lights").contains("lights"));
    }

    #[test]
    fn the_question_about_the_weather_says_what_it_gives_away() {
        let text = Permission::Plugin("weather".into()).text();
        assert!(text.contains("not where it is") && text.contains("guess your region"));
    }

    #[test]
    fn unknown_wishes_cannot_be_allowed() {
        let settings = json!({"wants": ["system", "everything", 3, "system"]});
        assert_eq!(wants_of(&settings), [Permission::System]);
        assert!(wants_of(&json!({"wants": "system"})).is_empty());
    }
}
