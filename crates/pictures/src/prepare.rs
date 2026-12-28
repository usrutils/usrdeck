// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Brings a picture into the form in which it is kept.

use std::io::Cursor;

use image::codecs::webp::WebPEncoder;
use image::imageops::{self, FilterType};
use image::{
    DynamicImage, ExtendedColorType, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage,
};
use sha2::{Digest, Sha256};

/// Twice the widest touch strip, which is the one of the Stream Deck + XL.
const LONGEST: u32 = 2400;
/// Enough for a picture behind all keys, and more than twice the largest key.
const MOST_PIXELS: u64 = 1_500_000;
/// The height in which drawings are kept: twice the largest key with some reserve.
const DRAWING: u32 = 576;

/// For the original.
const MAX_SIDE: u32 = 20_000;
const MAX_MEMORY: u64 = 512 * 1024 * 1024;

pub struct Prepared {
    pub hash: String,
    /// WebP without losses.
    pub bytes: Vec<u8>,
}

/// The error is for people and goes on after "cannot use this picture: ".
pub fn prepare(bytes: &[u8]) -> Result<Prepared, String> {
    let start = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let mut image = if start.trim_ascii_start().starts_with(b"<") {
        std::str::from_utf8(start)
            .ok()
            .and_then(|text| usrdeck_render::draw_svg(text, LONGEST, DRAWING))
            .ok_or("the SVG is broken or too complicated")?
    } else {
        scale(decode(bytes)?)
    };
    for pixel in image.pixels_mut().filter(|pixel| pixel[3] == 0) {
        pixel.0 = [0; 4];
    }
    let (width, height) = image.dimensions();
    let mut encoded = Vec::new();
    WebPEncoder::new_lossless(&mut encoded)
        .encode(&image, width, height, ExtendedColorType::Rgba8)
        .map_err(|error| error.to_string())?;
    Ok(Prepared {
        hash: hash(&image),
        bytes: encoded,
    })
}

/// For other programs, which may not know WebP.
pub fn to_png(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut png = Cursor::new(Vec::new());
    decode(bytes)?
        .write_to(&mut png, ImageFormat::Png)
        .map_err(|error| error.to_string())?;
    Ok(png.into_inner())
}

/// Of the pixels, so another version of the encoder does not change it.
fn hash(image: &RgbaImage) -> String {
    let mut hash = Sha256::new();
    hash.update(image.width().to_le_bytes());
    hash.update(image.height().to_le_bytes());
    hash.update(image.as_raw());
    let bytes = hash.finalize();
    bytes[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(crate) fn decode(bytes: &[u8]) -> Result<DynamicImage, String> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_MEMORY);
    let mut reader = ImageReader::new(Cursor::new(bytes));
    reader.limits(limits);
    let reader = reader
        .with_guessed_format()
        .map_err(|error| error.to_string())?;
    if reader.format().is_none() {
        return Err("it is not a PNG, JPEG, WebP, GIF, BMP or SVG file".into());
    }
    // Of an animation, this is the first frame.
    let image = reader.into_decoder().and_then(|mut decoder| {
        let orientation = decoder.orientation()?;
        let mut image = DynamicImage::from_decoder(decoder)?;
        image.apply_orientation(orientation);
        Ok(image)
    });
    let image = image.map_err(|error| match error {
        image::ImageError::Limits(_) => "it is too large".into(),
        error => format!("the file is broken ({error})"),
    })?;
    if image.width() == 0 || image.height() == 0 {
        return Err("it is empty".into());
    }
    Ok(image)
}

fn scale(image: DynamicImage) -> RgbaImage {
    let image = image.into_rgba8();
    let (width, height) = image.dimensions();
    let pixels = u64::from(width) * u64::from(height);
    let part = (f64::from(LONGEST) / f64::from(width.max(height)))
        .min((MOST_PIXELS as f64 / pixels as f64).sqrt());
    by(image, part)
}

/// Any picture that a program shows only for a moment, with sides of at most `side`.
pub fn small(bytes: &[u8], side: u32) -> Result<RgbaImage, String> {
    let start = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    if !start.trim_ascii_start().starts_with(b"<") {
        return Ok(shrink(decode(bytes)?.into_rgba8(), side));
    }
    std::str::from_utf8(start)
        .ok()
        .and_then(|text| usrdeck_render::draw_svg(text, side, side))
        .ok_or_else(|| "the SVG is broken or too complicated".into())
}

/// Smaller pictures stay as they are.
pub fn shrink(image: RgbaImage, side: u32) -> RgbaImage {
    let longest = image.width().max(image.height()).max(1);
    by(image, f64::from(side) / f64::from(longest))
}

fn by(mut image: RgbaImage, part: f64) -> RgbaImage {
    let (width, height) = image.dimensions();
    if part >= 1. {
        return image;
    }
    let side = |side: u32| ((f64::from(side) * part) as u32).max(1);
    let (width, height) = (side(width), side(height));
    // Multiplied first, or the color of invisible pixels would shine through at the edges.
    for pixel in image.pixels_mut().filter(|pixel| pixel[3] < 255) {
        let alpha = u32::from(pixel[3]);
        for channel in 0..3 {
            pixel[channel] = ((u32::from(pixel[channel]) * alpha + 127) / 255) as u8;
        }
    }
    // Quick and rough down to three times the size, then with care.
    if image.width() > width * 3 && image.height() > height * 3 {
        image = imageops::thumbnail(&image, width * 3, height * 3);
    }
    let mut image = imageops::resize(&image, width, height, FilterType::Triangle);
    for pixel in image
        .pixels_mut()
        .filter(|pixel| (1..255).contains(&pixel[3]))
    {
        let alpha = u32::from(pixel[3]);
        for channel in 0..3 {
            let color = (u32::from(pixel[channel]) * 255 + alpha / 2) / alpha;
            pixel[channel] = color.min(255) as u8;
        }
    }
    image
}

#[cfg(test)]
pub mod tests {
    use image::Rgba;

    use super::*;

    pub fn encoded(image: &RgbaImage, format: ImageFormat) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        let image = DynamicImage::from(image.clone());
        let image = match format {
            ImageFormat::Jpeg => image.to_rgb8().into(),
            _ => image,
        };
        image.write_to(&mut bytes, format).unwrap();
        bytes.into_inner()
    }

    /// Red at the left, blue at the right.
    pub fn halves(width: u32, height: u32) -> RgbaImage {
        RgbaImage::from_fn(width, height, |x, _| match x < width / 2 {
            true => Rgba([255, 0, 0, 255]),
            false => Rgba([0, 0, 255, 255]),
        })
    }

    fn pixels(prepared: &Prepared) -> RgbaImage {
        let image = image::load_from_memory_with_format(&prepared.bytes, ImageFormat::WebP);
        image.unwrap().into_rgba8()
    }

    #[test]
    fn the_same_picture_has_the_same_name() {
        let image = halves(40, 20);
        let formats = [ImageFormat::Png, ImageFormat::Bmp, ImageFormat::WebP];
        let hashes = formats.map(|format| prepare(&encoded(&image, format)).unwrap().hash);
        assert!(hashes.iter().all(|hash| *hash == hashes[0]), "{hashes:?}");
        let other = prepare(&encoded(&halves(20, 40), ImageFormat::Png)).unwrap();
        assert_ne!(other.hash, hashes[0]);
        for format in [ImageFormat::Gif, ImageFormat::Jpeg] {
            let kept = prepare(&encoded(&image, format)).unwrap();
            assert_eq!(pixels(&kept).dimensions(), (40, 20), "{format:?}");
        }
    }

    #[test]
    fn large_pictures_get_smaller_once() {
        for (from, to) in [
            ((4800, 400), (2400, 200)),
            ((3000, 3000), (1224, 1224)),
            ((2400, 200), (2400, 200)),
        ] {
            let kept = prepare(&encoded(&halves(from.0, from.1), ImageFormat::Png)).unwrap();
            assert_eq!(pixels(&kept).dimensions(), to);
            assert_eq!(prepare(&kept.bytes).unwrap().hash, kept.hash);
            let image = pixels(&kept);
            assert_eq!(image.get_pixel(0, 0).0, [255, 0, 0, 255]);
            assert_eq!(image.get_pixel(to.0 - 1, 0).0, [0, 0, 255, 255]);
        }
    }

    #[test]
    fn invisible_pixels_do_not_shine_through() {
        let image = RgbaImage::from_fn(3000, 3000, |x, _| match x < 1500 {
            true => Rgba([0, 255, 0, 0]),
            false => Rgba([255, 255, 255, 255]),
        });
        let kept = pixels(&prepare(&encoded(&image, ImageFormat::Png)).unwrap());
        for pixel in kept.pixels() {
            let is_white = pixel.0[..3].iter().all(|channel| *channel > 250);
            assert!(pixel[3] == 0 || is_white, "{pixel:?}");
        }
    }

    #[test]
    fn photos_are_turned() {
        let jpeg = encoded(&halves(40, 20), ImageFormat::Jpeg);
        // An EXIF block with nothing but "turn it by 90 degrees" behind the start of the file.
        let exif = b"\xff\xe1\x00\x22Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
        let turned = [&jpeg[..2], exif, &jpeg[2..]].concat();
        let kept = prepare(&turned).unwrap();
        assert_eq!(pixels(&kept).dimensions(), (20, 40));
        let top = pixels(&kept).get_pixel(10, 2).0;
        assert!(top[0] > 200 && top[2] < 60, "{top:?}");
    }

    #[test]
    fn drawings_become_pixels() {
        let svg = |width: u32| {
            format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} 10"><rect width="5" height="10" fill="#f00"/></svg>"##
            )
        };
        let kept = prepare(svg(10).as_bytes()).unwrap();
        assert_eq!(pixels(&kept).dimensions(), (576, 576));
        let image = pixels(&kept);
        assert_eq!(image.get_pixel(10, 10).0, [255, 0, 0, 255]);
        assert_eq!(image.get_pixel(500, 10).0, [0; 4]);
        let wide = prepare(svg(80).as_bytes()).unwrap();
        assert_eq!(pixels(&wide).dimensions(), (2400, 300));
    }

    #[test]
    fn bad_files_are_refused() {
        let png = encoded(&halves(40, 20), ImageFormat::Png);
        for bad in [&b""[..], b"hello", b"<svg", b"<html/>", &png[..60]] {
            assert!(prepare(bad).is_err(), "{bad:?}");
        }
    }
}
