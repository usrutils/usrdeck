// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Where usrdeck keeps its files.

use std::path::PathBuf;

/// `USRDECK_HOME` puts everything into one folder. Tests and a second daemon use it.
fn place(folder: &str, usual: Option<PathBuf>) -> PathBuf {
    if let Some(home) = std::env::var_os("USRDECK_HOME").filter(|home| !home.is_empty()) {
        return PathBuf::from(home).join(folder);
    }
    usual
        .unwrap_or_else(std::env::temp_dir)
        .join("usrutils/usrdeck")
}

/// `settings.toml` and `profiles/`.
pub fn config() -> PathBuf {
    place("config", dirs::config_dir())
}

/// `plugins/`, `widgets/`, `icons/` and `pictures/`.
pub fn data() -> PathBuf {
    place("data", dirs::data_dir())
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

/// Logs and what was open last.
pub fn state() -> PathBuf {
    place("state", dirs::state_dir())
}

pub fn socket() -> PathBuf {
    place("run", dirs::runtime_dir()).join("usrdeckd.sock")
}

#[cfg(test)]
mod tests {
    use super::*;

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
