// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Pictures from files, `data:` addresses and the collection of the user, in the size in which they are drawn.

use std::borrow::Cow;
use std::fs::{self, File};
use std::hash::{BuildHasher, RandomState};
use std::io::{Cursor, Read};
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use base64::Engine;
use base64::alphabet::STANDARD;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use image::imageops::{self, FilterType};
use image::{DynamicImage, ImageReader, Limits, RgbaImage};

use crate::cache::Cache;
use crate::canvas::Picture;
use crate::svg::{self, Fit};

const MAX_BYTES: u64 = 32 * 1024 * 1024;
const MAX_SIDE: u32 = 8192;
const MAX_MEMORY: u64 = 256 * 1024 * 1024;
const MAX_CACHE: usize = 48 * 1024 * 1024;
/// What an entry takes when there is no picture in it.
const ENTRY: usize = 256;

/// Whole pictures that are kept because somebody wants them in one size after the other.
const MOST_WHOLE: usize = 4;
const LARGEST_WHOLE: usize = 16 * 1024 * 1024;

pub struct Pictures {
    cache: Cache<Key, Option<Arc<Picture>>>,
    /// Those that were read last, the newest at the end. Some only by name.
    whole: Vec<(Source, Option<Whole>)>,
    hasher: RandomState,
}

struct Whole {
    image: DynamicImage,
    /// It is good enough up to this size.
    side: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Source {
    /// Of the path or the whole `data:` address, which can be long.
    hash: u64,
    length: usize,
    /// So that a changed file is read again.
    changed: Option<(u64, SystemTime)>,
}

type Key = (Source, (u32, u32));

impl Pictures {
    pub fn new() -> Self {
        Self {
            cache: Cache::new(MAX_CACHE),
            whole: Vec::new(),
            hasher: RandomState::new(),
        }
    }

    pub fn get(&mut self, source: &str, width: u32, height: u32) -> Option<Arc<Picture>> {
        let own = usrdeck_core::paths::picture(source);
        let source = own.as_ref().map_or(Some(source), |path| path.to_str())?;
        let is_data = source.starts_with("data:");
        let changed = if is_data {
            None
        } else {
            let info = fs::metadata(source).ok()?;
            Some((info.len(), info.modified().ok()?))
        };
        let name = Source {
            hash: self.hasher.hash_one(source),
            length: source.len(),
            changed,
        };
        let key = (name, (width, height));
        if let Some(picture) = self.cache.get(&key) {
            return picture;
        }
        let picture = self.read(name, source, width, height).map(Arc::new);
        let size = picture.as_ref().map_or(0, |picture| picture.pixels.len());
        self.cache.insert(key, picture.clone(), size + ENTRY);
        picture
    }
}

impl Pictures {
    fn read(&mut self, name: Source, source: &str, width: u32, height: u32) -> Option<Picture> {
        let known = self.whole.iter().position(|(known, _)| *known == name);
        let known = known.map(|at| self.whole.remove(at));
        let is_known = known.is_some();
        if let Some((_, Some(whole))) = known
            && width.max(height) <= whole.side
        {
            let picture = fitted(&whole.image, width, height, Fit::Cover);
            self.whole.push((name, Some(whole)));
            return picture;
        }
        let bytes = if source.starts_with("data:") {
            from_address(source).map(Cow::into_owned)
        } else {
            from_file(Path::new(source))
        }?;
        if is_svg(&bytes) {
            return decode(&bytes, width, height, Fit::Cover);
        }
        let image = decode_pixels(&bytes)?;
        let picture = fitted(&image, width, height, Fit::Cover);
        // Most pictures only ever have one size.
        let whole = is_known.then(|| Whole::new(image, width.max(height)));
        let whole = whole.filter(|whole| whole.image.as_bytes().len() <= LARGEST_WHOLE);
        if self.whole.len() >= MOST_WHOLE {
            self.whole.remove(0);
        }
        self.whole.push((name, whole));
        picture
    }
}

impl Whole {
    /// Three times as large as it is drawn, it still looks the same, see `resize`. A little more
    /// is there for pictures that grow.
    fn new(image: DynamicImage, side: u32) -> Self {
        let scale = f64::from(side) * 4. / f64::from(image.width().min(image.height()));
        if scale >= 1. {
            return Self {
                image,
                side: u32::MAX,
            };
        }
        let part = |side: u32| (f64::from(side) * scale).ceil() as u32;
        Self {
            image: image.thumbnail_exact(part(image.width()), part(image.height())),
            side: side + side / 3,
        }
    }
}

/// None for folders, devices and everything else that is no plain file, or too big.
pub fn from_file(path: &Path) -> Option<Vec<u8>> {
    // Opening a pipe would wait for the other end.
    let is_file = |info: fs::Metadata| info.is_file() && info.len() <= MAX_BYTES;
    if !path.is_absolute() || !is_file(fs::metadata(path).ok()?) {
        return None;
    }
    let mut bytes = Vec::new();
    let file = File::open(path).ok()?;
    file.take(MAX_BYTES).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

fn from_address(address: &str) -> Option<Cow<'_, [u8]>> {
    let (kind, data) = address.strip_prefix("data:")?.split_once(',')?;
    if data.len() as u64 > MAX_BYTES {
        return None;
    }
    let bytes = without_percent(data.as_bytes());
    if !kind.trim_end().to_ascii_lowercase().ends_with(";base64") {
        return Some(bytes);
    }
    let config = GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::Indifferent)
        .with_decode_allow_trailing_bits(true);
    let engine = GeneralPurpose::new(&STANDARD, config);
    if bytes.iter().any(u8::is_ascii_whitespace) {
        let mut bytes = bytes.into_owned();
        bytes.retain(|byte| !byte.is_ascii_whitespace());
        return engine.decode(bytes).ok().map(Cow::Owned);
    }
    engine.decode(&bytes).ok().map(Cow::Owned)
}

/// `%20` becomes a space. Plugins also send drawings as they are, with `%` in them.
fn without_percent(text: &[u8]) -> Cow<'_, [u8]> {
    if !text.contains(&b'%') {
        return Cow::Borrowed(text);
    }
    let digit = |at: usize| char::from(*text.get(at)?).to_digit(16);
    let mut bytes = Vec::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        let value = match (digit(at + 1), digit(at + 2)) {
            (Some(high), Some(low)) if text[at] == b'%' => Some((high * 16 + low) as u8),
            _ => None,
        };
        bytes.push(value.unwrap_or(text[at]));
        at += if value.is_some() { 3 } else { 1 };
    }
    Cow::Owned(bytes)
}

pub fn decode(bytes: &[u8], width: u32, height: u32, fit: Fit) -> Option<Picture> {
    if is_svg(bytes) {
        return svg::draw(std::str::from_utf8(bytes).ok()?, width, height, fit);
    }
    fitted(&decode_pixels(bytes)?, width, height, fit)
}

fn is_svg(bytes: &[u8]) -> bool {
    let start = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    start.trim_ascii_start().starts_with(b"<")
}

fn fitted(image: &DynamicImage, width: u32, height: u32, fit: Fit) -> Option<Picture> {
    let scale = (
        f64::from(width) / f64::from(image.width()),
        f64::from(height) / f64::from(image.height()),
    );
    let part = |side: u32, scale: f64| ((f64::from(side) * scale).round() as u32).max(1);
    match fit {
        Fit::Cover => {
            let scale = scale.0.max(scale.1);
            let cut_width = part(width, 1. / scale).min(image.width());
            let cut_height = part(height, 1. / scale).min(image.height());
            let x = (image.width() - cut_width) / 2;
            let y = (image.height() - cut_height) / 2;
            let image = image.crop_imm(x, y, cut_width, cut_height);
            Some(resize(&image, width, height))
        }
        Fit::Inside => {
            let scale = scale.0.min(scale.1);
            let size = (
                part(image.width(), scale).min(width),
                part(image.height(), scale).min(height),
            );
            let small = resize(image, size.0, size.1);
            let small = RgbaImage::from_raw(size.0, size.1, small.pixels)?;
            let mut whole = RgbaImage::new(width, height);
            let x = i64::from((width - size.0) / 2);
            let y = i64::from((height - size.1) / 2);
            imageops::replace(&mut whole, &small, x, y);
            Some(Picture {
                width,
                height,
                pixels: whole.into_raw(),
            })
        }
    }
}

pub fn decode_pixels(bytes: &[u8]) -> Option<DynamicImage> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_MEMORY);
    let mut reader = ImageReader::new(Cursor::new(bytes));
    reader.limits(limits);
    let image = reader.with_guessed_format().ok()?.decode().ok()?;
    (image.width() > 0 && image.height() > 0).then_some(image)
}

fn resize(image: &DynamicImage, width: u32, height: u32) -> Picture {
    // Quick and rough down to three times the size, then with care.
    let rough = (width.saturating_mul(3), height.saturating_mul(3));
    let small = (image.width() > rough.0 && image.height() > rough.1)
        .then(|| image.thumbnail_exact(rough.0, rough.1));
    let image = small.as_ref().unwrap_or(image).to_rgba8();
    let size = image.dimensions();
    // Multiplied first, or the color of invisible pixels would shine through at the edges.
    let picture = multiply(size, image.into_raw());
    if size == (width, height) {
        return picture;
    }
    let image = RgbaImage::from_raw(size.0, size.1, picture.pixels).unwrap_or_default();
    let filter = if size.0 > width {
        FilterType::Triangle
    } else {
        FilterType::CatmullRom
    };
    let mut pixels = imageops::resize(&image, width, height, filter).into_raw();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        // The filter for larger pictures can go too far.
        for channel in 0..3 {
            pixel[channel] = pixel[channel].min(pixel[3]);
        }
    }
    Picture {
        width,
        height,
        pixels,
    }
}

/// Back to plain RGBA.
pub fn divide(mut pixels: Vec<u8>) -> Vec<u8> {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        if alpha > 0 && alpha < 255 {
            for channel in &mut pixel[..3] {
                *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    pixels
}

/// From plain RGBA.
pub fn multiply((width, height): (u32, u32), mut pixels: Vec<u8>) -> Picture {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        if alpha < 255 {
            for channel in &mut pixel[..3] {
                *channel = ((u32::from(*channel) * alpha + 127) / 255) as u8;
            }
        }
    }
    Picture {
        width,
        height,
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        let read = |text| from_address(text).map(Cow::into_owned);
        assert_eq!(read("data:image/png;base64,QUJD"), Some(b"ABC".to_vec()));
        assert_eq!(read("data:image/png;base64,QU\nI"), Some(b"AB".to_vec()));
        assert_eq!(read("data:image/png;base64,QUI%3D"), Some(b"AB".to_vec()));
        assert_eq!(read("data:,a%20b%"), Some(b"a b%".to_vec()));
        assert_eq!(read("data:,100%"), Some(b"100%".to_vec()));
        assert_eq!(read("data:image/png;base64,***"), None);
        assert_eq!(read("data:"), None);
    }

    #[test]
    fn only_plain_files() {
        assert!(from_file(Path::new("/dev/zero")).is_none());
        assert!(from_file(Path::new("/")).is_none());
        assert!(from_file(Path::new("Cargo.toml")).is_none());
    }

    #[test]
    fn broken_pictures() {
        assert!(decode(b"", 10, 10, Fit::Cover).is_none());
        assert!(decode(b"\x89PNG\r\n\x1a\nnothing", 10, 10, Fit::Cover).is_none());
    }

    #[test]
    fn a_picture_in_many_sizes_is_read_twice_at_most() {
        let mut png = Cursor::new(Vec::new());
        let image = RgbaImage::from_pixel(40, 40, image::Rgba([9, 80, 7, 255]));
        image.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let text = base64::engine::general_purpose::STANDARD.encode(png.into_inner());
        let source = format!("data:image/png;base64,{text}");
        let mut pictures = Pictures::new();
        for side in [10, 20, 30] {
            let picture = pictures.get(&source, side, side).unwrap();
            assert_eq!((picture.width, picture.pixels[1]), (side, 80));
            assert_eq!(pictures.whole.len(), 1);
            assert_eq!(pictures.whole[0].1.is_some(), side > 10);
        }
    }

    #[test]
    fn pictures_keep_their_shape() {
        // Red, green and blue side by side. A square shows only the green one.
        let mut image = RgbaImage::new(90, 30);
        for (x, _, pixel) in image.enumerate_pixels_mut() {
            pixel.0 = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]][x as usize / 30];
        }
        let mut png = Cursor::new(Vec::new());
        image.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let png = png.into_inner();
        for side in [7, 30, 50] {
            let picture = decode(&png, side, side, Fit::Cover).unwrap();
            for pixel in picture.pixels.as_chunks::<4>().0 {
                assert_eq!(*pixel, [0, 255, 0, 255], "{side}");
            }
        }
        let picture = decode(&png, 30, 30, Fit::Inside).unwrap();
        assert_eq!(picture.pixels[..4], [0; 4]);
        assert_eq!(picture.pixels[15 * 30 * 4..][..4], [255, 0, 0, 255]);
    }
}
