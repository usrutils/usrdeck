// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Cover art. A player names an address, and any program can be a player, so only pictures
//! from https and from files are taken, and only up to a size.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use ureq::Agent;
use ureq::tls::TlsConfig;
use usrdeck_core::paths;

const LARGEST: u64 = 5 * 1024 * 1024;
const PATIENCE: Duration = Duration::from_secs(10);
/// About 20 MB at the usual size.
const KEPT: usize = 200;

#[derive(Debug, PartialEq)]
enum Source {
    Web(String),
    File(PathBuf),
}

fn source(address: &str) -> Option<Source> {
    if address.get(..8)?.eq_ignore_ascii_case("https://") {
        return Some(Source::Web(address.into()));
    }
    let path = address.strip_prefix("file://")?;
    // Other computers are not asked, so a host is only allowed when it is this one.
    let path = path.strip_prefix("localhost").unwrap_or(path);
    let path = PathBuf::from(std::ffi::OsString::from_vec(decode(path)?));
    path.is_absolute().then_some(Source::File(path))
}

/// Turns `%20` into a space.
fn decode(text: &str) -> Option<Vec<u8>> {
    let mut bytes = text.bytes();
    let mut decoded = Vec::with_capacity(text.len());
    while let Some(byte) = bytes.next() {
        if byte != b'%' {
            decoded.push(byte);
            continue;
        }
        let mut digit = || char::from(bytes.next()?).to_digit(16);
        decoded.push((digit()? * 16 + digit()?) as u8);
    }
    Some(decoded)
}

/// By the first bytes, because names and types can say anything.
fn is_picture(start: &[u8]) -> bool {
    start.starts_with(b"\x89PNG\r\n\x1a\n")
        || start.starts_with(b"\xff\xd8\xff")
        || start.starts_with(b"RIFF") && start.get(8..12) == Some(b"WEBP")
}

/// The path of the picture. This takes as long as the network does.
pub fn load(address: &str) -> Option<PathBuf> {
    match source(address)? {
        Source::File(path) => {
            let about = std::fs::metadata(&path).ok()?;
            if !about.is_file() || about.len() > LARGEST {
                return None;
            }
            let mut start = [0; 12];
            std::fs::File::open(&path)
                .ok()?
                .read_exact(&mut start)
                .ok()?;
            is_picture(&start).then_some(path)
        }
        Source::Web(address) => {
            let folder = paths::state().join("covers");
            let mut name = DefaultHasher::new();
            address.hash(&mut name);
            let path = folder.join(format!("{:016x}", name.finish()));
            if path.exists() {
                return Some(path);
            }
            let picture = fetch(&address)?;
            std::fs::create_dir_all(&folder).ok()?;
            // Written next to it first, so nobody reads half of a picture.
            let unfinished = path.with_extension("part");
            std::fs::write(&unfinished, picture).ok()?;
            std::fs::rename(&unfinished, &path).ok()?;
            clean(&folder, KEPT);
            Some(path)
        }
    }
}

fn fetch(address: &str) -> Option<Vec<u8>> {
    static AGENT: LazyLock<Agent> = LazyLock::new(|| {
        // The other one needs a C compiler and more than doubles the build. Covers are public.
        #[expect(
            deprecated,
            reason = "no post-quantum keys, and there is no secret here"
        )]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let tls = TlsConfig::builder()
            .unversioned_rustls_crypto_provider(provider)
            .build();
        Agent::config_builder()
            .tls_config(tls)
            // Also for the addresses that it is sent on to.
            .https_only(true)
            .max_redirects(3)
            .user_agent("usrdeck")
            .timeout_global(Some(PATIENCE))
            .build()
            .into()
    });
    let mut reply = AGENT.get(address).call().ok()?;
    let body = reply.body_mut().with_config().limit(LARGEST);
    let picture = body.read_to_vec().ok()?;
    is_picture(&picture).then_some(picture)
}

/// Deletes the oldest pictures.
fn clean(folder: &Path, keep: usize) {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut files: Vec<_> = files
        .filter_map(|file| Some((file.metadata().ok()?.modified().ok()?, file.path())))
        .collect();
    files.sort();
    let old = files.len().saturating_sub(keep);
    for (_, path) in files.into_iter().take(old) {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_and_files() {
        let web = "https://i.scdn.co/image/1";
        assert_eq!(source(web), Some(Source::Web(web.into())));
        let file = Some(Source::File("/tmp/a b.png".into()));
        assert_eq!(source("file:///tmp/a%20b.png"), file);
        assert_eq!(source("file://localhost/tmp/a b.png"), file);
        for bad in [
            "",
            "http://a.b/c.png",
            "file://server/c.png",
            "data:image/png,",
            "/tmp/a.png",
            "file:///%f",
        ] {
            assert_eq!(source(bad), None, "{bad}");
        }
    }

    #[test]
    fn only_pictures() {
        assert!(is_picture(b"\xff\xd8\xff\xe0 and more"));
        assert!(is_picture(b"RIFF\0\0\0\0WEBPVP8 "));
        assert!(!is_picture(b"<html><body>"));
        assert!(!is_picture(b"RIFF"));
        assert_eq!(load("file:///etc/passwd"), None);
        assert_eq!(load("file:///dev/zero"), None);
    }

    #[test]
    fn old_pictures_go() {
        let folder = std::env::temp_dir().join(format!("usrdeck-covers-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["a", "b", "c"] {
            std::fs::write(folder.join(name), name).unwrap();
            std::thread::sleep(Duration::from_millis(15));
        }
        clean(&folder, 2);
        assert!(!folder.join("a").exists() && folder.join("c").exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
