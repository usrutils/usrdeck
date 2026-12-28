// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! SVG from unknown sources. Small files can be made to need hours or all of the memory, so
//! they are checked before `usvg` sees them.

use std::collections::HashMap;
use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};

use image::ImageReader;
use resvg::usvg::roxmltree::{Document, Node, ParsingOptions};
use resvg::{tiny_skia, usvg};

use crate::canvas::Picture;
use crate::fonts;

pub const MAX_BYTES: usize = 8 * 1024 * 1024;
/// With everything counted as often as it is drawn.
const MAX_ELEMENTS: usize = 20_000;
const MAX_DEPTH: usize = 100;
/// How many elements may point to each other in a row.
const MAX_LINKS: usize = 16;
/// Pixels of all pictures inside.
const MAX_PIXELS: u64 = 16_000_000;

const SVG_NS: &str = "http://www.w3.org/2000/svg";
const XLINK_NS: &str = "http://www.w3.org/1999/xlink";

/// How the drawing gets its size when the area has another shape.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Fit {
    /// All of it is visible.
    Inside,
    /// It fills the area, and what stands out is cut off.
    Cover,
}

pub fn draw(text: &str, width: u32, height: u32, fit: Fit) -> Option<Picture> {
    let draw = || {
        let tree = parse(text)?;
        let size = tree.size();
        let scale = (width as f32 / size.width(), height as f32 / size.height());
        let scale = match fit {
            Fit::Inside => scale.0.min(scale.1),
            Fit::Cover => scale.0.max(scale.1),
        };
        render(&tree, (width, height), (scale, scale))
    };
    catch_unwind(AssertUnwindSafe(draw)).ok().flatten()
}

/// As large as it fits into the size, without a border.
pub fn draw_whole(text: &str, width: u32, height: u32) -> Option<Picture> {
    let draw = || {
        let tree = parse(text)?;
        let size = tree.size();
        let scale = (width as f32 / size.width()).min(height as f32 / size.height());
        let side = |side: f32, most: u32| ((side * scale).round() as u32).clamp(1, most);
        let (width, height) = (side(size.width(), width), side(size.height(), height));
        // A bit more or less than `scale`, to end exactly at the last pixel.
        let scale = (width as f32 / size.width(), height as f32 / size.height());
        render(&tree, (width, height), scale)
    };
    catch_unwind(AssertUnwindSafe(draw)).ok().flatten()
}

fn render(tree: &usvg::Tree, (width, height): (u32, u32), scale: (f32, f32)) -> Option<Picture> {
    let mut pixels = tiny_skia::Pixmap::new(width, height)?;
    let x = (width as f32 - tree.size().width() * scale.0) / 2.;
    let y = (height as f32 - tree.size().height() * scale.1) / 2.;
    let place = tiny_skia::Transform::from_scale(scale.0, scale.1).post_translate(x, y);
    resvg::render(tree, place, &mut pixels.as_mut());
    Some(Picture {
        width,
        height,
        pixels: pixels.take(),
    })
}

/// The drawing without scripts, styles, and links to other files.
pub fn clean(text: &str) -> Option<String> {
    let clean = || Some(parse(text)?.to_string(&usvg::WriteOptions::default()));
    catch_unwind(AssertUnwindSafe(clean)).ok().flatten()
}

fn parse(text: &str) -> Option<usvg::Tree> {
    if text.len() > MAX_BYTES {
        return None;
    }
    let mut text = text.trim_start_matches('\u{feff}').trim_start().to_string();
    // Plugins often forget these.
    if !text.contains(SVG_NS) {
        text = text.replacen("<svg", &format!("<svg xmlns=\"{SVG_NS}\""), 1);
    }
    if text.contains("xlink:") && !text.contains("xmlns:xlink") {
        text = text.replacen("<svg", &format!("<svg xmlns:xlink=\"{XLINK_NS}\""), 1);
    }
    if !is_flat(&text) {
        return None;
    }
    let parsing = ParsingOptions {
        // Illustrator writes its names into a DTD.
        allow_dtd: true,
        nodes_limit: 4 * MAX_ELEMENTS as u32,
        ..Default::default()
    };
    let xml = Document::parse_with_options(&text, parsing).ok()?;
    if !is_cheap(&xml) {
        return None;
    }
    let has_text = xml
        .descendants()
        .any(|node| node.has_tag_name((SVG_NS, "text")));
    usvg::Tree::from_xmltree(&xml, &options(has_text)).ok()
}

/// A rough look at how deep the tags are, before the parser goes down there.
fn is_flat(text: &str) -> bool {
    let mut depth = 0_usize;
    for tag in text.split('<').skip(1) {
        if tag.starts_with('/') {
            depth = depth.saturating_sub(1);
        } else if !tag.starts_with(['!', '?']) && !tag.trim_end().ends_with("/>") {
            // Text after `/>` counts as deeper, but only until the parent ends.
            let closed = tag.find('>').is_some_and(|end| tag[..end].ends_with('/'));
            depth += usize::from(!closed);
        }
        if depth > MAX_DEPTH {
            return false;
        }
    }
    true
}

fn is_cheap(xml: &Document) -> bool {
    let mut ids: HashMap<&str, Vec<Node>> = HashMap::new();
    for node in xml.descendants() {
        // These take time that has nothing to do with the size of the file.
        let slow = ["feTurbulence", "feMorphology", "feConvolveMatrix"];
        if slow.contains(&node.tag_name().name()) {
            return false;
        }
        if let Some(id) = node.attribute("id") {
            ids.entry(id).or_default().push(node);
        }
    }
    let Some(classes) = class_links(xml) else {
        return false;
    };
    let mut counter = Counter {
        ids,
        classes,
        known: HashMap::new(),
    };
    counter.count(xml.root(), MAX_LINKS).is_some()
}

/// Which drawings the classes in style sheets point to. None when the rest of a style sheet
/// points to some, because that could be about any element.
fn class_links<'a>(xml: &'a Document) -> Option<HashMap<&'a str, Vec<&'a str>>> {
    let mut classes: HashMap<&str, Vec<&str>> = HashMap::new();
    let styles = xml
        .descendants()
        .filter(|node| node.tag_name().name() == "style");
    for text in styles
        .flat_map(|node| node.children())
        .filter_map(|node| node.text())
    {
        for rule in text.split('}') {
            let (selector, body) = rule.split_once('{').unwrap_or((rule, ""));
            let links: Vec<&str> = links(body).collect();
            if links.is_empty() {
                continue;
            }
            for selector in selector.split(',') {
                let (_, name) = selector.rsplit_once('.')?;
                let end = name.find(|c: char| !c.is_alphanumeric() && c != '-' && c != '_');
                let (name, rest) = name.split_at(end.unwrap_or(name.len()));
                if !rest.trim().is_empty() {
                    return None;
                }
                classes.entry(name).or_default().extend(&links);
            }
        }
    }
    Some(classes)
}

/// The names in `url(#name)`.
fn links(text: &str) -> impl Iterator<Item = &str> {
    text.split("url(").skip(1).filter_map(|rest| {
        let rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '"' || c == '\'');
        let rest = rest.strip_prefix('#')?;
        let end = rest.find([')', '"', '\'', ' '])?;
        Some(&rest[..end])
    })
}

/// `usvg` copies the target of every `<use>`, and draws masks and patterns again for every
/// element that has them. A few that point to each other can become billions.
struct Counter<'a> {
    ids: HashMap<&'a str, Vec<Node<'a, 'a>>>,
    classes: HashMap<&'a str, Vec<&'a str>>,
    known: HashMap<&'a str, usize>,
}

impl<'a> Counter<'a> {
    fn count(&mut self, node: Node<'a, 'a>, left: usize) -> Option<usize> {
        let mut total = 0_usize;
        for node in node.descendants().filter(|node| node.is_element()) {
            total += 1;
            let mut targets: Vec<&str> = Vec::new();
            for attribute in node.attributes() {
                match attribute.name() {
                    "href" => targets.extend(attribute.value().trim().strip_prefix('#')),
                    "class" => {
                        let names = attribute.value().split_whitespace();
                        let links = names.filter_map(|name| self.classes.get(name));
                        targets.extend(links.flatten());
                    }
                    _ => targets.extend(links(attribute.value())),
                }
            }
            for target in targets {
                total = total.saturating_add(self.target(target, left)?);
            }
            if total > MAX_ELEMENTS {
                return None;
            }
        }
        Some(total)
    }

    fn target(&mut self, id: &'a str, left: usize) -> Option<usize> {
        if let Some(known) = self.known.get(id) {
            return Some(*known);
        }
        let Some(nodes) = self.ids.get(id).cloned() else {
            return Some(0);
        };
        let left = left.checked_sub(1)?;
        // `usvg` cuts circles.
        self.known.insert(id, 0);
        let mut total = 0_usize;
        for node in nodes {
            total = total.saturating_add(self.count(node, left)?);
        }
        self.known.insert(id, total);
        Some(total)
    }
}

/// `usvg` leaves out a text without a font, and takes a serif one for families that are not there.
/// Ours is always there, and looks like the rest of the deck.
fn select_font() -> usvg::FontSelectionFn<'static> {
    use usvg::fontdb::{Family, Query, Weight};
    let usual = usvg::FontResolver::default_font_selector();
    Box::new(move |font, fonts| {
        let is_there = |family: &usvg::FontFamily| match family {
            usvg::FontFamily::Named(name) => {
                let families = &[Family::Name(name)];
                let query = Query {
                    families,
                    ..Default::default()
                };
                fonts.query(&query).is_some()
            }
            _ => true,
        };
        let found = font.families().iter().any(is_there);
        let found = found.then(|| usual(font, fonts)).flatten();
        found.or_else(|| {
            fonts.query(&Query {
                families: &[Family::Name(fonts::TEXT)],
                weight: Weight(font.weight()),
                ..Default::default()
            })
        })
    })
}

/// Nothing from the disk or the network. Pictures inside need a known, small size.
fn options(has_text: bool) -> usvg::Options<'static> {
    static OURS: LazyLock<Arc<usvg::fontdb::Database>> =
        LazyLock::new(|| Arc::new(fonts::database!(resvg::usvg::fontdb)));
    static ALL: LazyLock<Arc<usvg::fontdb::Database>> = LazyLock::new(|| {
        let mut fonts = OURS.as_ref().clone();
        fonts.load_system_fonts();
        fonts::repair!(fonts, resvg::usvg::fontdb);
        Arc::new(fonts)
    });

    let budget = AtomicU64::new(MAX_PIXELS);
    let load = usvg::ImageHrefResolver::default_data_resolver();
    usvg::Options {
        font_family: fonts::TEXT.into(),
        fontdb: if has_text { ALL.clone() } else { OURS.clone() },
        font_resolver: usvg::FontResolver {
            select_font: select_font(),
            ..Default::default()
        },
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(move |mime, data, options| {
                // An SVG has no size here, so there is no drawing in a drawing.
                let reader = ImageReader::new(Cursor::new(data.as_slice()));
                let (width, height) = reader.with_guessed_format().ok()?.into_dimensions().ok()?;
                let pixels = u64::from(width) * u64::from(height);
                let take = |left: u64| left.checked_sub(pixels);
                budget
                    .try_update(Ordering::Relaxed, Ordering::Relaxed, take)
                    .ok()?;
                load(mime, data, options)
            }),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn color(text: &str) -> Option<[u8; 4]> {
        let picture = draw(text, 10, 10, Fit::Cover)?;
        Some(picture.pixels[220..224].try_into().unwrap())
    }

    #[test]
    fn forgiving_about_small_mistakes() {
        let text = r##"  <svg viewBox="0 0 4 4"><rect id="a" width="4" height="4" fill="#0f0"/><use xlink:href="#a"/></svg>"##;
        assert_eq!(color(text), Some([0, 255, 0, 255]));
        assert_eq!(color("<svg"), None);
        assert_eq!(color(""), None);
        assert_eq!(color(r#"<svg width="NaN" height="-1"/>"#), None);
    }

    #[test]
    fn links_to_files_are_ignored() {
        let text = r#"<svg viewBox="0 0 4 4" xmlns:xlink="http://www.w3.org/1999/xlink"><image width="4" height="4" xlink:href="/usr/share/pixmaps/archlinux-logo.png"/></svg>"#;
        assert_eq!(color(text), Some([0; 4]));
    }

    #[test]
    fn growing_files_are_refused() {
        let start = Instant::now();
        let uses = |attribute: &dyn Fn(usize) -> String| {
            let mut text =
                String::from(r#"<svg viewBox="0 0 9 9"><g id="n0"><path d="M0 0h9"/></g>"#);
            for step in 1..40 {
                text += &attribute(step);
            }
            text + r##"<use href="#n39"/></svg>"##
        };
        let link = |step: usize| {
            let old = step - 1;
            format!(r##"<g id="n{step}"><use href="#n{old}"/><use href="#n{old}"/></g>"##)
        };
        assert_eq!(color(&uses(&link)), None);
        let mask = |step: usize| {
            let old = step - 1;
            let path = format!(r##"<path mask="url(#n{old})" d="M0 0h9v9z"/>"##);
            format!(r#"<mask id="n{step}">{path}{path}</mask>"#)
        };
        assert_eq!(color(&uses(&mask)), None);
        let deep = "<g>".repeat(200_000);
        assert_eq!(color(&format!("<svg>{deep}")), None);
        let noise = r#"<svg><filter id="a"><feTurbulence numOctaves="4000000000"/></filter></svg>"#;
        assert_eq!(color(noise), None);
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn classes_are_counted() {
        let svg = |style: &str| {
            format!(
                r##"<svg viewBox="0 0 4 4"><style>{style}</style><linearGradient id="g"><stop stop-color="#00f"/></linearGradient><rect class="a" width="4" height="4"/></svg>"##
            )
        };
        assert_eq!(color(&svg(".a{fill:url(#g)}")), Some([0, 0, 255, 255]));
        assert_eq!(color(&svg("rect{fill:url(#g)}")), None);
    }

    #[test]
    fn text_is_drawn() {
        let draw = |family: &str| {
            let text = format!(
                r#"<svg viewBox="0 0 40 40"><text x="0" y="38" font-size="52" {family}>M</text></svg>"#
            );
            draw(&text, 40, 40, Fit::Inside).unwrap().pixels
        };
        let usual = draw("");
        assert!(usual.contains(&255));
        assert!(draw(r#"font-family="Nowhere""#) == usual);
        assert!(draw(r#"font-family="Nowhere, Gone" font-weight="bold""#) != usual);
        for family in ["serif", "sans-serif", "monospace", "cursive", "fantasy"] {
            let pixels = draw(&format!(r#"font-family="Nowhere, {family}""#));
            assert!(pixels.iter().any(|value| *value > 200), "{family}");
        }
    }
}
