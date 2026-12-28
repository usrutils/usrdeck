// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Turns drawings into pixels, and has the icon packs. Drawings can come from plugins that
//! nobody checked, so whatever cannot be drawn is left out and the rest is still there.

mod cache;
mod canvas;
pub mod effects;
pub mod fall;
mod fonts;
mod icons;
mod look;
mod morph;
mod picture;
mod spread;
mod svg;
mod text;

use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use image::RgbaImage;
use usrdeck_core::draw::{Area, Drawing, Shape};

use cache::Cache;
use canvas::{Canvas, Color, Rounded};
pub use icons::{PackInfo, colorful_icon, icon_names, icon_packs, icon_svg, reload_icon_packs};
pub use look::apply_look;
pub use morph::{Morph, Scene, ease};
use picture::Pictures;
pub use spread::{part_of, spread};
pub use text::families as font_families;
use text::{Style, Writer};

const MAX_SIDE: u32 = 4096;
const MAX_SHAPES: usize = 500;
/// Icons and pictures larger than this are not drawn.
const MAX_PICTURE: f32 = 2048.;
/// Further outside of any canvas, numbers get too rough to work with.
const FARTHEST: f32 = 100_000.;
const MAX_ICONS: usize = 16 * 1024 * 1024;

/// Keeps glyphs, icons and pictures, so use the same one again.
pub struct Renderer {
    writer: Writer,
    pictures: Pictures,
    icons: Cache<(String, u32), Option<Arc<icons::Icon>>>,
    /// Of the icon packs that `icons` came from.
    version: u64,
}

impl Default for Renderer {
    fn default() -> Self {
        Self::new()
    }
}

impl Renderer {
    pub fn new() -> Self {
        text::prepare();
        Self {
            writer: Writer::new(),
            pictures: Pictures::new(),
            icons: Cache::new(MAX_ICONS),
            version: icons::version(),
        }
    }

    /// The result never has transparent pixels.
    pub fn draw(&mut self, drawing: &Drawing, width: u32, height: u32) -> RgbaImage {
        if self.version != icons::version() {
            self.version = icons::version();
            self.icons.clear();
        }
        let background = drawing.background.as_deref().and_then(Color::parse);
        let mut canvas = Canvas::new(
            width.min(MAX_SIDE),
            height.min(MAX_SIDE),
            background.unwrap_or(Color::BLACK),
        );
        if let Some(fill) = &drawing.fill
            && let Some(color) = Color::parse(&fill.color)
        {
            canvas.fill_background(level(fill.part), color, fill.invert);
        }
        // Longer than any real name.
        let font = drawing.font.as_deref().filter(|font| font.len() < 200);
        let mut left = MAX_SHAPES;
        for shape in &drawing.shapes {
            if left == 0 {
                break;
            }
            left -= 1;
            if let Shape::Group {
                area,
                shapes,
                stretch,
                middle,
            } = shape
            {
                let shapes = &shapes[..shapes.len().min(left)];
                left -= shapes.len();
                self.group(&mut canvas, area, shapes, (level(*stretch), *middle), font);
            } else {
                self.shape(&mut canvas, shape, font);
            }
        }
        canvas.finish()
    }

    fn group(
        &mut self,
        canvas: &mut Canvas,
        area: &Area,
        shapes: &[Shape],
        (stretch, middle): (f32, f32),
        font: Option<&str>,
    ) {
        if !is_drawable(area) || shapes.is_empty() {
            return;
        }
        if stretch == 1. {
            canvas.clip(Some(area));
            shapes
                .iter()
                .for_each(|shape| self.shape(canvas, shape, font));
            canvas.clip(None);
            return;
        }
        // Thinner than this, nothing is left of it.
        if stretch < 0.001 || middle.is_nan() || middle.abs() > FARTHEST {
            return;
        }
        // Drawn on black and on white, the difference says how transparent each pixel is.
        let [black, white] = [Color::BLACK, Color::WHITE].map(|color| {
            let mut layer = canvas.layer(color);
            for shape in shapes {
                self.shape(&mut layer, shape, font);
            }
            layer
        });
        canvas.clip(Some(area));
        canvas.squeezed(&black, &white, stretch, middle);
        canvas.clip(None);
    }

    fn shape(&mut self, canvas: &mut Canvas, shape: &Shape, font: Option<&str>) {
        let (Shape::Box { area, .. }
        | Shape::Text { area, .. }
        | Shape::MovingText { area, .. }
        | Shape::Icon { area, .. }
        | Shape::Image { area, .. }
        | Shape::Bar { area, .. }
        | Shape::Pie { area, .. }
        | Shape::Group { area, .. }
        | Shape::Ring { area, .. }) = shape;
        if !is_drawable(area) {
            return;
        }
        // Things that people have to read are white when their color is broken.
        let readable = |color: &str| Color::parse(color).unwrap_or(Color::WHITE);
        match shape {
            Shape::Box { color, radius, .. } => {
                if let Some(color) = Color::parse(color) {
                    canvas.rounded(area, positive(*radius), color);
                }
            }
            Shape::Text {
                text,
                size,
                color,
                bold,
                mono,
                align,
                ..
            } => {
                let style = Style {
                    size: *size,
                    color: readable(color),
                    bold: *bold,
                    mono: *mono,
                    font,
                };
                self.writer.write(canvas, area, text, style, *align);
            }
            Shape::MovingText {
                text,
                size,
                color,
                bold,
                offset,
                ..
            } => {
                let style = Style {
                    size: *size,
                    color: readable(color),
                    bold: *bold,
                    mono: false,
                    font,
                };
                self.writer.write_moving(canvas, area, text, style, *offset);
            }
            Shape::Icon { name, color, .. } => self.icon(canvas, area, name, readable(color)),
            Shape::Image {
                source,
                radius,
                opacity,
                ..
            } => {
                let opacity = (level(*opacity) * 255.).round() as u8;
                self.image(canvas, area, source, positive(*radius), opacity);
            }
            Shape::Bar {
                part, color, track, ..
            } => canvas.bar(area, level(*part), Color::parse(color), Color::parse(track)),
            Shape::Pie {
                part, color, track, ..
            } => canvas.pie(area, level(*part), Color::parse(color), Color::parse(track)),
            // Only the drawing itself has groups.
            Shape::Group { .. } => {}
            Shape::Ring {
                part,
                width,
                color,
                track,
                ..
            } => {
                let width = positive(*width);
                if let Some(track) = Color::parse(track) {
                    canvas.ring(area, 1., width, track);
                }
                if let Some(color) = Color::parse(color).filter(|_| level(*part) > 0.) {
                    canvas.ring(area, level(*part), width, color);
                }
            }
        }
    }

    fn icon(&mut self, canvas: &mut Canvas, area: &Area, name: &str, color: Color) {
        // Whole pixels keep the lines sharp.
        let side = area.width.min(area.height).round();
        if !(1. ..=MAX_PICTURE).contains(&side) || name.len() > 500 {
            return;
        }
        let key = (name.to_string(), side as u32);
        let icon = self.icons.get(&key).unwrap_or_else(|| {
            let icon = icons::draw(name, side as u32);
            let size = icon.as_ref().map_or(0, |icon| icon.picture.pixels.len());
            // Counts the name too, because missing icons have no pixels.
            self.icons.insert(key, icon.clone(), size + name.len() + 64);
            icon
        });
        if let Some(icon) = icon {
            let x = (area.x + (area.width - side) / 2.).round() as i32;
            let y = (area.y + (area.height - side) / 2.).round() as i32;
            let tint = icon.one_color.then_some(color);
            // Icons with colors of their own can still fade.
            let opacity = if icon.one_color { 255 } else { color.alpha };
            canvas.picture(&icon.picture, (x, y), tint, None, opacity);
        }
    }

    fn image(&mut self, canvas: &mut Canvas, area: &Area, source: &str, radius: f32, opacity: u8) {
        let (width, height) = (area.width.round(), area.height.round());
        let sides = 1. ..=MAX_PICTURE;
        if !sides.contains(&width) || !sides.contains(&height) {
            return;
        }
        let Some(picture) = self.pictures.get(source, width as u32, height as u32) else {
            return;
        };
        let area = Area {
            x: area.x.round(),
            y: area.y.round(),
            width,
            height,
        };
        let clip = (radius > 0.).then(|| Rounded::new(&area, radius));
        let corner = (area.x as i32, area.y as i32);
        canvas.picture(&picture, corner, None, clip.as_ref(), opacity);
    }
}

/// Draws an SVG that nobody checked, as large as it fits into the size and without a border. The
/// colors are not multiplied by alpha. None when it is broken or takes too much work.
pub fn draw_svg(text: &str, width: u32, height: u32) -> Option<RgbaImage> {
    let (width, height) = (width.min(MAX_SIDE), height.min(MAX_SIDE));
    if width == 0 || height == 0 {
        return None;
    }
    let picture = svg::draw_whole(text, width, height)?;
    let pixels = picture::divide(picture.pixels);
    RgbaImage::from_raw(picture.width, picture.height, pixels)
}

/// How wide a text is in pixels, for titles that move only when they are too long.
/// This is for our font. In others, texts are drawn at most as wide.
pub fn text_width(text: &str, size: f32, bold: bool, mono: bool) -> f32 {
    static WRITER: LazyLock<Mutex<Writer>> = LazyLock::new(|| Mutex::new(Writer::new()));
    let style = Style {
        size,
        color: Color::WHITE,
        bold,
        mono,
        font: None,
    };
    let mut writer = WRITER.lock().unwrap_or_else(PoisonError::into_inner);
    writer.width(text, style)
}

fn is_drawable(area: &Area) -> bool {
    let numbers = [area.x, area.y, area.width, area.height];
    numbers.iter().all(|number| number.abs() < FARTHEST) && area.width > 0. && area.height > 0.
}

/// 0 for negative numbers and those that are none.
fn positive(number: f32) -> f32 {
    number.max(0.)
}

fn level(part: f32) -> f32 {
    positive(part).min(1.)
}

#[cfg(test)]
mod tests;
