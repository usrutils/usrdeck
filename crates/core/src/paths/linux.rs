// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::path::{Path, PathBuf};

fn below(folder: Option<PathBuf>) -> PathBuf {
    folder
        .unwrap_or_else(std::env::temp_dir)
        .join("usrutils/usrdeck")
}

pub fn config() -> PathBuf {
    below(dirs::config_dir())
}

pub fn data() -> PathBuf {
    below(dirs::data_dir())
}

pub fn state() -> PathBuf {
    below(dirs::state_dir())
}

pub fn run() -> PathBuf {
    below(dirs::runtime_dir())
}

/// Packages belong to the system here, so there is no version with its files beside it.
pub fn portable() -> Option<PathBuf> {
    None
}

pub fn address(name: &str, home: Option<&Path>) -> PathBuf {
    let run = home.map_or_else(run, |home| home.join("run"));
    run.join(format!("{name}.sock"))
}
