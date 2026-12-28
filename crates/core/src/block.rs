// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! If blocks: a place on a page that shows the first branch whose condition is true.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::action::Field;
use crate::model::{Item, Page, Widget, by_number};
use crate::show::{Change, Runs, Show, Slide, Stretch};
use crate::span::{Grid, Spread};

/// More is not saved.
pub const MOST_BRANCHES: usize = 8;
/// In one branch, however they are put together.
pub const MOST_TESTS: usize = 16;
/// How many groups can be inside of each other.
pub const DEEPEST: usize = 3;

/// These spaces belong to the block. No other item of the page can be there. A block cannot be on
/// a slide or in another block. When no branch fits, the place is empty, and what is pinned there
/// shows through.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Block {
    /// Unique in the profile, also among slideshows.
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strip: Option<Stretch>,
    /// A dial that has no widget.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dial: Option<u8>,
    /// What lies behind the whole strip.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub background: bool,
    /// Only for keys and the strip.
    pub change: Change,
    pub branches: Vec<Branch>,
}

/// What the block shows, only in its own places.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Branch {
    /// Unique in the block.
    pub id: String,
    /// None: always. Only the last branch can have none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<Condition>,
    #[serde(
        deserialize_with = "by_number",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub keys: BTreeMap<u8, Item>,
    /// `Widget::x` counts from the start of the whole strip.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub strip: Vec<Widget>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dial: Option<Item>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<Item>,
}

/// A single test has no group around it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Condition {
    All { all: Vec<Condition> },
    Any { any: Vec<Condition> },
    Not { not: Box<Condition> },
    Test(Test),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Test {
    /// Unique like `Item::id`, and different from all of them. The user allows code by it.
    pub id: String,
    /// `ConditionInfo::id`
    pub kind: String,
    #[serde(default)]
    pub settings: Value,
}

/// A kind of test, which a provider offers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConditionInfo {
    /// `provider/condition`
    pub id: String,
    pub name: String,
    /// The heading in the list.
    pub category: String,
    #[serde(default)]
    pub note: String,
    /// `pack:name` or a path.
    pub icon: String,
    /// With the keys of fields, such as `{program} is open`. Empty: the name says enough.
    #[serde(default)]
    pub sentence: String,
    #[serde(default)]
    pub fields: Vec<Field>,
    /// The address of a page that explains more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
}

/// What a block of the open page shows now, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockState {
    pub block: String,
    /// The branch, counted from 0. None: none of them.
    pub open: Option<u32>,
    /// Somebody chose it, see `ipc::Call::HoldBranch`.
    pub is_held: bool,
    /// All tests of the block, from the first branch to the last.
    pub tests: Vec<TestState>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestState {
    pub id: String,
    /// None: unknown, which counts as false.
    pub value: Option<bool>,
    /// Why it is unknown, or what more there is to say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl Condition {
    /// `value` tells about one test. Something unknown stays unknown unless the others decide.
    pub fn value(&self, value: &impl Fn(&Test) -> Option<bool>) -> Option<bool> {
        let group = |conditions: &[Self], decisive: bool| {
            let mut is_known = true;
            for condition in conditions {
                match condition.value(value) {
                    Some(value) if value == decisive => return Some(decisive),
                    Some(_) => {}
                    None => is_known = false,
                }
            }
            is_known.then_some(!decisive)
        };
        match self {
            // An empty group is not finished yet.
            Self::All { all: list } | Self::Any { any: list } if list.is_empty() => None,
            Self::All { all } => group(all, false),
            Self::Any { any } => group(any, true),
            Self::Not { not } => not.value(value).map(|value| !value),
            Self::Test(test) => value(test),
        }
    }

    fn inside(&self) -> &[Self] {
        match self {
            Self::All { all: list } | Self::Any { any: list } => list,
            Self::Not { not } => std::slice::from_ref(&**not),
            Self::Test(_) => &[],
        }
    }

    pub fn tests(&self) -> Vec<&Test> {
        match self {
            Self::Test(test) => vec![test],
            _ => self.inside().iter().flat_map(Self::tests).collect(),
        }
    }

    pub fn tests_mut(&mut self) -> Vec<&mut Test> {
        match self {
            Self::Test(test) => vec![test],
            Self::All { all: list } | Self::Any { any: list } => {
                list.iter_mut().flat_map(Self::tests_mut).collect()
            }
            Self::Not { not } => not.tests_mut(),
        }
    }

    /// How many groups are inside of each other.
    pub fn depth(&self) -> usize {
        match self {
            Self::Test(_) => 0,
            _ => 1 + self.inside().iter().map(Self::depth).max().unwrap_or(0),
        }
    }
}

impl Branch {
    pub fn items(&self) -> impl Iterator<Item = &Item> {
        let widgets = self.strip.iter().map(|widget| &widget.item);
        let others = self.dial.iter().chain(&self.background);
        self.keys.values().chain(widgets).chain(others)
    }

    pub fn items_mut(&mut self) -> impl Iterator<Item = &mut Item> {
        let widgets = self.strip.iter_mut().map(|widget| &mut widget.item);
        let others = self.dial.iter_mut().chain(&mut self.background);
        self.keys.values_mut().chain(widgets).chain(others)
    }

    pub fn tests(&self) -> Vec<&Test> {
        self.when.as_ref().map(Condition::tests).unwrap_or_default()
    }
}

impl Block {
    pub fn tests(&self) -> impl Iterator<Item = &Test> {
        self.branches.iter().flat_map(Branch::tests)
    }

    pub fn tests_mut(&mut self) -> impl Iterator<Item = &mut Test> {
        let conditions = self.branches.iter_mut().flat_map(|branch| &mut branch.when);
        conditions.flat_map(Condition::tests_mut)
    }

    /// The first branch that fits. None: no branch does.
    pub fn choose(&self, value: impl Fn(&Test) -> Option<bool>) -> Option<usize> {
        self.branches.iter().position(|branch| {
            let when = branch.when.as_ref();
            when.is_none_or(|when| when.value(&value) == Some(true))
        })
    }

    /// The branch for when nothing else fits.
    pub fn otherwise(&self) -> Option<usize> {
        let mut branches = self.branches.iter();
        branches.position(|branch| branch.when.is_none())
    }

    /// The slide of a branch in `as_show`. None: the empty one.
    pub fn slide(&self, open: Option<usize>) -> usize {
        let count = self.branches.len();
        open.map_or(count, |open| open.min(count))
    }

    /// Its keys and its part of the strip as a slideshow with the same id: a slide for each
    /// branch, and an empty one at the end. What is `pinned` fills places without an item that no
    /// other item covers on this deck.
    pub fn as_show(&self, pinned: &Page, grid: Grid) -> Show {
        let empty = Branch::default();
        let slides = self.branches.iter().chain([&empty]).map(|branch| {
            let spread = Spread::new(&branch.keys, [self.keys.as_slice()].into_iter(), grid);
            let own = pinned
                .keys
                .iter()
                .filter(|(key, _)| self.keys.contains(key) && !spread.is_covered(**key));
            let mut keys: BTreeMap<u8, Item> = own.map(|(key, it)| (*key, it.clone())).collect();
            keys.extend(branch.keys.iter().map(|(key, it)| (*key, it.clone())));
            let mut strip = branch.strip.clone();
            if let Some(own) = self.strip.filter(|_| strip.is_empty()) {
                let is_inside = |widget: &&Widget| {
                    let end = widget.x.saturating_add(widget.width);
                    own.x <= widget.x && end <= own.range().end
                };
                strip.extend(pinned.strip.iter().filter(is_inside).cloned());
            }
            Slide {
                keys,
                strip,
                ..Slide::default()
            }
        });
        Show {
            id: self.id.clone(),
            name: self.name.clone(),
            keys: self.keys.clone(),
            strip: self.strip,
            every: None,
            changes_on: Vec::new(),
            runs: Runs::No,
            change: self.change,
            slides: slides.collect(),
        }
    }

    pub(crate) fn overlaps(&self, x: u32, width: u32) -> bool {
        self.strip
            .is_some_and(|own| x < own.range().end && own.x < x.saturating_add(width))
    }
}

impl Page {
    pub fn block(&self, id: &str) -> Option<&Block> {
        self.blocks.iter().find(|block| block.id == id)
    }

    pub fn block_on_key(&self, key: u8) -> Option<&Block> {
        self.blocks.iter().find(|block| block.keys.contains(&key))
    }

    pub fn block_on_dial(&self, dial: u8) -> Option<&Block> {
        self.blocks.iter().find(|block| block.dial == Some(dial))
    }

    /// The block at a place on the strip.
    pub fn block_at(&self, x: u32) -> Option<&Block> {
        self.blocks.iter().find(|block| block.overlaps(x, 1))
    }

    pub fn block_behind(&self) -> Option<&Block> {
        self.blocks.iter().find(|block| block.background)
    }

    /// The page with the open branches in place of the blocks. Those on keys and the strip are
    /// slideshows then, see `Block::as_show`, and `Block::slide` is the open slide. The page has
    /// its pinned items already, see `with_pinned`.
    #[must_use]
    pub fn with_blocks(
        &self,
        pinned: &Self,
        grid: Grid,
        open: impl Fn(&Block) -> Option<usize>,
    ) -> Self {
        let mut page = Self {
            blocks: Vec::new(),
            ..self.clone()
        };
        for block in &self.blocks {
            let branch = open(block).and_then(|open| block.branches.get(open));
            if !block.keys.is_empty() || block.strip.is_some() {
                page.shows.push(block.as_show(pinned, grid));
            }
            let item = branch.and_then(|branch| branch.dial.as_ref());
            if let (Some(dial), Some(item)) = (block.dial, item) {
                page.dials.insert(dial, item.clone());
            }
            let item = branch.and_then(|branch| branch.background.as_ref());
            if let Some(item) = item.filter(|_| block.background) {
                page.strip_background = Some(item.clone());
            }
        }
        page
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::model::Profile;

    fn item(id: &str) -> Item {
        serde_json::from_value(json!({"id": id, "action": "builtin/clock"})).unwrap()
    }

    fn test(id: &str) -> Condition {
        serde_json::from_value(json!({"id": id, "kind": "when/program"})).unwrap()
    }

    fn block() -> Block {
        let branch = |id: &str, when| Branch {
            id: id.into(),
            when,
            keys: [(1, item(id))].into(),
            dial: Some(item(&format!("{id}-dial"))),
            ..Branch::default()
        };
        Block {
            id: "block".into(),
            keys: vec![1, 2],
            strip: Some(Stretch { x: 200, width: 400 }),
            dial: Some(3),
            branches: vec![branch("a", Some(test("t"))), branch("b", Some(test("u")))],
            ..Block::default()
        }
    }

    #[test]
    fn conditions_with_something_unknown() {
        let value = |test: &Test| match test.id.as_str() {
            "yes" => Some(true),
            "no" => Some(false),
            _ => None,
        };
        let of = |json: Value| {
            let condition: Condition = serde_json::from_value(json.clone()).unwrap();
            assert_eq!(serde_json::to_value(&condition).unwrap(), json);
            condition.value(&value)
        };
        let one = |id: &str| json!({"id": id, "kind": "a/b", "settings": null});
        assert_eq!(of(one("yes")), Some(true));
        assert_eq!(of(json!({"not": one("yes")})), Some(false));
        assert_eq!(of(json!({"not": one("?")})), None);
        assert_eq!(of(json!({"all": [one("?"), one("no")]})), Some(false));
        assert_eq!(of(json!({"all": [one("?"), one("yes")]})), None);
        assert_eq!(of(json!({"any": [one("?"), one("yes")]})), Some(true));
        assert_eq!(of(json!({"any": [one("?"), one("no")]})), None);
        assert_eq!(of(json!({"all": []})), None);
        let deep = json!({"any": [{"not": {"all": [one("a"), one("b")]}}, one("c")]});
        let deep: Condition = serde_json::from_value(deep).unwrap();
        assert_eq!(deep.depth(), 3);
        assert_eq!(deep.tests().len(), 3);
    }

    #[test]
    fn the_first_branch_that_fits_is_open() {
        let mut block = block();
        assert_eq!(block.choose(|_| Some(true)), Some(0));
        assert_eq!(block.choose(|test| Some(test.id == "u")), Some(1));
        // Unknown counts as false.
        assert_eq!(block.choose(|_| None), None);
        block.branches.push(Branch::default());
        assert_eq!(block.choose(|_| None), Some(2));
        assert_eq!(block.otherwise(), Some(2));
    }

    #[test]
    fn a_pinned_item_shows_through_an_empty_place() {
        let mut page = Page {
            blocks: vec![block()],
            ..Page::default()
        };
        page.blocks[0].branches[1].keys.clear();
        page.blocks[0].branches[1].dial = None;
        let widget = Widget {
            x: 200,
            width: 200,
            dials: vec![1],
            item: item("pinned-widget"),
        };
        let pinned = Page {
            keys: [(1, item("pinned")), (5, item("free"))].into(),
            dials: [(3, item("pinned-dial"))].into(),
            strip: vec![widget],
            ..Page::default()
        };
        let ids = |open: Option<usize>| {
            let all = page.with_pinned(&pinned, Grid::default());
            // The space belongs to the block, so nothing pinned is there twice.
            assert!(all.strip.is_empty() && !all.keys.contains_key(&1));
            let all = all.with_blocks(&pinned, Grid::default(), |_| open);
            let all = all.with_slides(|_| page.blocks[0].slide(open));
            let ids: Vec<&str> = all.items().map(|item| item.id.as_str()).collect();
            ids.join(" ")
        };
        assert_eq!(ids(Some(0)), "a free a-dial pinned-widget");
        let empty = "pinned free pinned-dial pinned-widget";
        assert_eq!(ids(Some(1)), empty);
        assert_eq!(ids(None), empty);
    }

    #[test]
    fn a_pinned_block_needs_all_of_its_places() {
        let pinned = Page {
            blocks: vec![block()],
            ..Page::default()
        };
        let count = |page: Page| page.with_pinned(&pinned, Grid::default()).blocks.len();
        assert_eq!(count(Page::default()), 1);
        let taken = Page {
            keys: [(2, item("x"))].into(),
            ..Page::default()
        };
        assert_eq!(count(taken), 0);
        let taken = Page {
            dials: [(3, item("x"))].into(),
            ..Page::default()
        };
        assert_eq!(count(taken), 0);
    }

    #[test]
    fn the_profile_finds_items_in_branches() {
        let mut profile = Profile {
            format: 3,
            id: "p".into(),
            name: "P".into(),
            pages: vec![Page {
                id: "one".into(),
                blocks: vec![block()],
                ..Page::default()
            }],
            pinned: Page::default(),
            soundboards: Vec::new(),
        };
        profile.find_mut("b-dial").unwrap().look.title = Some("x".into());
        assert!(profile.find("b-dial").unwrap().look.title.is_some());
        assert!(!profile.pages[0].is_empty());
        assert!(!profile.pages[0].is_free(250, 10, None));
        // For other programs: what is there without a condition.
        let shown = profile.as_shown(&profile.pages[0], Grid::default(), |_| 0);
        assert_eq!(shown.items().count(), 0);
        profile.pages[0].blocks[0].branches[1].when = None;
        let shown = profile.as_shown(&profile.pages[0], Grid::default(), |_| 0);
        assert_eq!(shown.dial(3).unwrap().id, "b-dial");
    }
}
