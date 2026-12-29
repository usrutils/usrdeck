// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Cover art. A player names an address, and any program can be a player, so only pictures
//! from https and from files are taken, and only up to a size.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ureq::Agent;
use ureq::tls::TlsConfig;
use usrdeck_core::paths;

use super::bus::Track;
use super::tones::Tones;

/// Spotify's DJ speaks between the songs and has no cover that says so. This one is our own.
static DJ: LazyLock<String> = LazyLock::new(|| {
    let picture = STANDARD.encode(include_str!("dj.svg"));
    format!("data:image/svg+xml;base64,{picture}")
});

/// The cover of a track that needs none from its player.
pub fn own(track: &Track) -> Option<&'static str> {
    let is = |text: &str, name: &str| text.trim().eq_ignore_ascii_case(name);
    let is_dj =
        is(&track.title, "Up Next") || track.artist.split(',').any(|artist| is(artist, "DJ Ben"));
    is_dj.then_some(DJ.as_str())
}

/// True for what `own` gives.
pub fn is_own(source: &str) -> bool {
    source == DJ.as_str()
}

const LARGEST: u64 = 5 * 1024 * 1024;
/// Larger covers would be slow for a page.
const LARGEST_ADDRESS: u64 = 400 * 1024;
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
    let path = to_path(decode(path)?)?;
    path.is_absolute().then_some(Source::File(path))
}

#[cfg(target_os = "linux")]
fn to_path(bytes: Vec<u8>) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    Some(std::ffi::OsString::from_vec(bytes).into())
}

/// The drive comes after a slash.
#[cfg(target_os = "windows")]
fn to_path(bytes: Vec<u8>) -> Option<PathBuf> {
    let path = String::from_utf8(bytes).ok()?;
    Some(path.strip_prefix('/')?.into())
}

/// Keeps a picture that a player gave instead of an address. The answer is its address.
#[cfg(target_os = "windows")]
pub fn keep(picture: &[u8]) -> Option<String> {
    let png;
    let picture = match picture.starts_with(b"BM") {
        true => {
            png = to_png(picture)?;
            png.as_slice()
        }
        false => picture,
    };
    if picture.len() as u64 > LARGEST || !is_picture(picture) {
        return None;
    }
    let path = place_of(&picture);
    if !path.exists() {
        save(&path, picture)?;
    }
    let path = path.to_str()?.replace('%', "%25").replace('\\', "/");
    Some(format!("file:///{path}"))
}

/// The media player of Windows only has bitmaps, which are large and which pages cannot show.
#[cfg(target_os = "windows")]
fn to_png(bitmap: &[u8]) -> Option<Vec<u8>> {
    use image::{ImageFormat, ImageReader, Limits};
    use std::io::Cursor;

    let mut reader = ImageReader::with_format(Cursor::new(bitmap), ImageFormat::Bmp);
    let mut limits = Limits::default();
    // The file is small, but it can say anything about its size.
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    reader.limits(limits);
    let mut png = Cursor::new(Vec::new());
    let picture = reader.decode().ok()?;
    picture.write_to(&mut png, ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

fn place_of(what: &impl Hash) -> PathBuf {
    let mut name = DefaultHasher::new();
    what.hash(&mut name);
    let folder = paths::state().join("covers");
    folder.join(format!("{:016x}", name.finish()))
}

fn save(path: &Path, picture: &[u8]) -> Option<()> {
    let folder = path.parent()?;
    std::fs::create_dir_all(folder).ok()?;
    // Written next to it first, so nobody reads half of a picture.
    let unfinished = path.with_extension("part");
    std::fs::write(&unfinished, picture).ok()?;
    std::fs::rename(&unfinished, path).ok()?;
    clean(folder, KEPT);
    Some(())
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
            let path = place_of(&address);
            if path.exists() {
                return Some(path);
            }
            save(&path, &fetch(&address)?)?;
            Some(path)
        }
    }
}

/// The path as text, and the colors of the picture.
pub fn with_tones(address: &str) -> Option<(String, Option<Tones>)> {
    let path = load(address)?;
    let tones = Tones::of_file(&path);
    Some((path.to_string_lossy().into_owned(), tones))
}

/// For a page, which cannot read files. None when it is too large.
pub fn as_address(path: &Path) -> Option<String> {
    if std::fs::metadata(path).ok()?.len() > LARGEST_ADDRESS {
        return None;
    }
    let picture = std::fs::read(path).ok()?;
    let kind = match picture.first()? {
        0x89 => "png",
        0xff => "jpeg",
        _ => "webp",
    };
    Some(format!(
        "data:image/{kind};base64,{}",
        STANDARD.encode(picture)
    ))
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
    use crate::pen::{Pen, area, tests::save};

    #[test]
    fn the_dj_has_an_own_cover() {
        let own = |title: &str, artist: &str| {
            let track = Track {
                title: title.into(),
                artist: artist.into(),
                ..Track::default()
            };
            own(&track).is_some()
        };
        assert!(own("Up Next", "") && own(" up next ", "Anybody"));
        assert!(own("Song", "DJ Ben") && own("Song", "Somebody, dj ben , Another"));
        assert!(!own("Up Next Week", "DJ Benny") && !own("DJ Ben", "Up Next") && !own("", ""));
        for side in [64, 84, 100, 120] {
            let mut pen = Pen::new(side, side);
            pen.image(area(0.0, 0.0, pen.width, pen.height), DJ.clone(), 6.0);
            let drawing = pen.finish();
            save(&drawing, "dj", side, side);
            let picture = usrdeck_render::Renderer::new().draw(&drawing, side, side);
            // The middle is bright and the edge is dark.
            let light = |x: u32| picture.get_pixel(x, side / 2).0[1];
            assert!(light(side / 2) > 90 && light(1) < 60);
        }
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn bitmaps_become_png() {
        use image::{ImageFormat, Rgb, RgbImage};

        let red = RgbImage::from_pixel(5, 3, Rgb([200, 0, 0]));
        let mut bitmap = std::io::Cursor::new(Vec::new());
        red.write_to(&mut bitmap, ImageFormat::Bmp).unwrap();
        let png = to_png(bitmap.get_ref()).unwrap();
        assert!(is_picture(&png));
        let again = image::load_from_memory(&png).unwrap();
        assert_eq!(again.to_rgb8(), red);
        // Larger than its file, and nothing of a picture.
        let mut large = bitmap.into_inner();
        large[18..22].copy_from_slice(&60_000_u32.to_le_bytes());
        assert_eq!(to_png(&large), None);
        assert_eq!(to_png(b"BM"), None);
    }

    #[test]
    fn only_https_and_files() {
        let web = "https://i.scdn.co/image/1";
        assert_eq!(source(web), Some(Source::Web(web.into())));
        let root = if cfg!(windows) { "C:/" } else { "/" };
        let file = Some(Source::File(format!("{root}tmp/a b.png").into()));
        let address = format!("/{root}tmp/a%20b.png").replace("//", "/");
        assert_eq!(source(&format!("file://{address}")), file);
        assert_eq!(source(&format!("file://localhost{address}")), file);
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
