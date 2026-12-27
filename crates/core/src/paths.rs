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

/// `plugins/`, `widgets/` and `icons/`.
pub fn data() -> PathBuf {
    place("data", dirs::data_dir())
}

/// Logs and what was open last.
pub fn state() -> PathBuf {
    place("state", dirs::state_dir())
}

pub fn socket() -> PathBuf {
    place("run", dirs::runtime_dir()).join("usrdeckd.sock")
}
