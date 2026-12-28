// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Our mark, drawn for the sizes that trays use, so that its edges are sharp in each of them.
//!
//! It has a dark ground of its own. The green is too light for a light panel, and the darker green
//! too dark for a dark one, and the tray does not tell which one it has.

/// Width, height and ARGB in network byte order.
pub type Pixmap = (i32, i32, Vec<u8>);

const SIZES: [usize; 7] = [16, 22, 24, 32, 44, 48, 64];
const GREEN: [u8; 4] = [0xff, 0x3f, 0xd1, 0x5f];
const GROUND: [u8; 4] = [0xff, 0x0c, 0x0c, 0x0c];
/// assets/logo/usrdeck-mark-on-dark.svg in units of 16.
const MARK: [&[u8; 10]; 10] = [
    b"##########",
    b"#..####..#",
    b"#..####..#",
    b"##########",
    b"#..####..#",
    b"#..####..#",
    b"##########",
    b"#..#..#..#",
    b"#..#..#..#",
    b"##########",
];

pub fn all() -> Vec<Pixmap> {
    SIZES.map(draw).into()
}

pub fn draw(size: usize) -> Pixmap {
    let unit = size / MARK.len();
    let margin = (size - unit * MARK.len()) / 2;
    let place = |pixel: usize| pixel.checked_sub(margin).map(|inside| inside / unit);
    let mut pixels = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let cell = place(y).and_then(|y| MARK.get(y)?.get(place(x)?));
            let color = if cell == Some(&b'#') { GREEN } else { GROUND };
            pixels.extend(color);
        }
    }
    let side = i32::try_from(size).unwrap_or_default();
    (side, side, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_is_in_the_middle() {
        for (width, height, pixels) in all() {
            let size = usize::try_from(width).unwrap();
            assert_eq!((height, pixels.len()), (width, size * size * 4));
            // The same from the left and from the right.
            for row in pixels.chunks(size * 4) {
                let row: Vec<_> = row.chunks(4).collect();
                assert!(row.iter().eq(row.iter().rev()), "{size}");
            }
        }
    }
}
