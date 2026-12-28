// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Addresses of the files of a plugin.

use std::path::{Component, Path, PathBuf, Prefix};

/// The folder of a plugin, without links in its path.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new(folder: &Path) -> std::io::Result<Self> {
        Ok(Self(folder.canonicalize()?))
    }

    /// Whether the address is an existing file of the plugin.
    pub fn has(&self, address: &str) -> bool {
        path(address)
            .and_then(|path| path.canonicalize().ok())
            .is_some_and(|path| path.starts_with(&self.0))
    }
}

/// Of a file on a disk of this computer.
fn path(address: &str) -> Option<PathBuf> {
    let start = address.get(..8)?;
    if !start.eq_ignore_ascii_case("file:///") {
        return None;
    }
    let text = address[8..].split(['?', '#']).next()?;
    let mut bytes = Vec::new();
    let mut rest = text.bytes();
    while let Some(byte) = rest.next() {
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }
        let mut digit = || char::from(rest.next()?).to_digit(16);
        bytes.push((digit()? * 16 + digit()?) as u8);
    }
    let path = PathBuf::from(String::from_utf8(bytes).ok()?);
    let is_on_disk = matches!(
        path.components().next(),
        Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_))
    );
    is_on_disk.then_some(path)
}

/// The address of a file.
pub fn address(path: &Path) -> String {
    let text = path.to_string_lossy();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
    let mut address = String::from("file:///");
    for byte in text.bytes() {
        match byte {
            b'\\' => address.push('/'),
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b':' | b'-' | b'_' | b'.' | b'~' => {
                address.push(byte.into());
            }
            _ => address += &format!("%{byte:02X}"),
        }
    }
    address
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn only_files_of_the_plugin_are_open() {
        let name = format!("usrdeck web ä#%-{}", std::process::id());
        let home = std::env::temp_dir().join(name);
        let folder = home.join("a.sdPlugin");
        fs::create_dir_all(folder.join("ui")).unwrap();
        for file in ["a.sdPlugin/ui/index.html", "secret", "a.sdPlugin2"] {
            fs::write(home.join(file), "x").unwrap();
        }
        let own = Folder::new(&folder).unwrap();
        let page = address(&folder.join(r"ui\index.html"));
        assert!(!page.contains(' ') && !page.contains('#') && page.is_ascii());
        assert!(own.has(&page), "{page}");
        assert!(own.has(&format!("{page}?a=1#b")));
        let root = address(&folder);
        for other in [
            address(&home.join("secret")),
            address(&home.join("a.sdPlugin2")),
            format!("{root}/../secret"),
            format!("{root}/%2e%2e/secret"),
            format!("{root}/ui/missing"),
            format!("{root}/%"),
            "file://server/share/secret".into(),
            "https://example.org/".into(),
            "file:///".into(),
            String::new(),
            "äääää".into(),
        ] {
            assert!(!own.has(&other), "{other}");
        }
        fs::remove_dir_all(home).unwrap();
    }
}
