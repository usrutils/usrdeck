// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! One picture over a whole deck.

use image::imageops::{self, FilterType};
use image::{Rgba, RgbaImage};
use usrdeck_core::closed::{Front, Place};

/// The picture in the size of the deck. It fills all of it, so the edges of a picture with another
/// shape are cut off. The result never has transparent pixels.
pub fn spread(picture: &RgbaImage, front: &Front) -> RgbaImage {
    let (width, height) = (front.width, front.height);
    let mut whole = RgbaImage::from_pixel(width, height, Rgba([0, 0, 0, 255]));
    let (own_width, own_height) = picture.dimensions();
    if [width, height, own_width, own_height].contains(&0) {
        return whole;
    }
    let part = |own: u32, wanted: u32, scale: f64| {
        let part = (f64::from(wanted) / scale).round() as u32;
        part.clamp(1, own)
    };
    let scale =
        (f64::from(width) / f64::from(own_width)).max(f64::from(height) / f64::from(own_height));
    let (cut_width, cut_height) = (
        part(own_width, width, scale),
        part(own_height, height, scale),
    );
    let middle = imageops::crop_imm(
        picture,
        (own_width - cut_width) / 2,
        (own_height - cut_height) / 2,
        cut_width,
        cut_height,
    );
    let scaled = imageops::resize(&middle.to_image(), width, height, FilterType::Triangle);
    imageops::overlay(&mut whole, &scaled, 0, 0);
    whole
}

/// What a key or the strip shows of it.
pub fn part_of(whole: &RgbaImage, place: Place) -> RgbaImage {
    imageops::crop_imm(whole, place.x, place.y, place.width, place.height).to_image()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_fills_everything_and_stays_in_the_middle() {
        let front = Front {
            width: 80,
            height: 50,
            keys: Vec::new(),
            strip: None,
        };
        let mark = Rgba([200, 0, 0, 255]);
        for (width, height) in [(300, 50), (40, 900), (8, 5), (1, 1)] {
            let mut picture = RgbaImage::from_pixel(width, height, mark);
            // The edges that do not fit.
            if width == 300 {
                (0..height).for_each(|y| picture.put_pixel(0, y, Rgba([0, 9, 0, 255])));
            }
            let whole = spread(&picture, &front);
            assert_eq!(whole.dimensions(), (80, 50));
            assert!(whole.pixels().all(|pixel| *pixel == mark), "{width}");
        }
        let clear = spread(&RgbaImage::new(10, 10), &front);
        assert_eq!(*clear.get_pixel(5, 5), Rgba([0, 0, 0, 255]));
    }
}
