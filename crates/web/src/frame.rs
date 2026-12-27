// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Turns what a page shows into PNG, and finds out whether it changed.

use std::hash::{DefaultHasher, Hasher};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use webkit6::gtk::gdk;
use webkit6::prelude::*;

#[derive(Default)]
pub struct Frames {
    last: Option<gdk::Texture>,
    pixels: u64,
}

impl Frames {
    /// As a `data:` address. None when it looks like the last one.
    pub fn next(&mut self, texture: gdk::Texture) -> Option<String> {
        if self.last.as_ref() == Some(&texture) {
            return None;
        }
        let mut downloader = gdk::TextureDownloader::new(&texture);
        downloader.set_format(gdk::MemoryFormat::R8g8b8a8);
        let (bytes, stride) = downloader.download_bytes();
        let (width, height) = (texture.width() as usize, texture.height() as usize);
        self.last = Some(texture);
        let mut hasher = DefaultHasher::new();
        hasher.write(&bytes);
        let pixels = hasher.finish();
        if pixels == self.pixels {
            return None;
        }
        self.pixels = pixels;
        match png(&bytes, width, height, stride) {
            Ok(png) => Some(format!("data:image/png;base64,{}", STANDARD.encode(png))),
            Err(error) => {
                eprintln!("a frame was not sent: {error}");
                None
            }
        }
    }

    /// Sends the next frame in any case.
    pub fn forget(&mut self) {
        *self = Self::default();
    }
}

fn png(
    bytes: &[u8],
    width: usize,
    height: usize,
    stride: usize,
) -> Result<Vec<u8>, png::EncodingError> {
    let mut rows = Vec::with_capacity(width * height * 4);
    for row in bytes.chunks(stride).take(height) {
        rows.extend_from_slice(&row[..width * 4]);
    }
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    encoder.write_header()?.write_image_data(&rows)?;
    Ok(png)
}
