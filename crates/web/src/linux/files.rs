// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! `usrdeck://widget/`: the files of a widget, and nothing outside of its folder.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use webkit6::glib::{self, Bytes};
use webkit6::soup::{MessageHeaders, MessageHeadersType};
use webkit6::{URISchemeRequest, URISchemeResponse, WebContext, WebView, gio};

pub const SCHEME: &str = "usrdeck";
/// The host of a page that has a process of its own.
pub const HOST: &str = "widget";
const MAX_FILE: u64 = 64 * 1024 * 1024;

pub enum Files {
    Folder(PathBuf),
    /// The three texts of a widget without a folder.
    Code {
        html: String,
        css: String,
        js: String,
    },
    Conditions(Conditions),
}

/// The scripts of conditions that share a process. Each has a host of its own, which makes them
/// strangers for the browser engine: none can read what belongs to another one.
#[derive(Clone, Default)]
pub struct Conditions(Rc<RefCell<Scripts>>);

#[derive(Default)]
struct Scripts {
    count: u64,
    /// By host, with the page that may read it.
    all: HashMap<String, (String, glib::WeakRef<WebView>)>,
}

impl Conditions {
    /// Returns the host for `allow`.
    pub fn add(&self, js: String) -> String {
        let mut scripts = self.0.borrow_mut();
        scripts.all.retain(|_, (_, view)| view.upgrade().is_some());
        scripts.count += 1;
        let host = format!("condition-{}", scripts.count);
        scripts.all.insert(host.clone(), (js, glib::WeakRef::new()));
        host
    }

    /// Only this page gets the script.
    pub fn allow(&self, host: &str, view: &WebView) {
        if let Some((_, own)) = self.0.borrow_mut().all.get_mut(host) {
            own.set(Some(view));
        }
    }

    fn read(&self, request: &URISchemeRequest) -> Option<(Vec<u8>, &'static str)> {
        let address = request.uri()?;
        let host = address.strip_prefix("usrdeck://")?.split('/').next()?;
        let scripts = self.0.borrow();
        let (js, view) = scripts.all.get(host)?;
        if request.web_view()? != view.upgrade()? {
            return None;
        }
        let text = match request.path()?.as_str() {
            "/index.html" => page(""),
            "/script.js" => js.clone(),
            "/style.css" => String::new(),
            _ => return None,
        };
        let name = request.path()?;
        Some((text.into_bytes(), kind(Path::new(name.as_str()))))
    }
}

/// The beginning of all addresses of a page.
pub fn root(host: &str) -> String {
    format!("{SCHEME}://{host}/")
}

/// `rules` is a Content-Security-Policy. The page has it already, but workers only look at the
/// headers of their own file.
pub fn serve(context: &WebContext, files: Files, rules: String) {
    context.register_uri_scheme(SCHEME, move |request| {
        let path = request.path().unwrap_or_default();
        let found = match &files {
            Files::Conditions(all) => all.read(request),
            _ => files.read(&path),
        };
        let Some((bytes, kind)) = found else {
            return refuse(request, &path);
        };
        let length = bytes.len() as i64;
        let stream = gio::MemoryInputStream::from_bytes(&Bytes::from_owned(bytes));
        let response = URISchemeResponse::new(&stream, length);
        response.set_content_type(kind);
        let headers = MessageHeaders::new(MessageHeadersType::Response);
        headers.append("Content-Security-Policy", &rules);
        response.set_http_headers(headers);
        request.finish_with_response(&response);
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

impl Files {
    fn read(&self, path: &str) -> Option<(Vec<u8>, &'static str)> {
        match self {
            Self::Folder(folder) => read(folder, path),
            Self::Conditions(_) => None,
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
fn page(html: &str) -> String {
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
    fn the_first_line_of_the_user_stays_the_first_line() {
        let own = page("<!DOCTYPE html>\n<p>");
        assert!(own.starts_with("<!doctype html><meta"));
        assert_eq!(own.lines().nth(1), Some("<p>"));
        assert!(page("<p>ü").lines().next().unwrap().ends_with("<p>ü"));
        assert!(page("").contains("script.js"));
    }

    #[test]
    fn files_stay_in_the_folder() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/linux");
        assert_eq!(read(&folder, "/widget.js").unwrap().1, "text/javascript");
        assert!(read(&folder, "/../Cargo.toml").is_none());
        assert!(read(&folder, "/%2e%2e/Cargo.toml").is_none());
        assert!(read(&folder, "//etc/hostname").is_none());
        assert!(read(&folder, "/").is_none());
    }
}
