// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Where usrdeck keeps its files.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

use std::path::{Path, PathBuf};

#[cfg(target_os = "linux")]
use linux as system;
#[cfg(windows)]
use windows as system;

/// `USRDECK_HOME` puts everything into one folder. Tests and a second daemon use it.
fn home() -> Option<PathBuf> {
    let home = std::env::var_os("USRDECK_HOME").filter(|home| !home.is_empty());
    home.map(PathBuf::from).or_else(system::portable)
}

fn place(folder: &str, usual: fn() -> PathBuf) -> PathBuf {
    home().map_or_else(usual, |home| home.join(folder))
}

/// `settings.toml` and `profiles/`.
pub fn config() -> PathBuf {
    place("config", system::config)
}

/// `plugins/`, `widgets/`, `icons/` and `pictures/`.
pub fn data() -> PathBuf {
    place("data", system::data)
}

/// The file of a picture of the user, from its name such as `image:0123456789abcdef0123456789abcdef`.
/// `usrdeck-pictures` puts it there. None: this is no such name.
pub fn picture(name: &str) -> Option<PathBuf> {
    let hash = name.strip_prefix("image:")?;
    let is_hash = hash.len() == 32
        && hash
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    is_hash.then(|| data().join("pictures").join(format!("{hash}.webp")))
}

/// Whether this names a file by its whole path, on Linux or on Windows. A profile can come from the
/// other system, so both count everywhere. An address and the name of an icon are no such path.
pub fn is_path(name: &str) -> bool {
    let is_drive = matches!(
        name.as_bytes(),
        [letter, b':', b'/' | b'\\', ..] if letter.is_ascii_alphabetic()
    );
    is_drive || name.starts_with(['/', '\\'])
}

/// Logs and what was open last.
pub fn state() -> PathBuf {
    place("state", system::state)
}

/// Locks, and on Linux the sockets.
pub fn run() -> PathBuf {
    place("run", system::run)
}

/// The address of `usrdeckd` for `local`. It is a file only on Linux.
pub fn socket() -> PathBuf {
    address("usrdeckd")
}

/// The same for a daemon with this `USRDECK_HOME`, for tests.
pub fn socket_in(home: &Path) -> PathBuf {
    system::address("usrdeckd", Some(home))
}

/// The address of the window of the editor.
pub fn window() -> PathBuf {
    address("usrdeck")
}

fn address(name: &str) -> PathBuf {
    system::address(name, home().as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_of_both_systems_are_paths() {
        for name in [
            "/a/b.png",
            "C:\\a\\b.png",
            "d:/b.png",
            "\\\\pc\\b.png",
            "//pc/b.png",
        ] {
            assert!(is_path(name), "{name}");
        }
        for name in [
            "",
            "ph-bold:play",
            "image:ab",
            "data:image/png",
            "https://a.b/",
            "c:",
            "b.png",
        ] {
            assert!(!is_path(name), "{name}");
        }
    }

    #[test]
    fn only_right_names_are_pictures() {
        let hash = "0123456789abcdef0123456789abcdef";
        let path = picture(&format!("image:{hash}")).unwrap();
        assert!(path.ends_with(format!("pictures/{hash}.webp")));
        let upper = format!("image:{}", hash.to_uppercase());
        for name in ["", "image:", "image:../x", "ph:play", hash, upper.as_str()] {
            assert_eq!(picture(name), None, "{name}");
        }
    }
}
