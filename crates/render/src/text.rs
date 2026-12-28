// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! One line of text: letters from any script, sharp at small sizes.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Once};

use cosmic_text::{
    Attrs, Buffer, CacheKey, Ellipsize, EllipsizeHeightLimit, Family, FeatureTag, FontFeatures,
    FontSystem, Metrics, PhysicalGlyph, Shaping, SwashCache, SwashContent, Weight, Wrap, fontdb,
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
/// Height of the capitals in both of our fonts, as a part of the size.
const CAPITALS: f32 = 0.73;
/// With more families than this, all fonts of the system are there.
const MAX_FAMILIES: usize = 8;
const DIGITS: &str = "0123456789";
/// To compare how wide two fonts are.
const SAMPLE: &str = "The quick brown fox jumps over the lazy dog. NOW PLAYING 0123456789";

fn ours() -> fontdb::Database {
    fonts::database!(cosmic_text::fontdb)
}

/// Ours and those of the system.
static SYSTEM_FONTS: LazyLock<fontdb::Database> = LazyLock::new(|| {
    let mut fonts = ours();
    fonts.load_system_fonts();
    fonts::repair!(fonts, cosmic_text::fontdb);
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

/// The families that are installed, sorted by name.
pub fn families() -> Vec<String> {
    let names = SYSTEM_FONTS
        .faces()
        .filter_map(|face| face.families.first());
    let mut names: Vec<String> = names.map(|(name, _)| name.clone()).collect();
    // A dot at the start means that it is not for people.
    names.retain(|name| !name.starts_with('.') && !name.trim().is_empty());
    names.sort_by_cached_key(|name| (name.to_lowercase(), name.clone()));
    names.dedup();
    names
}

fn is_named(face: &fontdb::FaceInfo, family: &str) -> bool {
    let mut names = face.families.iter();
    names.any(|(name, _)| name.eq_ignore_ascii_case(family))
}

pub struct Writer {
    fonts: FontSystem,
    swash: SwashCache,
    /// They make every search for a letter slower, so they wait until one is missing.
    has_system_fonts: bool,
    /// Families that somebody asked for, with their real names. None: not installed.
    families: HashMap<String, Option<String>>,
    faces: HashMap<(String, bool, bool), Arc<Face>>,
    lines: Cache<LineKey, Arc<Line>>,
    glyphs: Cache<CacheKey, Option<Arc<Glyph>>>,
}

/// A family of the user in one weight, made to fit where ours fits.
#[derive(Clone, Debug, PartialEq)]
struct Face {
    family: Arc<str>,
    weight: Weight,
    /// Digits only have the same width when the font is asked for it.
    is_mono: bool,
    /// Letters are this much smaller, because they are wider than ours.
    scale: f32,
    capitals: f32,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct LineKey {
    text: String,
    size: u32,
    /// Where the ellipsis has to be.
    width: Option<u32>,
    family: Arc<str>,
    weight: Weight,
    is_mono: bool,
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
pub struct Style<'a> {
    pub size: f32,
    pub color: Color,
    pub bold: bool,
    pub mono: bool,
    /// The family that the user chose.
    pub font: Option<&'a str>,
}

impl Writer {
    pub fn new() -> Self {
        let fonts = ours();
        let locale = std::env::var("LANG").unwrap_or_default();
        let locale = locale.split(['.', '@']).next().unwrap_or_default();
        Self {
            fonts: FontSystem::new_with_locale_and_db(locale.replace('_', "-"), fonts),
            swash: SwashCache::new(),
            has_system_fonts: false,
            families: HashMap::new(),
            faces: HashMap::new(),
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
        let face = self.face(style);
        let mut size = style.size * face.scale;
        if style.font.is_some() {
            size = self.fitting(text, style, &face, size, area.width);
        }
        let Some(line) = self.line(text, size, &face, Some(area.width)) else {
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
        let capitals = size.min(MAX_SIZE) * face.capitals;
        self.draw(canvas, area, &line, (left, 1.), capitals, style.color);
    }

    /// The size, or a smaller one when the text would fit in our font but not in this one.
    fn fitting(&mut self, text: &str, style: Style, face: &Face, size: f32, width: f32) -> f32 {
        let wide = self
            .line(text, size, face, None)
            .map_or(0., |line| line.width);
        if wide <= width || wide <= 0. {
            return size;
        }
        let ours = self.width(
            text,
            Style {
                font: None,
                ..style
            },
        );
        // The same tolerance as for the ellipsis.
        if ours > width + 0.5 {
            return size;
        }
        size * width / wide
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
        let face = self.face(style);
        let size = style.size * face.scale;
        let Some(line) = self.line(text, size, &face, None) else {
            return;
        };
        let mut left = area.x - offset;
        if style.font.is_some() && line.width > 0. {
            // The offset is measured with our font, and has to end at the same letter.
            let ours = self.width(
                text,
                Style {
                    font: None,
                    ..style
                },
            );
            left = area.x - offset * line.width / ours.max(1.);
        }
        let capitals = size.min(MAX_SIZE) * face.capitals;
        self.draw(canvas, area, &line, (left, 0.), capitals, style.color);
    }

    fn draw(
        &mut self,
        canvas: &mut Canvas,
        area: &Area,
        line: &Line,
        (left, margin): (f32, f32),
        capitals: f32,
        color: Color,
    ) {
        // The middle of the capitals is the middle of the area.
        let bottom = (area.y + (area.height + capitals) / 2.).round();
        let clip = (area.x - margin).floor() as i32..(area.x + area.width + margin).ceil() as i32;
        for glyph in &line.glyphs {
            let start = left + glyph.x;
            if start > clip.end as f32 || start + glyph.w + capitals * 2. < clip.start as f32 {
                continue;
            }
            let PhysicalGlyph { cache_key, x, y } = glyph.physical((left, bottom), 1.);
            let Some(glyph) = self.glyph(cache_key) else {
                continue;
            };
            let corner = (x.saturating_add(glyph.left), y.saturating_sub(glyph.top));
            match &glyph.picture {
                GlyphPicture::Mask(mask, size) => {
                    canvas.mask(mask, *size, corner, color, &clip);
                }
                GlyphPicture::Colors(picture) => {
                    let area = Area {
                        x: clip.start as f32,
                        width: (clip.end - clip.start) as f32,
                        ..*area
                    };
                    let clip = crate::canvas::Rounded::new(&area, 0.);
                    canvas.picture(picture, corner, None, Some(&clip), color.alpha);
                }
            }
        }
    }

    /// The family of the user in the right weight, or ours.
    fn face(&mut self, style: Style) -> Arc<Face> {
        let ours = Face {
            family: if style.mono { fonts::MONO } else { fonts::TEXT }.into(),
            weight: if style.bold {
                Weight::BOLD
            } else {
                Weight::NORMAL
            },
            is_mono: false,
            scale: 1.,
            capitals: CAPITALS,
        };
        let Some(font) = style.font else {
            return Arc::new(ours);
        };
        let key = (font.to_string(), style.bold, style.mono);
        if let Some(face) = self.faces.get(&key) {
            return face.clone();
        }
        let face = self.find_family(font).and_then(|family| {
            let face = self.adjusted(&family, style.mono, &ours);
            // Another font for the digits looks odd, but jumping digits are worse.
            face.filter(|face| !style.mono || self.has_even_digits(face))
        });
        let face = Arc::new(face.unwrap_or(ours));
        self.faces.insert(key, face.clone());
        face
    }

    /// Makes a family ready to use. The real name, because `font` may be written another way.
    fn find_family(&mut self, font: &str) -> Option<String> {
        if let Some(known) = self.families.get(font) {
            return known.clone();
        }
        // The names can come from plugins that use a new one for each picture.
        if self.families.len() >= 100 {
            self.families.clear();
            self.faces.clear();
        }
        let faces = || SYSTEM_FONTS.faces().filter(|face| is_named(face, font));
        let name = faces().next().and_then(|face| {
            let mut names = face.families.iter().map(|(name, _)| name);
            names.find(|name| name.eq_ignore_ascii_case(font)).cloned()
        });
        self.families.insert(font.to_string(), name.clone());
        let is_there = self.fonts.db().faces().any(|face| is_named(face, font));
        if name.is_some() && !is_there {
            let loaded = self.families.values().flatten().count();
            if loaded > MAX_FAMILIES {
                self.use_fonts(SYSTEM_FONTS.clone());
                self.has_system_fonts = true;
            } else {
                let mut fonts = self.fonts.db().clone();
                for face in faces() {
                    fonts.push_face_info(face.clone());
                }
                self.use_fonts(fonts);
            }
        }
        name
    }

    /// The numbers of the fonts change, so nothing that was kept is right any more.
    fn use_fonts(&mut self, fonts: fontdb::Database) {
        let locale = self.fonts.locale().to_string();
        self.fonts = FontSystem::new_with_locale_and_db(locale, fonts);
        self.lines.clear();
        self.glyphs.clear();
    }

    /// The nearest weight that the family has, as wide and as high as it is. None: it has no Latin
    /// letters.
    fn adjusted(&mut self, family: &str, is_mono: bool, ours: &Face) -> Option<Face> {
        let faces = self
            .fonts
            .db()
            .faces()
            .filter(|face| is_named(face, family));
        let mut weights: Vec<Weight> = faces.map(|face| face.weight).collect();
        weights.sort_by_key(|weight| weight.0.abs_diff(ours.weight.0));
        // Variable fonts have weights that are not in the list.
        weights.insert(0, ours.weight);
        weights.dedup();
        let mut found = weights.into_iter().map(|weight| Face {
            family: family.into(),
            weight,
            is_mono,
            ..ours.clone()
        });
        let mut face = found.find(|face| {
            let line = self.shape("H", 100., face, None);
            let id = line.glyphs.first().map(|glyph| glyph.font_id);
            let info = id.and_then(|id| self.fonts.db().face(id));
            info.is_some_and(|info| is_named(info, family))
        })?;
        let sample = if is_mono { DIGITS } else { SAMPLE };
        let wide = self.shape(sample, 100., &face, None).width;
        let our_width = self.shape(sample, 100., ours, None).width;
        if wide > our_width {
            face.scale = our_width / wide;
        }
        let line = self.shape("H", 100., &face, None);
        let key = line.glyphs.first()?.physical((0., 0.), 1.).cache_key;
        let top = self.glyph(key)?.top as f32 / 100.;
        face.capitals = if top > 0. { top } else { CAPITALS };
        Some(face)
    }

    fn has_even_digits(&mut self, face: &Face) -> bool {
        // Each digit next to each other one, because a font can treat pairs in its own way.
        let pairs = DIGITS
            .chars()
            .flat_map(|a| DIGITS.chars().map(move |b| [a, b]));
        let pairs: String = pairs.flatten().collect();
        let line = self.shape(&pairs, 100., face, None);
        let widths = || line.glyphs.iter().map(|glyph| glyph.w);
        let widest = widths().fold(0., f32::max);
        line.glyphs.len() == pairs.len() && widths().all(|width| widest - width < 0.1)
    }

    fn line(
        &mut self,
        text: &str,
        size: f32,
        face: &Face,
        width: Option<f32>,
    ) -> Option<Arc<Line>> {
        let is_broken = size.is_nan();
        let size = size.min(MAX_SIZE);
        if is_broken || size < 1. || text.trim().is_empty() {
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
            family: face.family.clone(),
            weight: face.weight,
            is_mono: face.is_mono,
        };
        if let Some(line) = self.lines.get(&key) {
            return Some(line);
        }
        let mut line = self.shape(&key.text, size, face, width);
        if !self.has_system_fonts && line.glyphs.iter().any(|glyph| glyph.glyph_id == 0) {
            self.has_system_fonts = true;
            self.use_fonts(SYSTEM_FONTS.clone());
            line = self.shape(&key.text, size, face, width);
        }
        let line = Arc::new(line);
        self.lines.insert(key, line.clone(), 1);
        Some(line)
    }

    fn shape(&mut self, text: &str, size: f32, face: &Face, width: Option<f32>) -> Line {
        let mut attrs = Attrs::new()
            .family(Family::Name(&face.family))
            .weight(face.weight);
        if face.is_mono {
            let mut features = FontFeatures::new();
            features.enable(FeatureTag::new(b"tnum"));
            // Liberation Sans and others move the digits of 11 together, and a clock would jump.
            features.disable(FeatureTag::KERNING);
            attrs = attrs.font_features(features);
        }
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
        let face = self.face(style);
        let line = self.line(text, style.size * face.scale, &face, None);
        line.map_or(0., |line| line.width)
    }
}
