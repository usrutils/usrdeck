// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Pictures of keys. They come from files of other people, so only known formats of a sane size
//! are kept, under a name that is made from their content.

use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use uuid::Uuid;

pub const LARGEST: u64 = 16 * 1024 * 1024;

pub struct Pictures {
    folder: PathBuf,
    pub notes: Vec<String>,
}

impl Pictures {
    pub fn new(folder: &Path) -> Self {
        Self {
            folder: folder.to_path_buf(),
            notes: Vec::new(),
        }
    }

    /// Saves a picture and returns its path.
    pub fn add(&mut self, bytes: &[u8]) -> Option<String> {
        let Some(extension) = kind(bytes) else {
            self.note("Left out pictures that are not PNG, JPEG, WebP or SVG.");
            return None;
        };
        if bytes.len() as u64 > LARGEST {
            self.note("Left out a picture with more than 16 MB.");
            return None;
        }
        let name = Uuid::new_v5(&Uuid::NAMESPACE_OID, bytes);
        let path = self.folder.join(format!("{name}.{extension}"));
        if !path.exists() {
            let saved = std::fs::create_dir_all(&self.folder)
                .map_err(|error| error.to_string())
                .and_then(|()| super::write_file(&path, bytes));
            if let Err(error) = saved {
                self.note(&format!("Could not save a picture: {error}"));
                return None;
            }
        }
        Some(path.to_string_lossy().into_owned())
    }

    pub fn add_address(&mut self, address: &str) -> Option<String> {
        let bytes = from_address(address);
        if bytes.is_none() {
            self.note("Left out a picture that cannot be read.");
        }
        self.add(&bytes?)
    }

    pub fn note(&mut self, note: &str) {
        self.notes.push(note.into());
    }
}

/// The extension for a picture, from its first bytes.
pub fn kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("jpg")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("webp")
    } else {
        let start = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]);
        let start = start.trim_start_matches('\u{feff}').trim_start();
        (start.starts_with('<') && start.contains("<svg")).then_some("svg")
    }
}

/// `data:image/png;base64,...`
pub fn to_address(bytes: &[u8]) -> Option<String> {
    let kind = match kind(bytes)? {
        "jpg" => "jpeg",
        "svg" => "svg+xml",
        kind => kind,
    };
    Some(format!(
        "data:image/{kind};base64,{}",
        STANDARD.encode(bytes)
    ))
}

fn from_address(address: &str) -> Option<Vec<u8>> {
    let (head, data) = address.strip_prefix("data:")?.split_once(',')?;
    if head.ends_with(";base64") {
        return STANDARD.decode(data.trim()).ok();
    }
    // SVG is also written as text with %23 for #.
    let mut bytes = Vec::with_capacity(data.len());
    let mut rest = data.as_bytes();
    while let [first, tail @ ..] = rest {
        rest = tail;
        if *first == b'%' {
            let digits = std::str::from_utf8(tail.get(..2)?).ok()?;
            bytes.push(u8::from_str_radix(digits, 16).ok()?);
            rest = &tail[2..];
        } else {
            bytes.push(*first);
        }
    }
    Some(bytes)
}

/// The bytes behind `Look::icon`. None for the name of an icon, such as `ph-bold:play`.
pub fn load(icon: &str) -> Option<Result<Vec<u8>, String>> {
    if icon.starts_with("data:") {
        return Some(from_address(icon).ok_or_else(|| "a picture cannot be read".into()));
    }
    let path = Path::new(icon);
    if !path.is_absolute() {
        return None;
    }
    Some(super::read_file(path, LARGEST).and_then(|bytes| {
        let known = kind(&bytes).is_some();
        known
            .then_some(bytes)
            .ok_or_else(|| format!("{icon} is not a picture that usrdeck knows"))
    }))
}
