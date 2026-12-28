// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Icons of programs by their names, in the theme that every other theme is based on.

use std::fs;
use std::path::{Path, PathBuf};

/// The best size for a strip first.
const SIZES: [&str; 8] = [
    "128x128", "scalable", "96x96", "256x256", "64x64", "512x512", "48x48", "32x32",
];

/// Folders with `applications` and `icons` inside.
fn folders() -> Vec<PathBuf> {
    let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    let own = var("XDG_DATA_HOME").map(PathBuf::from);
    let own = own.or_else(|| Some(PathBuf::from(var("HOME")?).join(".local/share")));
    let all = var("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    own.into_iter()
        .chain(all.split(':').map(PathBuf::from))
        .collect()
}

/// A name, and not the way to some other file.
fn is_name(name: &str) -> bool {
    !name.is_empty() && !name.contains('/') && !name.starts_with('.')
}

pub fn find(name: &str) -> Option<PathBuf> {
    find_in(&folders(), name)
}

fn find_in(folders: &[PathBuf], name: &str) -> Option<PathBuf> {
    if !is_name(name) {
        return None;
    }
    let files = |folder: PathBuf| {
        let endings = ["png", "svg"].into_iter();
        endings.map(move |ending| folder.join(format!("{name}.{ending}")))
    };
    folders.iter().find_map(|folder| {
        let theme = folder.join("icons/hicolor");
        let sizes = SIZES.iter().map(|size| theme.join(size).join("apps"));
        let places = sizes.chain([folder.join("pixmaps")]);
        places.flat_map(files).find(|file| file.is_file())
    })
}

/// The icon in the desktop file of a program.
pub fn of_program(entry: &str) -> Option<PathBuf> {
    of_program_in(&folders(), entry)
}

fn of_program_in(folders: &[PathBuf], entry: &str) -> Option<PathBuf> {
    if !is_name(entry) {
        return None;
    }
    let name = format!("applications/{entry}.desktop");
    let text = folders
        .iter()
        .find_map(|folder| fs::read_to_string(folder.join(&name)).ok())?;
    let icon = text.lines().find_map(|line| line.strip_prefix("Icon="))?;
    let icon = icon.trim();
    if Path::new(icon).is_absolute() {
        return Some(icon.into());
    }
    find_in(folders, icon)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    #[test]
    fn an_icon_by_name_and_by_program() {
        let folder = Folder::new();
        let apps = folder.0.join("icons/hicolor/64x64/apps");
        fs::create_dir_all(&apps).unwrap();
        fs::create_dir_all(folder.0.join("applications")).unwrap();
        fs::write(apps.join("chat.png"), "").unwrap();
        let program = folder.0.join("applications/org.chat.desktop");
        fs::write(program, "[Desktop Entry]\nName=Chat\nIcon=chat\n").unwrap();
        let folders = [folder.0.clone()];
        let expected = Some(apps.join("chat.png"));
        assert_eq!(find_in(&folders, "chat"), expected);
        assert_eq!(of_program_in(&folders, "org.chat"), expected);
        for bad in ["", "mail", "../chat", ".chat"] {
            assert_eq!(find_in(&folders, bad), None);
            assert_eq!(of_program_in(&folders, bad), None);
        }
    }
}
