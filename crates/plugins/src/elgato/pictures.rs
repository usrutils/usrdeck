// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The ways in which plugins name a picture.

use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use crate::plugin::inside;

/// Manifests leave the ending out.
const ENDINGS: [&str; 7] = [".svg", "@2x.png", ".png", ".webp", ".jpg", ".jpeg", ".gif"];

/// A file of the plugin.
pub fn file(folder: &Path, name: &str) -> Option<String> {
    if name.is_empty() {
        return None;
    }
    let path = inside(folder, name)
        .filter(|path| path.is_file())
        .or_else(|| {
            ENDINGS
                .iter()
                .find_map(|ending| inside(folder, &format!("{name}{ending}")))
        })?;
    Some(path.to_string_lossy().into_owned())
}

/// A `data:` address, the text of an SVG, or a file of the plugin.
pub fn source(folder: &Path, image: &str) -> Option<String> {
    let image = image.trim();
    if image.starts_with("data:image/") {
        return Some(image.into());
    }
    if image.starts_with('<') {
        return Some(svg(image));
    }
    file(folder, image)
}

pub fn svg(text: &str) -> String {
    format!("data:image/svg+xml;base64,{}", STANDARD.encode(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_come_from_the_folder_only() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(file(folder, "Cargo.toml").is_some());
        assert!(file(folder, "/Cargo.toml").is_some());
        assert_eq!(file(folder, "../core/Cargo.toml"), None);
        assert_eq!(source(folder, "/etc/hostname"), None);
        assert!(
            source(folder, " <svg/>")
                .unwrap()
                .starts_with("data:image/svg+xml;base64,")
        );
        assert_eq!(source(folder, ""), None);
    }
}
