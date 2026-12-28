// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Single items, slideshows, if blocks and folders in a file of their own, to pass them on. Inside
//! is a small profile: its first page has only what was chosen, and the others are folders.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use usrdeck_core::action::{ActionInfo, Field, FieldKind};
use usrdeck_core::block::{Block, ConditionInfo, DEEPEST, MOST_BRANCHES, MOST_TESTS};
use usrdeck_core::file::Problem;
use usrdeck_core::file::kinds::{ITEM, PROFILE};
use usrdeck_core::grant::DATA;
use usrdeck_core::model::{DeckInfo, FORMAT, Item, Page, Profile, Widget};
use usrdeck_core::show::Stretch;
use usrdeck_pictures::Store;

use crate::known::FOLDER;
use crate::pictures::Pictures;
use crate::{Report, each_item, new_id, own, read_file, without_repeats, write_file};

mod contents;
mod place;
#[cfg(test)]
mod tests;

pub use contents::{Content, ContentKind, Missing};
pub use place::{Placed, Refused};

/// The ending of the files.
pub const EXTENSION: &str = "usrdeckitem";
const KIND: &str = "usrdeck-item";
const LARGEST_FILE: u64 = 64 * 1024 * 1024;
const MOST_PAGES: usize = 500;

/// A place on a page. All numbers count from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Spot {
    Key(u8),
    Dial(u8),
    /// Any pixel of a widget, or where a new one starts.
    Strip(u32),
    /// Behind the whole strip.
    Background,
}

impl fmt::Display for Spot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Key(key) => write!(f, "key {}", u32::from(*key) + 1),
            Self::Dial(dial) => write!(f, "dial {}", u32::from(*dial) + 1),
            Self::Strip(x) => write!(f, "the touch strip at {x} pixels"),
            Self::Background => f.write_str("the background of the touch strip"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct At {
    /// None: what is pinned to all pages.
    pub page: Option<String>,
    /// None: the page itself. A place of a slideshow or block then means all of it.
    pub inside: Option<Inside>,
}

/// One slide or branch, for single items on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inside {
    Slide { show: String, slide: usize },
    Branch { block: String, branch: usize },
}

/// What the daemon offers now.
#[derive(Clone, Copy, Debug, Default)]
pub struct Known<'a> {
    pub actions: &'a [ActionInfo],
    pub conditions: &'a [ConditionInfo],
}

impl<'a> Known<'a> {
    fn action(self, id: &str) -> Option<&'a ActionInfo> {
        self.actions.iter().find(|info| info.id == id)
    }

    /// Of an action or a condition: its name and its settings.
    fn get(self, id: &str) -> Option<(&'a str, &'a [Field])> {
        let action = self.action(id);
        action
            .map(|info| (info.name.as_str(), info.fields.as_slice()))
            .or_else(|| {
                let info = self.conditions.iter().find(|info| info.id == id)?;
                Some((info.name.as_str(), info.fields.as_slice()))
            })
    }
}

/// The deck that something was made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Grid {
    columns: u8,
    rows: u8,
    #[serde(default)]
    touch_keys: u8,
    #[serde(default)]
    dials: u8,
    /// The width, 0 without a strip.
    #[serde(default)]
    strip: u32,
}

impl Grid {
    fn of(deck: &DeckInfo) -> Self {
        Self {
            columns: deck.columns,
            rows: deck.rows,
            touch_keys: deck.touch_keys,
            dials: deck.dials,
            strip: deck.strip.map_or(0, |(width, _)| width),
        }
    }

    fn keys(self) -> u8 {
        let keys = self.columns.saturating_mul(self.rows);
        keys.saturating_add(self.touch_keys)
    }

    /// Column and row. Touch keys are a row of their own below the others.
    fn position(self, key: u8) -> (i32, i32) {
        let columns = self.columns.max(1);
        let below = self.columns.saturating_mul(self.rows);
        if key >= below {
            return (i32::from(key - below), i32::from(self.rows));
        }
        (i32::from(key % columns), i32::from(key / columns))
    }

    fn key_at(self, (column, row): (i32, i32)) -> Option<u8> {
        let (column, row) = (u8::try_from(column).ok()?, u8::try_from(row).ok()?);
        let width = match row {
            row if row < self.rows => self.columns,
            row if row == self.rows => self.touch_keys,
            _ => 0,
        };
        let key = row.checked_mul(self.columns)?.checked_add(column)?;
        (column < width).then_some(key)
    }

    /// The dials whose middle is below this part of the strip.
    fn dials_below(self, x: u32, width: u32) -> Vec<u8> {
        let each = self.strip / u32::from(self.dials.max(1));
        let part = x..x.saturating_add(width);
        let is_below = |dial: &u8| part.contains(&(u32::from(*dial) * each + each / 2));
        (0..self.dials)
            .filter(|dial| each > 0 && is_below(dial))
            .collect()
    }
}

/// Something that somebody shares, or that comes from a file.
#[derive(Clone, Debug, PartialEq)]
pub struct Shared {
    /// The first page is what was chosen, in its places. The others are in folders on it.
    profile: Profile,
    deck: Grid,
    /// Of actions and conditions, for a computer that does not know them.
    names: BTreeMap<String, String>,
    /// What does not come along, for people.
    pub notes: Vec<String>,
}

#[derive(Serialize)]
struct File<'a> {
    kind: &'static str,
    deck: Grid,
    names: &'a BTreeMap<String, String>,
    profile: Profile,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Read {
    pub shared: Shared,
    /// What could not be taken over, for people.
    pub notes: Vec<String>,
}

/// A page, or a slide or branch as if it was one.
struct Area {
    page: Page,
    limits: Option<Limits>,
}

/// The places of a slideshow or block.
struct Limits {
    keys: Vec<u8>,
    strip: Option<Stretch>,
    dial: Option<u8>,
    background: bool,
}

fn page_of<'a>(profile: &'a Profile, at: &At) -> Result<&'a Page, String> {
    match &at.page {
        None => Ok(&profile.pinned),
        Some(id) => {
            let page = profile.page(id);
            page.ok_or_else(|| "this page is not there any more".into())
        }
    }
}

impl Area {
    fn of(page: &Page, inside: Option<&Inside>) -> Result<Self, String> {
        let gone = || "this slide or condition is not there any more".to_string();
        Ok(match inside {
            None => Self {
                page: page.clone(),
                limits: None,
            },
            Some(Inside::Slide { show, slide }) => {
                let show = page.show(show).ok_or_else(gone)?;
                let slide = show.slides.get(*slide).ok_or_else(gone)?;
                Self {
                    page: Page {
                        keys: slide.keys.clone(),
                        strip: slide.strip.clone(),
                        ..Page::default()
                    },
                    limits: Some(Limits {
                        keys: show.keys.clone(),
                        strip: show.strip,
                        dial: None,
                        background: false,
                    }),
                }
            }
            Some(Inside::Branch { block, branch }) => {
                let block = page.block(block).ok_or_else(gone)?;
                let branch = block.branches.get(*branch).ok_or_else(gone)?;
                Self {
                    page: Page {
                        keys: branch.keys.clone(),
                        dials: block.dial.into_iter().zip(branch.dial.clone()).collect(),
                        strip: branch.strip.clone(),
                        strip_background: branch.background.clone(),
                        ..Page::default()
                    },
                    limits: Some(Limits {
                        keys: block.keys.clone(),
                        strip: block.strip,
                        dial: block.dial,
                        background: block.background,
                    }),
                }
            }
        })
    }
}

fn folder_of(item: &Item) -> Option<&str> {
    let page = item.settings.get("page").and_then(Value::as_str);
    page.filter(|page| item.action == FOLDER && !page.is_empty())
}

/// Takes what is in these places, with the folders that open there. `name` is for the file and is
/// all that says where it comes from. What the pages of code items keep for themselves stays here.
pub fn pick(
    profile: &Profile,
    at: &At,
    spots: &[Spot],
    deck: &DeckInfo,
    name: &str,
    known: Known,
) -> Result<Shared, String> {
    let source = page_of(profile, at)?;
    let area = Area::of(source, at.inside.as_ref())?;
    let mut content = Page {
        id: new_id(),
        ..Page::default()
    };
    for spot in spots {
        if !take(&area.page, *spot, &mut content) {
            return Err(format!("there is nothing on {spot}"));
        }
    }
    if content.is_empty() {
        return Err("nothing is chosen".into());
    }
    content.strip.sort_by_key(|widget| widget.x);
    let mut picked = Profile {
        format: FORMAT,
        id: "item".into(),
        name: contents::clean(name),
        pages: with_folders(profile, source, content),
        pinned: Page::default(),
    };
    let mut names = BTreeMap::new();
    let mut prepare = |id: &str, settings: &mut Value| {
        let Some((name, fields)) = known.get(id) else {
            return;
        };
        names.insert(id.to_string(), name.to_string());
        let mut kinds = fields.iter().map(|field| &field.kind);
        if kinds.any(|kind| matches!(kind, FieldKind::Code { .. }))
            && let Some(settings) = settings.as_object_mut()
        {
            settings.remove(DATA);
        }
    };
    each_item(&mut picked, |item| {
        prepare(&item.action, &mut item.settings)
    });
    let blocks = picked.all_pages_mut().flat_map(|page| &mut page.blocks);
    for test in blocks.flat_map(Block::tests_mut) {
        prepare(&test.kind, &mut test.settings);
    }
    let notes = left_behind(profile, &picked);
    Ok(Shared {
        profile: picked,
        deck: Grid::of(deck),
        names,
        notes,
    })
}

/// Copies what is there to the other page, once. False: there is nothing.
fn take(from: &Page, spot: Spot, to: &mut Page) -> bool {
    let (show, block) = match spot {
        Spot::Key(key) => (from.show_on_key(key), from.block_on_key(key)),
        Spot::Dial(dial) => (None, from.block_on_dial(dial)),
        Spot::Strip(x) => (from.show_at(x), from.block_at(x)),
        Spot::Background => (None, from.block_behind()),
    };
    if let Some(show) = show {
        if to.show(&show.id).is_none() {
            to.shows.push(show.clone());
        }
        return true;
    }
    if let Some(block) = block {
        if to.block(&block.id).is_none() {
            to.blocks.push(block.clone());
        }
        return true;
    }
    let widget = match spot {
        Spot::Strip(x) => from.widget_at(x),
        Spot::Dial(dial) => {
            let mut strip = from.strip.iter();
            strip.find(|widget| widget.dials.contains(&dial))
        }
        _ => None,
    };
    if let Some(widget) = widget {
        if to.widget_at(widget.x).is_none() {
            to.strip.push(widget.clone());
        }
        return true;
    }
    match spot {
        Spot::Key(key) => {
            let item = from.keys.get(&key).cloned();
            item.map(|item| to.keys.insert(key, item)).is_some()
        }
        Spot::Dial(dial) => {
            let item = from.dials.get(&dial).cloned();
            item.map(|item| to.dials.insert(dial, item)).is_some()
        }
        Spot::Background => {
            to.strip_background.clone_from(&from.strip_background);
            to.strip_background.is_some()
        }
        Spot::Strip(_) => false,
    }
}

/// This page, and then all pages that its folders open, at any depth.
fn with_folders(profile: &Profile, source: &Page, content: Page) -> Vec<Page> {
    // A folder key can also lead back to where it is.
    let around = profile.path(&source.id);
    let around: HashSet<&str> = around.iter().map(|page| page.id.as_str()).collect();
    let root = content.id.clone();
    let mut pages = vec![content];
    let mut at = 0;
    while at < pages.len() {
        let items = pages[at].items().flat_map(Item::with_extras);
        let goals: Vec<String> = items.filter_map(folder_of).map(Into::into).collect();
        for goal in goals {
            if around.contains(goal.as_str()) {
                continue;
            }
            let inside = profile.inside(&goal);
            for page in &profile.pages {
                let id = page.id.as_str();
                if (id == goal || inside.contains(id))
                    && pages.iter().all(|other| other.id != id)
                {
                    pages.push(page.clone());
                }
            }
        }
        at += 1;
    }
    let ids: HashSet<String> = pages.iter().map(|page| page.id.clone()).collect();
    for page in &mut pages[1..] {
        if !page.parent.as_ref().is_some_and(|id| ids.contains(id)) {
            page.parent = Some(root.clone());
        }
    }
    pages
}

/// Items that lead somewhere that does not come along.
fn left_behind(profile: &Profile, picked: &Profile) -> Vec<String> {
    let mut notes = Vec::new();
    let items = picked.pages.iter().flat_map(Page::items);
    for item in items.flat_map(Item::with_extras) {
        let setting = |key| item.settings.get(key).and_then(Value::as_str);
        let is_left = |page: &str| profile.page(page).is_some() && picked.page(page).is_none();
        match item.action.as_str() {
            "builtin/page" if setting("to").is_some_and(is_left) => {
                notes.push("It opens a page that is not in the file.".into());
            }
            "builtin/profile" if setting("profile").is_some_and(|id| !id.is_empty()) => {
                notes.push("It opens a profile that is not in the file.".into());
            }
            _ => {}
        }
    }
    without_repeats(notes)
}

impl Shared {
    /// For people, also for the name of a file.
    pub fn name(&self) -> &str {
        &self.profile.name
    }

    /// Writes the file with the pictures inside.
    pub fn write(&self, path: &Path) -> Result<Report, String> {
        self.write_from(path, &Store::default())
    }

    fn write_from(&self, path: &Path, store: &Store) -> Result<Report, String> {
        let mut profile = self.profile.clone();
        let mut notes = self.notes.clone();
        notes.append(&mut own::embed(&mut profile, store));
        let file = File {
            kind: KIND,
            deck: self.deck,
            names: &self.names,
            profile,
        };
        let text = ITEM.to_text(&file)?;
        if text.len() as u64 > LARGEST_FILE {
            return Err("the pictures in it are too large for one file".into());
        }
        write_file(path, text.as_bytes())?;
        Ok(Report {
            files: vec![path.to_path_buf()],
            notes: without_repeats(notes),
        })
    }
}

/// Whether this is such a file, and not a profile.
pub(crate) fn is_item(value: &Value) -> bool {
    value["kind"] == KIND
}

/// Reads and checks a file. Its pictures go into the store of `usrdeck-pictures`, and nothing else
/// changes.
pub fn read(path: &Path) -> Result<Read, String> {
    read_into(path, &Store::default())
}

fn read_into(path: &Path, store: &Store) -> Result<Read, String> {
    const OTHER: &str = "this is no file with a part of a page";
    let bytes = read_file(path, LARGEST_FILE)?;
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| OTHER)?;
    if !is_item(&value) {
        return Err(match value.get("usrdeck") {
            Some(_) => "this is a whole profile, so import it as one".into(),
            None => OTHER.into(),
        });
    }
    let damaged = |error: String| format!("this file is damaged: {error}");
    let words = |problem| match problem {
        Problem::Newer(_) => "this file was made with a newer usrdeck".into(),
        problem => damaged(problem.to_string()),
    };
    let mut file: Value = ITEM.open(value).map_err(words)?;
    let mut get = |key: &str| file.get_mut(key).map(Value::take).unwrap_or_default();
    let json = |error: serde_json::Error| damaged(error.to_string());
    let deck: Grid = serde_json::from_value(get("deck")).map_err(json)?;
    let names: BTreeMap<String, String> = serde_json::from_value(get("names")).map_err(json)?;
    let mut profile: Profile = PROFILE.open(get("profile")).map_err(words)?;
    profile.pinned = Page::default();
    profile.name = contents::clean(&profile.name);
    if profile.pages.len() > MOST_PAGES {
        return Err(damaged("it has too many pages".into()));
    }
    for page in &mut profile.pages {
        tidy(page).map_err(damaged)?;
    }
    let mut pictures = Pictures::new(store);
    let is_there = |page: &Page| !place::Places::of(page).is_empty();
    let first = profile.pages.first();
    if !first.is_some_and(|page| is_there(page) && place::Places::of(page).are_on(deck)) {
        return Err(damaged("what is in it has no place".into()));
    }
    own::check(&mut profile, &mut pictures);
    if !is_there(&profile.pages[0]) {
        return Err(damaged("what is in it has no place".into()));
    }
    let shared = Shared {
        profile,
        deck,
        names,
        notes: Vec::new(),
    };
    Ok(Read {
        shared,
        notes: without_repeats(pictures.notes),
    })
}

/// Takes away what a slideshow or block has outside of its places. The daemon would refuse the
/// whole page.
fn tidy(page: &mut Page) -> Result<(), String> {
    let tidy_keys = |keys: &mut Vec<u8>| {
        let mut seen = HashSet::new();
        keys.retain(|key| seen.insert(*key));
    };
    let is_inside = |widget: &Widget, strip: Option<Stretch>| {
        let end = widget.x.saturating_add(widget.width);
        strip.is_some_and(|own| own.x <= widget.x && end <= own.range().end)
    };
    for show in &mut page.shows {
        tidy_keys(&mut show.keys);
        for slide in &mut show.slides {
            slide.keys.retain(|key, _| show.keys.contains(key));
            slide.strip.retain(|widget| is_inside(widget, show.strip));
        }
    }
    for block in &mut page.blocks {
        tidy_keys(&mut block.keys);
        let count = block.branches.len();
        if count > MOST_BRANCHES {
            return Err("it has too many conditions".into());
        }
        for (at, branch) in block.branches.iter_mut().enumerate() {
            let is_wrong = match &branch.when {
                None => at + 1 < count,
                Some(when) => when.depth() > DEEPEST || when.tests().len() > MOST_TESTS,
            };
            if is_wrong {
                return Err("its conditions do not work".into());
            }
            branch.id = new_id();
            branch.keys.retain(|key, _| block.keys.contains(key));
            branch.strip.retain(|widget| is_inside(widget, block.strip));
            branch.dial = branch.dial.take().filter(|_| block.dial.is_some());
            branch.background = branch.background.take().filter(|_| block.background);
        }
    }
    Ok(())
}
