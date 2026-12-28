// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Measures what snow and rain cost, without a deck:
//! `cargo run --release -p usrdeck-render --example fall`
//!
//! It draws as many pictures a second as the daemon, compares them as the daemon does, and turns those
//! that changed into JPEG as for a deck.

use std::time::{Duration, Instant};

use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, RgbaImage, imageops};
use usrdeck_core::closed::Front;
use usrdeck_core::draw::Drawing;
use usrdeck_core::model::{DeckInfo, Look};
use usrdeck_core::sky::{Amount, Kind};
use usrdeck_render::fall::Fall;
use usrdeck_render::{Renderer, apply_look};

const STEPS: u32 = 600;

fn deck(name: &str, (columns, rows): (u8, u8), key: u32, strip: Option<(u32, u32)>) -> DeckInfo {
    DeckInfo {
        id: String::new(),
        name: name.into(),
        columns,
        rows,
        key_size: key,
        dials: 0,
        touch_keys: 0,
        strip,
        simulated: true,
    }
}

fn jpeg(picture: &RgbaImage) -> usize {
    let mut data = Vec::new();
    let picture = DynamicImage::ImageRgba8(picture.clone()).to_rgb8();
    let mut encoder = JpegEncoder::new_with_quality(&mut data, 90);
    encoder.encode_image(&picture).expect("it has a size");
    data.len()
}

/// The parts of the strip that changed, as far as they are 64 pixels apart.
fn changed(old: &RgbaImage, new: &RgbaImage) -> Vec<(u32, u32)> {
    let mut parts: Vec<(u32, u32)> = Vec::new();
    for block in 0..new.width() / 8 {
        let is_new = (0..new.height()).any(|y| {
            (block * 8..block * 8 + 8).any(|x| old.get_pixel(x, y) != new.get_pixel(x, y))
        });
        if is_new {
            match parts.last_mut() {
                Some(last) if block * 8 - last.1 <= 64 => last.1 = block * 8 + 8,
                _ => parts.push((block * 8, block * 8 + 8)),
            }
        }
    }
    parts
}

fn main() {
    let decks = [
        deck("Stream Deck +", (4, 2), 120, Some((800, 100))),
        deck("Stream Deck XL", (8, 4), 96, None),
        deck("Stream Deck + XL", (9, 4), 120, Some((1200, 100))),
    ];
    let mut renderer = Renderer::new();
    let look = Look {
        title: Some("Mute".into()),
        icon: Some("ph-bold:microphone-slash".into()),
        ..Look::default()
    };
    for deck in decks {
        let rate = if deck.keys() > 12 { 6. } else { 8. };
        let front = Front::new(&deck);
        let places: Vec<_> = front.keys.iter().chain(&front.strip).copied().collect();
        let grounds: Vec<RgbaImage> = places
            .iter()
            .map(|place| {
                let drawing = apply_look(Drawing::default(), &look, place.width, place.height);
                renderer.draw(&drawing, place.width, place.height)
            })
            .collect();
        for kind in [Kind::Snow, Kind::Rain] {
            for amount in [Amount::Little, Amount::Medium, Amount::Much] {
                let fall = Fall::new(kind, amount, &front);
                let mut old = grounds.clone();
                let (mut sent, mut bytes) = (0, 0);
                let (mut drawing, mut encoding) = (Duration::ZERO, Duration::ZERO);
                for step in 0..STEPS {
                    let start = Instant::now();
                    let marks = fall.marks(f64::from(step) / rate);
                    let grounds = places.iter().zip(&grounds);
                    let new: Vec<RgbaImage> = grounds
                        .map(|(place, ground)| {
                            let mut picture = ground.clone();
                            fall.lay_over(&mut picture, *place, &marks, 1.);
                            picture
                        })
                        .collect();
                    drawing += start.elapsed();
                    let start = Instant::now();
                    for (old, new) in old.iter().zip(&new).filter(|(old, new)| old != new) {
                        let parts = if new.width() > 200 {
                            changed(old, new)
                        } else {
                            vec![(0, new.width())]
                        };
                        for (left, right) in parts {
                            let (width, height) = (right - left, new.height());
                            let part = imageops::crop_imm(new, left, 0, width, height).to_image();
                            sent += 1;
                            bytes += jpeg(&part);
                        }
                    }
                    encoding += start.elapsed();
                    old = new;
                }
                let steps = STEPS as f32;
                println!(
                    "{:<17}{kind:?} {amount:<7}{:>5.1} pictures/s {:>6.0} kB/s, each step: \
                     {:>4.2} ms to draw, {:>5.2} ms to encode",
                    deck.name,
                    sent as f32 / steps * rate as f32,
                    bytes as f32 / steps * rate as f32 / 1000.,
                    drawing.as_secs_f32() * 1000. / steps,
                    encoding.as_secs_f32() * 1000. / steps,
                    amount = format!("{amount:?}"),
                );
            }
        }
    }
}
