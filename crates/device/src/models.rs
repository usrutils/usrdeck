// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What the models have. Mostly from the `elgato-streamdeck` crate. For the Stream Deck + XL it
//! differs from the documentation of the maker, which says that its keys have 112 pixels and not
//! 120: <https://docs.elgato.com/streamdeck/hid/stream-deck-plus-xl>

use elgato_streamdeck::info::{ImageFormat, ImageMirroring, ImageMode, ImageRotation, Kind};
use usrdeck_core::deck::PictureFormat;
use usrdeck_core::model::DeckInfo;

pub fn name(kind: Kind) -> &'static str {
    match kind {
        Kind::Original | Kind::OriginalV2 => "Stream Deck",
        Kind::Mk2 | Kind::Mk2Scissor => "Stream Deck MK.2",
        Kind::Mk2Module | Kind::Mk2ModuleScissor => "Stream Deck Module 15",
        Kind::Mini | Kind::MiniMk2 | Kind::MiniDiscord => "Stream Deck Mini",
        Kind::MiniMk2Module => "Stream Deck Module 6",
        Kind::Xl | Kind::XlV2 => "Stream Deck XL",
        Kind::XlV2Module => "Stream Deck Module 32",
        Kind::Neo => "Stream Deck Neo",
        Kind::Pedal => "Stream Deck Pedal",
        Kind::Plus => "Stream Deck +",
        Kind::PlusXl => "Stream Deck + XL",
    }
}

pub fn info(kind: Kind, serial: &str) -> DeckInfo {
    let (rows, columns) = kind.key_layout();
    let size = key_format(kind).size.0 as u32;
    DeckInfo {
        id: serial.into(),
        name: name(kind).into(),
        columns,
        rows,
        // The pedal has no pictures, but the editor needs something to draw.
        key_size: if size == 0 { 72 } else { size },
        dials: kind.encoder_count(),
        touch_keys: kind.touchpoint_count(),
        strip: match kind {
            Kind::Plus => Some((800, 100)),
            Kind::PlusXl => Some((1200, 100)),
            // Its info bar is not for touching.
            Kind::Neo => Some((248, 58)),
            _ => None,
        },
        simulated: false,
    }
}

pub fn key_format(kind: Kind) -> ImageFormat {
    let format = kind.key_image_format();
    match kind {
        Kind::PlusXl => ImageFormat {
            size: (112, 112),
            ..format
        },
        _ => format,
    }
}

/// How a part of the strip is sent. The size is the one after turning.
pub fn strip_format(kind: Kind, (width, height): (u32, u32)) -> Option<ImageFormat> {
    let format = kind.lcd_image_format()?;
    let (width, height) = (width as usize, height as usize);
    let size = match format.rotation {
        ImageRotation::Rot90 | ImageRotation::Rot270 => (height, width),
        _ => (width, height),
    };
    Some(ImageFormat { size, ..format })
}

/// In words that people know. `size` is the one before turning.
pub fn describe(format: ImageFormat, size: (u32, u32)) -> Option<PictureFormat> {
    let kind = match format.mode {
        ImageMode::None => return None,
        ImageMode::BMP => "BMP",
        ImageMode::JPEG => "JPEG",
    };
    let turned = match format.rotation {
        ImageRotation::Rot0 => 0,
        ImageRotation::Rot90 => 90,
        ImageRotation::Rot180 => 180,
        ImageRotation::Rot270 => 270,
    };
    // Mirrored in both directions is turned by half, and upside down is that and mirrored.
    let (more, mirrored) = match format.mirror {
        ImageMirroring::None => (0, false),
        ImageMirroring::X => (0, true),
        ImageMirroring::Y => (180, true),
        ImageMirroring::Both => (180, false),
    };
    Some(PictureFormat {
        kind: kind.into(),
        width: size.0,
        height: size.1,
        turned: (turned + more) % 360,
        mirrored,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_models_have_their_sizes() {
        for (kind, columns, rows, size, dials, touch_keys, strip) in [
            (Kind::Original, 5, 3, 72, 0, 0, None),
            (Kind::Mk2, 5, 3, 72, 0, 0, None),
            (Kind::Mini, 3, 2, 80, 0, 0, None),
            (Kind::XlV2, 8, 4, 96, 0, 0, None),
            (Kind::Neo, 4, 2, 96, 0, 2, Some((248, 58))),
            (Kind::Pedal, 3, 1, 72, 0, 0, None),
            (Kind::Plus, 4, 2, 120, 4, 0, Some((800, 100))),
            (Kind::PlusXl, 9, 4, 112, 6, 0, Some((1200, 100))),
        ] {
            let info = info(kind, "A1");
            assert_eq!((info.columns, info.rows), (columns, rows), "{kind:?}");
            assert_eq!(info.keys(), kind.key_count() + touch_keys, "{kind:?}");
            assert_eq!(info.key_size, size, "{kind:?}");
            assert_eq!((info.dials, info.strip), (dials, strip), "{kind:?}");
        }
    }

    #[test]
    fn formats_in_words() {
        let words = |kind| {
            let size = info(kind, "").key_size;
            describe(key_format(kind), (size, size)).map(|format| format.to_string())
        };
        assert_eq!(words(Kind::Plus).unwrap(), "JPEG, 120 x 120");
        let xl = words(Kind::PlusXl).unwrap();
        assert_eq!(xl, "JPEG, 112 x 112, turned by 270°");
        let neo = words(Kind::Neo).unwrap();
        assert_eq!(neo, "JPEG, 96 x 96, turned by 180°");
        assert!(words(Kind::Mini).unwrap().starts_with("BMP, 80 x 80"));
        assert_eq!(words(Kind::Pedal), None);
    }

    #[test]
    fn parts_of_a_turned_strip_have_their_sides_swapped() {
        let size = |kind| strip_format(kind, (200, 100)).map(|format| format.size);
        assert_eq!(size(Kind::Plus), Some((200, 100)));
        assert_eq!(size(Kind::PlusXl), Some((100, 200)));
        assert_eq!(size(Kind::Mini), None);
    }
}
