// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! One line of text: letters from any script, sharp at small sizes.

use std::sync::{Arc, LazyLock, Once};

use cosmic_text::{
    Attrs, Buffer, CacheKey, Ellipsize, EllipsizeHeightLimit, Family, FontSystem, Metrics,
    PhysicalGlyph, Shaping, SwashCache, SwashContent, Weight, Wrap, fontdb,
};
use usrdeck_core::draw::{Align, Area};

use crate::cache::Cache;
use crate::canvas::{Canvas, Color, Picture};
use crate::fonts;

/// No deck shows more than this in one line.
const MAX_LETTERS: usize = 1000;
const MAX_SIZE: f32 = 400.;
const MAX_LINES: usize = 2000;
const MAX_GLYPH_BYTES: usize = 8 * 1024 * 1024;
/// Height of the capitals in both fonts, as a part of the size.
const CAPITALS: f32 = 0.73;

/// Ours and those of the system.
static SYSTEM_FONTS: LazyLock<fontdb::Database> = LazyLock::new(|| {
    let mut fonts = fonts::database!(cosmic_text::fontdb);
    fonts.load_system_fonts();
    fonts
});

/// Reads the fonts of the system on a thread. It takes a while, and the first Japanese title
/// should not have to wait for it.
pub fn prepare() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::thread::spawn(|| LazyLock::force(&SYSTEM_FONTS));
    });
}

pub struct Writer {
    fonts: FontSystem,
    swash: SwashCache,
    /// They make every search for a letter slower, so they wait until one is missing.
    has_system_fonts: bool,
    lines: Cache<LineKey, Arc<Line>>,
    glyphs: Cache<CacheKey, Option<Arc<Glyph>>>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct LineKey {
    text: String,
    size: u32,
    /// Where the ellipsis has to be.
    width: Option<u32>,
    bold: bool,
    mono: bool,
}

struct Line {
    glyphs: Vec<cosmic_text::LayoutGlyph>,
    width: f32,
}

struct Glyph {
    left: i32,
    top: i32,
    picture: GlyphPicture,
}

enum GlyphPicture {
    Mask(Vec<u8>, (u32, u32)),
    /// An emoji.
    Colors(Picture),
}

#[derive(Clone, Copy)]
pub struct Style {
    pub size: f32,
    pub color: Color,
    pub bold: bool,
    pub mono: bool,
}

impl Writer {
    pub fn new() -> Self {
        let fonts = fonts::database!(cosmic_text::fontdb);
        let locale = std::env::var("LANG").unwrap_or_default();
        let locale = locale.split(['.', '@']).next().unwrap_or_default();
        Self {
            fonts: FontSystem::new_with_locale_and_db(locale.replace('_', "-"), fonts),
            swash: SwashCache::new(),
            has_system_fonts: false,
            lines: Cache::new(MAX_LINES),
            glyphs: Cache::new(MAX_GLYPH_BYTES),
        }
    }

    pub fn write(
        &mut self,
        canvas: &mut Canvas,
        area: &Area,
        text: &str,
        style: Style,
        align: Align,
    ) {
        let Some(line) = self.line(text, style, Some(area.width)) else {
            return;
        };
        let free = area.width - line.width;
        let left = area.x
            + match align {
                Align::Left => 0.,
                Align::Center => free / 2.,
                Align::Right => free,
            };
        // Round letters may stand out a little.
        self.draw(canvas, area, &line, left, 1., style);
    }

    pub fn write_moving(
        &mut self,
        canvas: &mut Canvas,
        area: &Area,
        text: &str,
        style: Style,
        offset: f32,
    ) {
        let offset = if offset.is_finite() { offset } else { 0. };
        if let Some(line) = self.line(text, style, None) {
            self.draw(canvas, area, &line, area.x - offset, 0., style);
        }
    }

    fn draw(
        &mut self,
        canvas: &mut Canvas,
        area: &Area,
        line: &Line,
        left: f32,
        margin: f32,
        style: Style,
    ) {
        let size = style.size.min(MAX_SIZE);
        // The middle of the capitals is the middle of the area.
        let bottom = (area.y + (area.height + size * CAPITALS) / 2.).round();
        let clip = (area.x - margin).floor() as i32..(area.x + area.width + margin).ceil() as i32;
        for glyph in &line.glyphs {
            let start = left + glyph.x;
            if start > clip.end as f32 || start + glyph.w + size < clip.start as f32 {
                continue;
            }
            let PhysicalGlyph { cache_key, x, y } = glyph.physical((left, bottom), 1.);
            let Some(glyph) = self.glyph(cache_key) else {
                continue;
            };
            let corner = (x.saturating_add(glyph.left), y.saturating_sub(glyph.top));
            match &glyph.picture {
                GlyphPicture::Mask(mask, size) => {
                    canvas.mask(mask, *size, corner, style.color, &clip);
                }
                GlyphPicture::Colors(picture) => {
                    let area = Area {
                        x: clip.start as f32,
                        width: (clip.end - clip.start) as f32,
                        ..*area
                    };
                    let clip = crate::canvas::Rounded::new(&area, 0.);
                    canvas.picture(picture, corner, None, Some(&clip), 255);
                }
            }
        }
    }

    fn line(&mut self, text: &str, style: Style, width: Option<f32>) -> Option<Arc<Line>> {
        let size = style.size.min(MAX_SIZE);
        if style.size.is_nan() || size < 1. || text.trim().is_empty() {
            return None;
        }
        let key = LineKey {
            // Tabs and line breaks have no place in one line.
            text: text
                .chars()
                .take(MAX_LETTERS)
                .map(|c| {
                    if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
                        ' '
                    } else {
                        c
                    }
                })
                .collect(),
            size: size.to_bits(),
            width: width.map(f32::to_bits),
            bold: style.bold,
            mono: style.mono,
        };
        if let Some(line) = self.lines.get(&key) {
            return Some(line);
        }
        let mut line = self.shape(&key.text, size, style, width);
        if !self.has_system_fonts && line.glyphs.iter().any(|glyph| glyph.glyph_id == 0) {
            self.has_system_fonts = true;
            // Ours come first in both lists, so the letters that are kept stay right.
            *self.fonts.db_mut() = SYSTEM_FONTS.clone();
            line = self.shape(&key.text, size, style, width);
        }
        let line = Arc::new(line);
        self.lines.insert(key, line.clone(), 1);
        Some(line)
    }

    fn shape(&mut self, text: &str, size: f32, style: Style, width: Option<f32>) -> Line {
        let family = if style.mono { fonts::MONO } else { fonts::TEXT };
        let weight = if style.bold {
            Weight::BOLD
        } else {
            Weight::NORMAL
        };
        let attrs = Attrs::new().family(Family::Name(family)).weight(weight);
        let mut buffer = Buffer::new_empty(Metrics::new(size, size));
        buffer.set_wrap(Wrap::None);
        if width.is_some() {
            // The width of a line that just fits must not cut it.
            buffer.set_size(width.map(|width| width + 0.5), None);
            buffer.set_ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)));
        }
        // Left, also for scripts that go to the left: `align` decides.
        let align = Some(cosmic_text::Align::Left);
        buffer.set_text(text, &attrs, Shaping::Advanced, align);
        buffer.shape_until_scroll(&mut self.fonts, false);
        let line = buffer.layout_runs().next().map(|run| Line {
            glyphs: run.glyphs.to_vec(),
            width: run.line_w,
        });
        line.unwrap_or(Line {
            glyphs: Vec::new(),
            width: 0.,
        })
    }

    fn glyph(&mut self, key: CacheKey) -> Option<Arc<Glyph>> {
        if let Some(glyph) = self.glyphs.get(&key) {
            return glyph;
        }
        let image = self.swash.get_image_uncached(&mut self.fonts, key);
        let glyph = image.map(|image| {
            let size = (image.placement.width, image.placement.height);
            Arc::new(Glyph {
                left: image.placement.left,
                top: image.placement.top,
                picture: match image.content {
                    SwashContent::Mask => GlyphPicture::Mask(image.data, size),
                    SwashContent::Color | SwashContent::SubpixelMask => {
                        GlyphPicture::Colors(crate::picture::multiply(size, image.data))
                    }
                },
            })
        });
        let size = glyph.as_ref().map_or(0, |glyph| match &glyph.picture {
            GlyphPicture::Mask(mask, _) => mask.len(),
            GlyphPicture::Colors(picture) => picture.pixels.len(),
        });
        // Counts the entry too, because spaces have no pixels.
        self.glyphs.insert(key, glyph.clone(), size + 64);
        glyph
    }

    pub fn width(&mut self, text: &str, style: Style) -> f32 {
        self.line(text, style, None).map_or(0., |line| line.width)
    }
}
