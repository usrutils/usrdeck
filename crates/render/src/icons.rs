// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Icon packs: those that `tools/bundle-icons.py` writes, and folders of the user.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, OnceLock, RwLock};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde::Deserialize;
use usrdeck_core::file::kinds::PACK;

use crate::canvas::Picture;
use crate::picture;
use crate::svg::{self, Fit};

/// The start of `image:…`, the names of the user's pictures.
const PICTURES: &str = "image";
/// Tells more about a pack in its folder.
const ABOUT: &str = "pack.json";
/// Icons in one pack of the user.
const MAX_OWN: usize = 20_000;
const MAX_PNG_SIDE: u32 = 2048;

/// One style of a pack. The id goes before the colon in `ph-bold:play`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct PackInfo {
    pub id: String,
    /// The same for all styles of a pack.
    pub family: String,
    pub name: String,
    /// Such as `Bold`. Empty for packs of the user.
    pub style: String,
    pub author: String,
    /// As in SPDX.
    pub license: String,
    pub url: String,
    pub count: usize,
    /// The folder of a pack of the user.
    #[serde(skip)]
    pub folder: Option<PathBuf>,
    /// How icons of this style end in the Iconify set, to understand `ph:play-bold` too.
    #[serde(default)]
    ending: String,
}

macro_rules! bundled {
    ($($id:literal)+) => {
        &[$(($id, include_bytes!(concat!("../../../assets/icons/", $id, ".zst")))),+]
    };
}

static FILES: &[(&str, &[u8])] = bundled! {
    "ph" "ph-thin" "ph-light" "ph-bold" "ph-fill" "ph-duotone" "tabler" "tabler-fill" "lucide"
    "hugeicons" "iconaut" "iconaut-duotone" "iconaut-fill" "iconmind" "iconmind-thin"
    "iconmind-bold" "iconmind-duotone" "iconmind-duotone-thin" "iconmind-duotone-bold" "fluent"
    "fluent-fill" "mingcute" "mingcute-fill" "ri" "ri-fill" "boxicons" "boxicons-fill"
    "majesticons" "majesticons-fill" "icon-park-twotone" "proicons" "material-symbols-light"
    "material-symbols-light-fill" "qlementine-icons" "pixelarticons" "simple-icons"
};

static BUNDLED: LazyLock<Vec<PackInfo>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../assets/icons/packs.json"))
        .expect("bundled packs are valid")
});

/// A bundled pack, unpacked when somebody needs it.
struct Bundled(String);

struct Line<'a> {
    name: &'a str,
    /// Empty when `body` is the name of the icon that is meant.
    view: &'a str,
    body: &'a str,
}

impl<'a> Line<'a> {
    fn read(line: &'a str) -> Option<Self> {
        let mut parts = line.splitn(3, '\t');
        Some(Self {
            name: parts.next()?,
            view: parts.next()?,
            body: parts.next()?,
        })
    }
}

impl Bundled {
    fn get(id: &str) -> Option<&'static Self> {
        static PACKS: [OnceLock<Bundled>; FILES.len()] = [const { OnceLock::new() }; FILES.len()];
        let at = FILES.iter().position(|(name, _)| *name == id)?;
        Some(PACKS[at].get_or_init(|| {
            let text = zstd::decode_all(FILES[at].1).expect("bundled icons are valid");
            Self(String::from_utf8(text).expect("bundled icons are valid"))
        }))
    }

    fn lines(&self) -> impl Iterator<Item = Line<'_>> {
        self.0.lines().filter_map(Line::read)
    }

    /// The lines are sorted by name.
    fn find(&self, name: &str) -> Option<Line<'_>> {
        let text = self.0.as_str();
        let (mut from, mut to) = (0, text.len());
        while from < to {
            // Newlines are one byte, so the text is never cut inside a letter.
            let middle = from + (to - from) / 2;
            let start = text.as_bytes()[from..middle]
                .iter()
                .rposition(|&byte| byte == b'\n')
                .map_or(from, |at| from + at + 1);
            let length = text.as_bytes()[start..].iter().position(|&b| b == b'\n')?;
            let line = Line::read(&text[start..start + length])?;
            match line.name.as_bytes().cmp(name.as_bytes()) {
                std::cmp::Ordering::Equal => return Some(line),
                std::cmp::Ordering::Less => from = start + length + 1,
                std::cmp::Ordering::Greater => to = start,
            }
        }
        None
    }

    fn svg(&self, name: &str) -> Option<String> {
        let mut line = self.find(name)?;
        if line.view.is_empty() {
            line = self.find(line.body).filter(|line| !line.view.is_empty())?;
        }
        Some(format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{}">{}</svg>"#,
            line.view, line.body
        ))
    }
}

/// What `icon_packs` returns, and the files of the user's packs.
struct Packs {
    infos: &'static [PackInfo],
    own: HashMap<String, BTreeMap<String, PathBuf>>,
}

static PACKS: LazyLock<RwLock<Packs>> =
    LazyLock::new(|| RwLock::new(Packs::read(&usrdeck_core::paths::data().join("icons"))));

/// Goes up when the packs of the user are read again.
static VERSION: AtomicU64 = AtomicU64::new(0);

impl Packs {
    fn read(folder: &Path) -> Self {
        let mut infos = BUNDLED.clone();
        let mut own = HashMap::new();
        let mut folders: Vec<PathBuf> = entries(folder).filter(|path| path.is_dir()).collect();
        folders.sort();
        for folder in folders {
            let Some(id) = folder.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let is_taken = id == PICTURES || infos.iter().any(|pack| pack.id == id);
            if id.contains(':') || id.starts_with('.') || is_taken {
                continue;
            }
            let icons: BTreeMap<String, PathBuf> = entries(&folder)
                .filter_map(|path| {
                    let kind = path.extension()?.to_str()?.to_ascii_lowercase();
                    let name = path.file_stem()?.to_str()?.to_string();
                    matches!(kind.as_str(), "svg" | "png").then_some((name, path))
                })
                .take(MAX_OWN)
                .collect();
            if icons.is_empty() {
                continue;
            }
            let about = About::read(&folder.join(ABOUT));
            let or_id = |text: String| if text.is_empty() { id.into() } else { text };
            infos.push(PackInfo {
                id: id.into(),
                family: or_id(about.family),
                name: or_id(about.name),
                style: about.style,
                author: about.author,
                license: about.license,
                url: about.url,
                count: icons.len(),
                folder: Some(folder.clone()),
                ending: String::new(),
            });
            own.insert(id.to_string(), icons);
        }
        Self {
            infos: infos.leak(),
            own,
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct About {
    family: String,
    name: String,
    style: String,
    author: String,
    license: String,
    url: String,
}

impl About {
    /// Empty when there is none, or it is broken or from a newer usrdeck.
    fn read(path: &Path) -> Self {
        let bytes = picture::from_file(path).unwrap_or_default();
        PACK.parse(&bytes).unwrap_or_default()
    }
}

fn entries(folder: &Path) -> impl Iterator<Item = PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten();
    entries.filter_map(|entry| Some(entry.ok()?.path()))
}

fn packs() -> std::sync::RwLockReadGuard<'static, Packs> {
    PACKS.read().unwrap_or_else(|error| error.into_inner())
}

/// All packs, the bundled ones first.
pub fn icon_packs() -> &'static [PackInfo] {
    packs().infos
}

/// Looks for new files in the user's icon folder. The old list stays in memory because somebody
/// may still use it, so call this when the user asks for it and not all the time.
pub fn reload_icon_packs() {
    let new = Packs::read(&usrdeck_core::paths::data().join("icons"));
    *PACKS.write().unwrap_or_else(|error| error.into_inner()) = new;
    VERSION.fetch_add(1, Ordering::Relaxed);
}

pub fn version() -> u64 {
    VERSION.load(Ordering::Relaxed)
}

/// Icons with all words of the search in their name, best first, as `pack:name`. Without a pack
/// it looks in all of them, and without a search it returns everything.
pub fn icon_names(pack: &str, search: &str) -> Vec<String> {
    let search = search.to_lowercase();
    let words: Vec<&str> = search
        .split(|c: char| c.is_whitespace() || c == '-' || c == '_')
        .filter(|word| !word.is_empty())
        .collect();
    let mut found: Vec<(u8, String)> = Vec::new();
    let packs = packs();
    for info in packs.infos {
        if !pack.is_empty() && pack != info.id {
            continue;
        }
        let mut seen = HashSet::new();
        let mut add = |name: &str, real: &str| {
            if let Some(rank) = rank(name, &words)
                && seen.insert(real.to_string())
            {
                found.push((rank, format!("{}:{real}", info.id)));
            }
        };
        if let Some(icons) = packs.own.get(&info.id) {
            icons.keys().for_each(|name| add(name, name));
        } else if let Some(bundled) = Bundled::get(&info.id) {
            for line in bundled.lines() {
                match line.view.is_empty() {
                    // Other names only help to find something.
                    true if words.is_empty() => {}
                    true => add(line.name, line.body),
                    false => add(line.name, line.name),
                }
            }
        }
    }
    // Keeps the order of the packs and names.
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, name)| name).collect()
}

/// 0 is best. None when a word is missing.
fn rank(name: &str, words: &[&str]) -> Option<u8> {
    let name = name.to_lowercase();
    let mut worst = 0;
    for word in words {
        let mut parts = name.split(['-', '_', ' ']);
        worst = worst.max(if parts.clone().any(|part| part == *word) {
            0
        } else if parts.any(|part| part.starts_with(word)) {
            1
        } else if name.contains(word) {
            2
        } else {
            return None;
        });
    }
    let parts = name.split(['-', '_', ' ']).count();
    Some(worst * 2 + u8::from(parts > words.len()))
}

enum Found {
    Bundled(String),
    Own(PathBuf),
}

fn find(id: &str) -> Option<Found> {
    let (pack, name) = id.split_once(':')?;
    let packs = packs();
    if let Some(icons) = packs.own.get(pack) {
        return icons.get(name).cloned().map(Found::Own);
    }
    if let Some(svg) = Bundled::get(pack).and_then(|bundled| bundled.svg(name)) {
        return Some(Found::Bundled(svg));
    }
    // As Iconify writes it: `ph:play-bold`, `fluent:play-24-filled`.
    let mut styles: Vec<&PackInfo> = BUNDLED.iter().filter(|info| info.family == pack).collect();
    styles.sort_by_key(|info| std::cmp::Reverse(info.ending.len()));
    styles.into_iter().find_map(|info| {
        let name = name.strip_suffix(info.ending.as_str())?;
        let bundled = Bundled::get(&info.id)?;
        let without_size = || {
            let (name, size) = name.rsplit_once('-')?;
            size.parse::<u8>().ok()?;
            bundled.svg(name)
        };
        bundled.svg(name).or_else(without_size).map(Found::Bundled)
    })
}

/// The icon as SVG, in `currentColor` when it has one color. Pixels are wrapped in an SVG.
pub fn icon_svg(id: &str) -> Option<String> {
    let path = match find(id)? {
        Found::Bundled(svg) => return Some(svg),
        Found::Own(path) => path,
    };
    let bytes = picture::from_file(&path)?;
    if !is_png(&path) {
        return svg::clean(std::str::from_utf8(&bytes).ok()?);
    }
    let image = picture::decode_pixels(&bytes)?;
    let (width, height) = (image.width(), image.height());
    if width.max(height) > MAX_PNG_SIDE {
        return None;
    }
    let data = BASE64_STANDARD.encode(bytes);
    Some(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 {width} {height}"><image width="{width}" height="{height}" xlink:href="data:image/png;base64,{data}"/></svg>"#
    ))
}

/// The icon with its colors, not multiplied by alpha, if it has more than one. Others are drawn in
/// the color that is wanted.
pub fn colorful_icon(id: &str, side: u32) -> Option<image::RgbaImage> {
    // The bundled ones all have one.
    if !matches!(find(id)?, Found::Own(_)) {
        return None;
    }
    let icon = draw(id, side.clamp(1, MAX_PNG_SIDE))?;
    if icon.one_color {
        return None;
    }
    let (width, height) = (icon.picture.width, icon.picture.height);
    let pixels = picture::divide(icon.picture.pixels.clone());
    image::RgbaImage::from_raw(width, height, pixels)
}

fn is_png(path: &Path) -> bool {
    path.extension()
        .is_some_and(|kind| kind.eq_ignore_ascii_case("png"))
}

pub struct Icon {
    pub picture: Picture,
    /// Colorful icons of the user stay as they are.
    pub one_color: bool,
}

pub fn draw(id: &str, side: u32) -> Option<Arc<Icon>> {
    let icon = match find(id)? {
        Found::Bundled(svg) => Icon {
            picture: svg::draw(&svg, side, side, Fit::Inside)?,
            one_color: true,
        },
        Found::Own(path) => {
            let bytes = picture::from_file(&path)?;
            let picture = picture::decode(&bytes, side, side, Fit::Inside)?;
            Icon {
                one_color: has_one_color(&picture),
                picture,
            }
        }
    };
    Some(Arc::new(icon))
}

fn has_one_color(picture: &Picture) -> bool {
    let mut lowest = [255_u8; 3];
    let mut highest = [0_u8; 3];
    // Colors of nearly invisible pixels are not exact.
    for pixel in picture
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[3] > 100)
    {
        for channel in 0..3 {
            let color = (u32::from(pixel[channel]) * 255 / u32::from(pixel[3])).min(255) as u8;
            lowest[channel] = lowest[channel].min(color);
            highest[channel] = highest[channel].max(color);
        }
    }
    (0..3).all(|channel| highest[channel].saturating_sub(lowest[channel]) < 24)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_packs_are_there() {
        let listed: Vec<&str> = BUNDLED.iter().map(|pack| pack.id.as_str()).collect();
        let built_in: Vec<&str> = FILES.iter().map(|(id, _)| *id).collect();
        assert_eq!(listed, built_in);
        for info in BUNDLED.iter() {
            let names = icon_names(&info.id, "");
            assert_eq!(names.len(), info.count, "{}", info.id);
            for name in names.iter().step_by(names.len() / 50 + 1) {
                assert!(icon_svg(name).is_some(), "{name}");
                let icon = draw(name, 48).unwrap_or_else(|| panic!("{name}"));
                assert!(icon.picture.pixels.iter().any(|&byte| byte > 0), "{name}");
            }
        }
    }

    #[test]
    fn every_line_can_be_found() {
        for (id, _) in FILES {
            let pack = Bundled::get(id).unwrap();
            for line in pack.lines() {
                assert!(pack.svg(line.name).is_some(), "{id}:{}", line.name);
            }
            assert!(pack.find("").is_none());
            assert!(pack.find("zzzzzz").is_none());
        }
    }

    #[test]
    fn names_from_iconify_work_too() {
        assert_eq!(icon_svg("ph:play-bold"), icon_svg("ph-bold:play"));
        assert_eq!(
            icon_svg("fluent:play-24-filled"),
            icon_svg("fluent-fill:play")
        );
        assert_eq!(icon_svg("mingcute:play-line"), icon_svg("mingcute:play"));
        assert!(icon_svg("ph-bold:play").is_some());
        for bad in [
            "",
            ":",
            "ph:",
            "ph",
            "ph:no-such-icon",
            "nothing:play",
            "ph:../play",
        ] {
            assert_eq!(icon_svg(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_best_names_come_first() {
        assert_eq!(icon_names("ph-bold", "play")[0], "ph-bold:play");
        assert_eq!(
            icon_names("simple-icons", "Spotify"),
            ["simple-icons:spotify"]
        );
        assert!(icon_names("", "microphone slash").contains(&"ph:microphone-slash".into()));
        assert!(icon_names("ph", "no such thing").is_empty());
        assert!(icon_names("simple-icons", "elgato").is_empty());
    }

    #[test]
    fn packs_of_the_user() {
        let folder = std::env::temp_dir().join(format!("usrdeck-icons-{}", std::process::id()));
        for pack in ["mine", "ph", "empty", "image", "told", "broken"] {
            fs::create_dir_all(folder.join(pack)).unwrap();
        }
        fs::write(folder.join("ph/play.svg"), "<svg/>").unwrap();
        fs::write(folder.join("mine/one.svg"), "<svg/>").unwrap();
        fs::write(folder.join("mine/two.PNG"), "").unwrap();
        fs::write(folder.join("mine/notes.txt"), "").unwrap();
        for pack in ["image", "told", "broken"] {
            fs::write(folder.join(pack).join("one.svg"), "<svg/>").unwrap();
        }
        let about = r#"{"family":"set","name":"Set","style":"Bold","license":"MIT","more":1}"#;
        fs::write(folder.join("told/pack.json"), about).unwrap();
        fs::write(folder.join("broken/pack.json"), r#"{"name":5}"#).unwrap();
        let packs = Packs::read(&folder);
        fs::remove_dir_all(&folder).unwrap();
        let [broken, mine, told] = &packs.infos[BUNDLED.len()..] else {
            panic!("not three packs");
        };
        assert_eq!(
            (broken.id.as_str(), broken.name.as_str()),
            ("broken", "broken")
        );
        assert_eq!((mine.id.as_str(), mine.family.as_str()), ("mine", "mine"));
        assert_eq!((told.id.as_str(), told.family.as_str()), ("told", "set"));
        assert_eq!((told.name.as_str(), told.style.as_str()), ("Set", "Bold"));
        assert_eq!((told.license.as_str(), told.author.as_str()), ("MIT", ""));
        assert_eq!(told.count, 1);
        let names: Vec<&String> = packs.own["mine"].keys().collect();
        assert_eq!(names, ["one", "two"]);
    }

    #[test]
    fn colorful_icons_are_noticed() {
        let icon = |fill: &str| {
            let svg = format!(
                r##"<svg viewBox="0 0 8 8"><circle cx="3" cy="3" r="3" fill="#f00"/><circle cx="6" cy="6" r="2" fill="{fill}"/></svg>"##
            );
            has_one_color(&svg::draw(&svg, 32, 32, Fit::Inside).unwrap())
        };
        assert!(icon("#f00"));
        assert!(!icon("#00f"));
    }
}
