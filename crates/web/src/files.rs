// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! `usrdeck://widget/`: the files of a widget, and nothing outside of its folder.

use std::fs;
use std::path::{Path, PathBuf};

pub const SCHEME: &str = "usrdeck";
const MAX_FILE: u64 = 64 * 1024 * 1024;

pub enum Files {
    Folder(PathBuf),
    /// The three texts of a widget without a folder.
    Code {
        html: String,
        css: String,
        js: String,
    },
}

/// The beginning of all addresses of a page.
pub fn root(host: &str) -> String {
    format!("{SCHEME}://{host}/")
}

impl Files {
    /// `path` is the one of the address, as it is in there.
    pub fn read(&self, path: &str) -> Option<(Vec<u8>, &'static str)> {
        match self {
            Self::Folder(folder) => read(folder, path),
            Self::Code { html, css, js } => {
                let name = path.trim_start_matches('/');
                let text = match name {
                    "index.html" => page(html),
                    "style.css" => css.clone(),
                    "script.js" => js.clone(),
                    _ => return None,
                };
                Some((text.into_bytes(), kind(Path::new(name))))
            }
        }
    }
}

/// Adds the style and the script. Nothing before the text of the user gets a line of its own, so
/// that the lines in errors are right.
pub fn page(html: &str) -> String {
    const STYLE: &str = r#"<meta charset="utf-8"><link rel="stylesheet" href="style.css">"#;
    const RUN: &str = r#"<script src="script.js"></script>"#;
    let start = "<!doctype html>";
    let has_start = html
        .get(..start.len())
        .is_some_and(|own| own.eq_ignore_ascii_case(start));
    let rest = if has_start {
        &html[start.len()..]
    } else {
        html
    };
    format!("{start}{STYLE}{rest}\n{RUN}")
}

fn read(folder: &Path, path: &str) -> Option<(Vec<u8>, &'static str)> {
    let path = decoded(path)?;
    // On Windows this could be a disk, or a second stream of a file.
    if cfg!(windows) && path.contains(':') {
        return None;
    }
    let path = inside(folder, path.trim_start_matches(['/', '\\']))?;
    let info = path.metadata().ok()?;
    if !info.is_file() || info.len() > MAX_FILE {
        return None;
    }
    let kind = kind(&path);
    Some((fs::read(path).ok()?, kind))
}

/// A path in an address, without its `%20` and the like.
pub fn decoded(path: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(path.len());
    let mut rest = path.bytes();
    while let Some(byte) = rest.next() {
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }
        let mut digit = || char::from(rest.next()?).to_digit(16);
        bytes.push((digit()? * 16 + digit()?) as u8);
    }
    let text = String::from_utf8(bytes).ok()?;
    (!text.contains('\0')).then_some(text)
}

/// What a page may load, as a Content-Security-Policy.
pub fn rules(servers: &[String]) -> String {
    let mut from = String::from("usrdeck: data: blob:");
    for server in servers {
        // Without a port, a rule means only the usual one.
        for scheme in ["https", "http", "wss", "ws"] {
            from += &format!(" {scheme}://{server}");
        }
    }
    format!(
        "default-src 'unsafe-inline' 'unsafe-eval' {from}; \
         frame-src 'none'; object-src 'none'; form-action 'none'"
    )
}

fn inside(folder: &Path, name: &str) -> Option<PathBuf> {
    let folder = folder.canonicalize().ok()?;
    let path = folder.join(name).canonicalize().ok()?;
    path.starts_with(&folder).then_some(path)
}

pub fn kind(path: &Path) -> &'static str {
    let ending = path.extension().unwrap_or_default().to_ascii_lowercase();
    match ending.to_str().unwrap_or_default() {
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "avif" => "image/avif",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "txt" => "text/plain",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_line_of_the_user_stays_the_first_line() {
        let own = page("<!DOCTYPE html>\n<p>");
        assert!(own.starts_with("<!doctype html><meta"));
        assert_eq!(own.lines().nth(1), Some("<p>"));
        assert!(page("<p>ü").lines().next().unwrap().ends_with("<p>ü"));
        assert!(page("").contains("script.js"));
    }

    #[test]
    fn the_network_is_closed_unless_somebody_asks() {
        assert!(!rules(&[]).contains("http"));
        let some = rules(&["example.org".into()]);
        assert!(some.contains(" https://example.org "));
        assert!(!some.contains('*'));
    }

    #[test]
    fn files_stay_in_the_folder() {
        let place = std::env::temp_dir().join(format!("usrdeck-web-files-{}", std::process::id()));
        let folder = place.join("widget");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("widget.js"), "1").unwrap();
        std::fs::write(place.join("Cargo.toml"), "secret").unwrap();
        assert_eq!(read(&folder, "/widget.js").unwrap().1, "text/javascript");
        assert!(read(&folder, "/../Cargo.toml").is_none());
        assert!(read(&folder, "/%2e%2e/Cargo.toml").is_none());
        assert!(read(&folder, "//etc/hostname").is_none());
        assert!(read(&folder, "/").is_none());
        std::fs::remove_dir_all(&place).unwrap();
        assert_eq!(decoded("/a%20b%C3%A4").as_deref(), Some("/a bä"));
        for bad in ["%", "%0", "%zz", "%ff", "%00"] {
            assert_eq!(decoded(bad), None, "{bad}");
        }
    }
}
