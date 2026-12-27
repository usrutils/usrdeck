// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! `usrdeck://widget/`: the files of a widget, and nothing outside of its folder.

use std::fs;
use std::path::{Path, PathBuf};

use webkit6::glib::{self, Bytes};
use webkit6::{URISchemeRequest, URISchemeResponse, WebContext, gio};

pub const SCHEME: &str = "usrdeck";
pub const START: &str = "usrdeck://widget/index.html";
pub const ROOT: &str = "usrdeck://widget/";
const MAX_FILE: u64 = 64 * 1024 * 1024;

pub fn serve(context: &WebContext, folder: &Path) {
    let folder = folder.to_owned();
    context.register_uri_scheme(SCHEME, move |request| {
        let path = request.path().unwrap_or_default();
        match read(&folder, &path) {
            Some((bytes, kind)) => {
                let length = bytes.len() as i64;
                let stream = gio::MemoryInputStream::from_bytes(&Bytes::from_owned(bytes));
                let response = URISchemeResponse::new(&stream, length);
                response.set_content_type(kind);
                request.finish_with_response(&response);
            }
            None => refuse(request, &path),
        }
    });
    if let Some(security) = context.security_manager() {
        // Lets the page use fetch() for its own files.
        security.register_uri_scheme_as_cors_enabled(SCHEME);
    }
}

fn refuse(request: &URISchemeRequest, path: &str) {
    eprintln!("there is no file {path}");
    let mut error = glib::Error::new(gio::IOErrorEnum::NotFound, "There is no such file");
    request.finish_error(&mut error);
}

fn read(folder: &Path, path: &str) -> Option<(Vec<u8>, &'static str)> {
    let path = glib::Uri::unescape_string(path, None::<&str>)?;
    let path = inside(folder, path.trim_start_matches('/'))?;
    let info = path.metadata().ok()?;
    if !info.is_file() || info.len() > MAX_FILE {
        return None;
    }
    let kind = kind(&path);
    Some((fs::read(path).ok()?, kind))
}

fn inside(folder: &Path, name: &str) -> Option<PathBuf> {
    let folder = folder.canonicalize().ok()?;
    let path = folder.join(name).canonicalize().ok()?;
    path.starts_with(&folder).then_some(path)
}

fn kind(path: &Path) -> &'static str {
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
    fn files_stay_in_the_folder() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        assert_eq!(read(&folder, "/widget.js").unwrap().1, "text/javascript");
        assert!(read(&folder, "/../Cargo.toml").is_none());
        assert!(read(&folder, "/%2e%2e/Cargo.toml").is_none());
        assert!(read(&folder, "//etc/hostname").is_none());
        assert!(read(&folder, "/").is_none());
    }
}
