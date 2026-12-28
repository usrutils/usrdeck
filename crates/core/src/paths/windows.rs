// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Settings and profiles move with the user to other computers of a company, the rest stays.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use sha2::{Digest, Sha256};

/// Beside the program, if everything should stay together, such as on a USB stick.
const PORTABLE: &str = "usrdeck-data";

fn below(folder: Option<PathBuf>) -> PathBuf {
    let folder = folder.unwrap_or_else(std::env::temp_dir);
    folder.join("usrutils").join("usrdeck")
}

pub fn config() -> PathBuf {
    below(dirs::config_dir())
}

pub fn data() -> PathBuf {
    below(dirs::data_local_dir()).join("data")
}

pub fn state() -> PathBuf {
    below(dirs::data_local_dir()).join("state")
}

pub fn run() -> PathBuf {
    below(dirs::data_local_dir()).join("run")
}

pub fn portable() -> Option<PathBuf> {
    static FOLDER: OnceLock<Option<PathBuf>> = OnceLock::new();
    let find = || {
        let folder = std::env::current_exe().ok()?.with_file_name(PORTABLE);
        folder.is_dir().then_some(folder)
    };
    FOLDER.get_or_init(find).clone()
}

/// Pipes have no folders, and all users share the names. So the user is in it, and what makes a
/// second home different.
pub fn address(name: &str, home: Option<&Path>) -> PathBuf {
    let user = crate::windows::user().unwrap_or("unknown");
    let home = home.map_or(String::new(), |home| {
        // The same folder can be written in many ways.
        let home = std::path::absolute(home).unwrap_or_else(|_| home.into());
        let home = home.to_string_lossy().to_lowercase();
        let hash = Sha256::digest(home.trim_end_matches('\\').as_bytes());
        let hash = hash.iter().take(8).map(|byte| format!("{byte:02x}"));
        format!(".{}", hash.collect::<String>())
    });
    format!(r"\\.\pipe\usrutils.usrdeck.{user}{home}.{name}").into()
}
