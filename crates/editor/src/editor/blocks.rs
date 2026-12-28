// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! If blocks: places that show something else as long as a condition is true. The items of the
//! open branch are on the deck like all others.

use gpui::{AnyElement, ClickEvent, Div, Stateful, div};
use serde_json::{Value, json};
use usrdeck_core::action::Field;
use usrdeck_core::block::{
    Block, BlockState, Branch, Condition, ConditionInfo, DEEPEST, MOST_BRANCHES, MOST_TESTS, Test,
    TestState,
};
use usrdeck_core::show::{Change as Turn, Stretch};

use super::drag::{Dragged, target};
use super::inspector::{drop_button, tool, value_text};
use super::slideshow::spaces;
use super::*;
use crate::document::{TEST, item_of_test};
use crate::icon::Icon;
use crate::menu::Item as Entry;
use crate::theme::Theme;
use crate::widgets::{button, heading, keyboard, segment, segments, tip};

/// The column of the mark in front of each branch.
const NOW: f32 = 8.;
/// Room for "Otherwise if".
const WORD: f32 = 88.;

pub(super) type Choose = Rc<dyn Fn(&mut Editor, &str, &mut Context<Editor>)>;

/// Where a condition is.
#[derive(Clone, Debug)]
pub(super) enum Holder {
    /// On the open branch of this block.
    Branch(String),
    /// `Routine::only_if` of this one.
    OnlyIf(String),
    /// A trigger of a routine.
    Becomes(String, String),
}

/// The block that has all of these places.
pub(super) fn block_of<'a>(page: &'a Page, spots: &[Spot]) -> Option<&'a Block> {
    let one = |spot: &Spot| match spot {
        Spot::Key(key) => page.block_on_key(*key),
        Spot::Gap(x) => page.block_at(*x),
        Spot::Widget(id) => {
            let widget = page.strip.iter().find(|widget| widget.item.id == *id)?;
            page.block_at(widget.x)
        }
        Spot::Dial(dial) => page.block_on_dial(*dial),
        Spot::Background => page.block_behind(),
    };
    let mut blocks = spots.iter().map(one);
    let first = blocks.next()??;
    blocks
        .all(|block| block.is_some_and(|block| block.id == first.id))
        .then_some(first)
}

pub(super) fn new_test(kind: &str) -> Condition {
    Condition::Test(Test {
        id: spot::new_id(),
        kind: kind.into(),
        settings: json!({}),
    })
}

// Conditions. A path leads through the groups; "not" is no step of its own.

/// Without the "not" around it, and whether there was one.
fn bare(condition: &Condition) -> (&Condition, bool) {
    match condition {
        Condition::Not { not } => {
            let (inner, is_not) = bare(not);
            (inner, !is_not)
        }
        _ => (condition, false),
    }
}

fn bare_mut(condition: &mut Condition) -> &mut Condition {
    match condition {
        Condition::Not { not } => bare_mut(not),
        _ => condition,
    }
}

fn list_mut(condition: &mut Condition) -> Option<&mut Vec<Condition>> {
    match bare_mut(condition) {
        Condition::All { all: list } | Condition::Any { any: list } => Some(list),
        _ => None,
    }
}

fn at_path<'a>(condition: &'a mut Condition, path: &[usize]) -> Option<&'a mut Condition> {
    match path {
        [] => Some(condition),
        [first, rest @ ..] => at_path(list_mut(condition)?.get_mut(*first)?, rest),
    }
}

fn set_not(condition: &mut Condition, is_not: bool) {
    let inner = bare(condition).0.clone();
    *condition = if is_not {
        Condition::Not {
            not: Box::new(inner),
        }
    } else {
        inner
    };
}

/// A group of one is no group.
fn remove_at(condition: &mut Condition, path: &[usize]) {
    let Some((last, group)) = path.split_last() else {
        return;
    };
    let Some(group) = at_path(condition, group) else {
        return;
    };
    let Some(list) = list_mut(group) else { return };
    if *last < list.len() {
        list.remove(*last);
    }
    if let [only] = list.as_slice() {
        *bare_mut(group) = only.clone();
        let is_not = bare(group).1;
        set_not(group, is_not);
    }
}

/// None: it can be saved.
fn problem_of(condition: &Condition) -> Option<String> {
    if condition.depth() > DEEPEST {
        return Some("Conditions cannot be nested any deeper.".into());
    }
    let is_long = condition.tests().len() > MOST_TESTS;
    is_long.then(|| format!("A branch can have {MOST_TESTS} conditions at most."))
}

impl Editor {
    // Conditions and what they say now

    pub(super) fn hear_conditions(&mut self, all: Vec<ConditionInfo>, cx: &mut Context<Self>) {
        let infos = all.iter().map(|info| ActionInfo {
            id: format!("{TEST}{}", info.id),
            name: info.name.clone(),
            category: info.category.clone(),
            note: info.note.clone(),
            icon: info.icon.clone(),
            places: Vec::new(),
            width: 0,
            fields: info.fields.clone(),
            settings_page: None,
            help: info.help.clone(),
            menu: None,
            ignores_press: false,
            turns_pressed: false,
            presses_twice: None,
            spans_keys: false,
        });
        self.condition_infos = infos.collect();
        self.conditions = all;
        self.refresh_fields(cx);
    }

    /// The window goes along with the deck, but not away from a branch that is being changed.
    pub(super) fn hear_block(&mut self, state: BlockState, cx: &mut Context<Self>) {
        let (id, open) = (state.block.clone(), state.open.map(|open| open as usize));
        self.document.deck_has_branch(&id, open);
        self.block_states.insert(id.clone(), state);
        self.cut_strip(cx);
        let is_held = self.chosen_block().is_some_and(|chosen| chosen.id == id);
        let is_busy = self.resizing.is_some() || cx.has_active_drag();
        let is_other = self
            .document
            .block(&id)
            .is_some_and(|block| self.document.open_branch(block) != open);
        if !is_held && !is_busy && is_other {
            self.document.go_to_branch(&id, open);
            self.changed(cx);
        }
    }

    /// The deck follows the conditions again after another place was selected.
    pub(super) fn release_branch(&mut self) {
        let chosen = self.chosen_block().map(|block| block.id.clone());
        if let Some(block) = self.held.take_if(|held| Some(&*held) != chosen.as_ref()) {
            self.link.send(Call::HoldBranch {
                block,
                branch: None,
            });
        }
    }

    /// Those of the open branch, for the fields of their settings.
    pub(super) fn open_tests(&self) -> Vec<Item> {
        let Some(block) = self.chosen_block() else {
            return Vec::new();
        };
        let open = self.document.open_branch(block);
        let branch = open.and_then(|open| block.branches.get(open));
        let tests = branch.map(Branch::tests).unwrap_or_default();
        tests.into_iter().map(item_of_test).collect()
    }

    pub(super) fn is_test(&self, id: &str) -> bool {
        self.test_items.iter().any(|test| test.id == id)
    }

    fn state_of(&self, holder: &Holder, test: &str) -> Option<&TestState> {
        let tests = match holder {
            Holder::Branch(id) => &self.block_states.get(id)?.tests,
            Holder::OnlyIf(id) | Holder::Becomes(id, _) => &self.routines.state(id)?.tests,
        };
        tests.iter().find(|state| state.id == test)
    }

    fn value_now(&self, block: &str, test: &str) -> Option<bool> {
        let mut tests = self.block_states.get(block)?.tests.iter();
        tests.find(|state| state.id == test)?.value
    }

    /// The branch that the conditions lead to, whatever the deck shows. None: not known.
    fn branch_now(&self, block: &Block) -> Option<Option<usize>> {
        let state = self.block_states.get(&block.id)?;
        if !state.is_held {
            return Some(state.open.map(|open| open as usize));
        }
        Some(block.choose(|test| self.value_now(&block.id, &test.id)))
    }

    /// One condition as a sentence.
    fn words_of_test(&self, test: &Test) -> String {
        let mut infos = self.conditions.iter();
        let Some(info) = infos.find(|info| info.id == test.kind) else {
            return format!("Unknown condition {}", test.kind);
        };
        if info.sentence.is_empty() {
            return info.name.clone();
        }
        // It follows "If". Names, such as CPU, stay as they are.
        let mut text = info.sentence.clone();
        let mut start = text.chars();
        if let (Some(first), Some(second)) = (start.next(), start.next())
            && first.is_uppercase()
            && !second.is_uppercase()
        {
            text = first.to_lowercase().chain(text.chars().skip(1)).collect();
        }
        for field in &info.fields {
            let value = test.settings.get(&field.key).unwrap_or(&field.default);
            text = text.replace(
                &format!("{{{}}}", field.key),
                &self.words_of_value(&test.kind, field, value),
            );
        }
        text
    }

    pub(super) fn words_of(&self, condition: &Condition) -> String {
        let group = |list: &[Condition], word: &str| {
            let parts = list.iter().map(|one| match one {
                Condition::Test(_) | Condition::Not { .. } => self.words_of(one),
                _ => format!("({})", self.words_of(one)),
            });
            parts.collect::<Vec<_>>().join(word)
        };
        match condition {
            Condition::All { all } => group(all, " and "),
            Condition::Any { any } => group(any, " or "),
            Condition::Not { not } => format!("not ({})", self.words_of(not)),
            Condition::Test(test) => self.words_of_test(test),
        }
    }

    // Blocks

    /// The block that is selected, with its branches.
    pub(super) fn chosen_block(&self) -> Option<&Block> {
        let block = block_of(self.document.page()?, &self.selected)?;
        self.document.block(&block.id)
    }

    /// Whether one of the selected places belongs to a block.
    pub(super) fn has_block(&self) -> bool {
        let Some(page) = self.document.page() else {
            return false;
        };
        let mut spots = self.selected.iter();
        spots.any(|spot| block_of(page, std::slice::from_ref(spot)).is_some())
    }

    /// `keeps`: what is on the selected places is shown when the new condition is true, otherwise
    /// when it is not.
    pub(super) fn make_block(&mut self, kind: &str, keeps: bool, cx: &mut Context<Self>) {
        let Some(page) = self.document.page() else {
            return;
        };
        if self.has_block() {
            return self.tell_problem("One of these places has conditions already.", cx);
        }
        let (keys, stretch) = spaces(page, self.shape, &self.selected);
        let dials: Vec<u8> = self
            .selected
            .iter()
            .filter_map(|spot| match spot {
                Spot::Dial(dial) => Some(*dial),
                _ => None,
            })
            .collect();
        let background = self.selected.contains(&Spot::Background);
        if dials.len() > 1 {
            return self.tell_problem("Select only one dial for this.", cx);
        }
        let meets = |part: Option<Stretch>| {
            part.zip(stretch)
                .is_some_and(|(one, other)| one.x < other.range().end && other.x < one.range().end)
        };
        let mut shows = page.shows.iter();
        if shows.any(|show| meets(show.strip) || keys.iter().any(|key| show.keys.contains(key))) {
            let text = "Conditions do not work inside of a slideshow. End the slideshow first.";
            return self.tell_problem(text, cx);
        }
        if page.blocks.iter().any(|block| meets(block.strip)) {
            return self.tell_problem("One of these places has conditions already.", cx);
        }
        let is_in = |widget: &usrdeck_core::model::Widget| {
            meets(Some(Stretch {
                x: widget.x,
                width: widget.width,
            }))
        };
        let widgets = page.strip.iter().filter(|widget| is_in(widget));
        let dial = dials.first().copied();
        let mut items = widgets
            .map(|widget| &widget.item)
            .chain(keys.iter().filter_map(|key| page.keys.get(key)))
            .chain(dial.and_then(|dial| page.dials.get(&dial)))
            .chain(page.strip_background.iter().filter(|_| background));
        if items.any(|item| self.document.is_pinned(&item.id)) {
            let text = "One of these items is on all pages. Unpin it first.";
            return self.tell_problem(text, cx);
        }
        let id = spot::new_id();
        let first = Branch {
            id: spot::new_id(),
            when: Some(new_test(kind)),
            ..Branch::default()
        };
        self.document.change_raw_page(|page| {
            let taken = keys
                .iter()
                .filter_map(|key| page.keys.remove(key).map(|item| (*key, item)));
            let mut last = Branch {
                id: spot::new_id(),
                keys: taken.collect(),
                ..Branch::default()
            };
            (last.strip, page.strip) = page.strip.drain(..).partition(is_in);
            last.dial = dial.and_then(|dial| page.dials.remove(&dial));
            last.background = page.strip_background.take_if(|_| background);
            let has_items = last.items().next().is_some();
            let mut first = first;
            let mut last = has_items.then_some(last);
            if let Some(items) = last.take_if(|_| keeps) {
                first = Branch {
                    id: first.id,
                    when: first.when,
                    ..items
                };
            }
            page.blocks.push(Block {
                id: id.clone(),
                keys,
                strip: stretch,
                dial,
                background,
                branches: [first].into_iter().chain(last).collect(),
                ..Block::default()
            });
        });
        self.go_to_branch(&id, Some(0), cx);
    }

    pub(super) fn change_block(
        &mut self,
        field: Option<&str>,
        change: impl FnOnce(&mut Block),
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.chosen_block().map(|block| block.id.clone()) {
            self.document.change_block(field, &id, change);
            self.changed(cx);
        }
    }

    /// Something of the block that can be selected now.
    fn place_of(&self, block: &str) -> Option<Spot> {
        let page = self.document.page()?;
        let block = page.block(block)?;
        let of_strip = |part: Stretch| {
            let mut widgets = page.strip.iter();
            let widget = widgets.find(|widget| part.range().contains(&widget.x));
            widget.map_or(Spot::Gap(part.x + part.width / 2), |widget| {
                Spot::Widget(widget.item.id.clone())
            })
        };
        let key = block.keys.first().map(|key| Spot::Key(*key));
        key.or_else(|| block.strip.map(of_strip))
            .or_else(|| block.dial.map(Spot::Dial))
            .or_else(|| block.background.then_some(Spot::Background))
    }

    /// Opens a branch here and on the deck, whatever the conditions say.
    pub(super) fn go_to_branch(&mut self, id: &str, open: Option<usize>, cx: &mut Context<Self>) {
        self.document.go_to_branch(id, open);
        // Widgets are gone on the other branch, places are not.
        self.keep_selection();
        if self.chosen_block().is_none_or(|block| block.id != id) {
            self.selected = self.place_of(id).into_iter().collect();
        }
        self.changed(cx);
        let count = self
            .document
            .block(id)
            .map_or(0, |block| block.branches.len());
        if self.connection == Connection::Online {
            // The deck has to know a new branch before it can show it.
            self.save_now(cx);
            self.held = Some(id.into());
            self.link.send(Call::HoldBranch {
                block: id.into(),
                branch: Some(open.unwrap_or(count) as u32),
            });
        }
    }

    /// An action goes on the first place of the branch.
    fn drop_on_branch(
        &mut self,
        id: &str,
        open: Option<usize>,
        dragged: &Dragged,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_own = match dragged {
            Dragged::Item(from) => self
                .document
                .page()
                .and_then(|page| block_of(page, std::slice::from_ref(from)))
                .is_some_and(|block| block.id == id),
            Dragged::Action(_) => false,
        };
        self.go_to_branch(id, open, cx);
        // An item of the block would be another one on this branch.
        if !is_own && let Some(spot) = self.place_of(id) {
            // It is clear where it belongs.
            self.drop_at(spot, dragged, false, window, cx);
        }
    }

    /// Behind the open branch, but before the one without a condition.
    fn add_branch(&mut self, kind: &str, cx: &mut Context<Self>) {
        let Some(block) = self.chosen_block() else {
            return;
        };
        let last = block.otherwise().unwrap_or(block.branches.len());
        // There has to be room for the last one too.
        if last + 1 >= MOST_BRANCHES {
            let text = format!("There can be {MOST_BRANCHES} branches at most.");
            return self.tell_problem(text, cx);
        }
        let open = self.document.open_branch(block);
        let at = open.map_or(last, |open| (open + 1).min(last));
        let id = block.id.clone();
        let branch = Branch {
            id: spot::new_id(),
            when: Some(new_test(kind)),
            ..Branch::default()
        };
        self.document
            .change_block(None, &id, |block| block.branches.insert(at, branch));
        self.go_to_branch(&id, Some(at), cx);
    }

    fn duplicate_branch(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(block) = self.chosen_block() else {
            return;
        };
        let Some(mut branch) = block.branches.get(at).cloned() else {
            return;
        };
        let last = block.otherwise().unwrap_or(block.branches.len());
        if last + 1 >= MOST_BRANCHES {
            let text = format!("There can be {MOST_BRANCHES} branches at most.");
            return self.tell_problem(text, cx);
        }
        branch.id = spot::new_id();
        for item in branch.items_mut() {
            *item = spot::copy_of(item);
        }
        for test in branch.when.iter_mut().flat_map(Condition::tests_mut) {
            test.id = spot::new_id();
        }
        let id = block.id.clone();
        self.document
            .change_block(None, &id, |block| block.branches.insert(at + 1, branch));
        self.go_to_branch(&id, Some(at + 1), cx);
    }

    fn move_branch(&mut self, at: usize, by: isize, cx: &mut Context<Self>) {
        let Some(block) = self.chosen_block() else {
            return;
        };
        let last = block.otherwise().unwrap_or(block.branches.len());
        let (id, to) = (block.id.clone(), at.checked_add_signed(by));
        if let Some(to) = to.filter(|to| *to < last && at < last) {
            self.document
                .change_block(None, &id, |block| block.branches.swap(at, to));
            self.go_to_branch(&id, Some(to), cx);
        }
    }

    fn remove_branch(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(block) = self.chosen_block() else {
            return;
        };
        let (id, count) = (block.id.clone(), block.branches.len());
        if count > 1 && at < count {
            self.document.change_block(None, &id, |block| {
                block.branches.remove(at);
            });
            self.go_to_branch(&id, Some(at.min(count - 2)), cx);
        }
    }

    /// What is on this branch stays on the page.
    fn end_block(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(id) = self.chosen_block().map(|block| block.id.clone()) else {
            return;
        };
        self.document.change_profile(None, |profile| {
            for page in profile.all_pages_mut() {
                let Some(ix) = page.blocks.iter().position(|block| block.id == id) else {
                    continue;
                };
                let mut block = page.blocks.remove(ix);
                if at < block.branches.len() {
                    let branch = block.branches.remove(at);
                    page.keys.extend(branch.keys);
                    page.strip.extend(branch.strip);
                    page.strip.sort_by_key(|widget| widget.x);
                    page.dials.extend(block.dial.zip(branch.dial));
                    page.strip_background = page.strip_background.take().or(branch.background);
                }
            }
        });
        self.changed(cx);
    }

    /// Changes the condition of the open branch, if the result can be saved.
    fn change_when(
        &mut self,
        holder: &Holder,
        change: impl FnOnce(&mut Condition),
        cx: &mut Context<Self>,
    ) {
        if !matches!(holder, Holder::Branch(_)) {
            return self.change_when_of_routine(holder, change, cx);
        }
        let Some(block) = self.chosen_block() else {
            return;
        };
        let (id, open) = (block.id.clone(), self.document.open_branch(block));
        let branch = open.and_then(|open| block.branches.get(open));
        let Some(mut when) = branch.and_then(|branch| branch.when.clone()) else {
            return;
        };
        change(&mut when);
        if let Some(problem) = problem_of(&when) {
            return self.tell_problem(problem, cx);
        }
        self.document.end_field();
        self.document.change_block(None, &id, |block| {
            if let Some(branch) = open.and_then(|open| block.branches.get_mut(open)) {
                branch.when = Some(when);
            }
        });
        self.changed(cx);
    }

    // Menus

    /// All kinds of conditions, by category.
    pub(super) fn entries_of(
        conditions: &[ConditionInfo],
        this: &Entity<Self>,
        choose: &Choose,
        current: &str,
    ) -> Vec<Entry> {
        let mut categories: Vec<(&str, Vec<Entry>)> = Vec::new();
        for info in conditions {
            let (this, choose, id) = (this.clone(), Rc::clone(choose), info.id.clone());
            let entry = Entry::action(info.name.clone(), move |_, cx| {
                this.update(cx, |this, cx| choose(this, &id, cx));
            })
            .checked(info.id == current);
            let mut known = categories.iter_mut();
            match known.find(|(category, _)| *category == info.category) {
                Some((_, entries)) => entries.push(entry),
                None => categories.push((&info.category, vec![entry])),
            }
        }
        if categories.len() < 2 {
            return categories
                .into_iter()
                .flat_map(|(_, entries)| entries)
                .collect();
        }
        let categories = categories.into_iter();
        categories
            .map(|(category, entries)| Entry::submenu(category.to_string(), entries))
            .collect()
    }

    /// For the menu of a place.
    pub(super) fn block_entries(&self, this: &Entity<Self>) -> Vec<Entry> {
        if self.selected.is_empty() || self.has_block() || self.has_show() {
            return Vec::new();
        }
        let entry = |name: &'static str, keeps: bool| {
            let choose: Choose = Rc::new(move |this, kind, cx| this.make_block(kind, keeps, cx));
            let entries = Self::entries_of(&self.conditions, this, &choose, "");
            let entry = if entries.is_empty() {
                Entry::action(name, |_, _| {}).enabled(false)
            } else {
                Entry::submenu(name, entries)
            };
            entry.icon(Icon::ArrowsSplit)
        };
        if self.items().next().is_none() {
            return vec![entry("Show something if…", false)];
        }
        vec![
            entry("Show this only if…", true),
            entry("Show something else if…", false),
        ]
    }

    /// What the two show changes, their conditions stay.
    fn swap_with_otherwise(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(id) = self.chosen_block().map(|block| block.id.clone()) else {
            return;
        };
        self.document.change_block(None, &id, |block| {
            let last = block.otherwise().unwrap_or(block.branches.len());
            if at >= last {
                return;
            }
            if last == block.branches.len() {
                block.branches.push(Branch {
                    id: spot::new_id(),
                    ..Branch::default()
                });
            }
            block.branches.swap(at, last);
            // The items have changed places now, and these go back.
            let (one, other) = block.branches.split_at_mut(last);
            std::mem::swap(&mut one[at].id, &mut other[0].id);
            std::mem::swap(&mut one[at].when, &mut other[0].when);
        });
        self.go_to_branch(&id, Some(at), cx);
    }

    pub(super) fn choose_condition(
        &mut self,
        at: Point<Pixels>,
        choose: Choose,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.conditions.is_empty() {
            let text = "The conditions come from usrdeckd, which is not running or too old.";
            return self.tell_problem(text, cx);
        }
        let entries = Self::entries_of(&self.conditions, &cx.entity(), &choose, "");
        self.show_menu(entries, at, window, cx);
    }

    pub(super) fn branch_menu(
        &mut self,
        index: usize,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(block) = self.chosen_block() else {
            return;
        };
        let count = block.branches.len();
        let last = block.otherwise().unwrap_or(count);
        let this = cx.entity();
        let run = |run: fn(&mut Self, usize, &mut Context<Self>)| {
            let this = this.clone();
            move |_: &mut Window, cx: &mut gpui::App| {
                this.update(cx, |this, cx| run(this, index, cx));
            }
        };
        let items = vec![
            Entry::action("Duplicate branch", run(Self::duplicate_branch))
                .icon(Icon::Copy)
                .enabled(index < last),
            Entry::action("Move up", run(|this, at, cx| this.move_branch(at, -1, cx)))
                .icon(Icon::ArrowUp)
                .enabled(index > 0 && index < last),
            Entry::action("Move down", run(|this, at, cx| this.move_branch(at, 1, cx)))
                .icon(Icon::ArrowDown)
                .enabled(index + 1 < last),
            Entry::action("Swap with “Otherwise”", run(Self::swap_with_otherwise))
                .icon(Icon::ArrowsDownUp)
                .enabled(index < last),
            Entry::Separator,
            Entry::action("Remove branch", run(Self::remove_branch))
                .icon(Icon::Trash)
                .enabled(count > 1),
            Entry::action(
                "Remove all conditions, keep this item",
                run(Self::end_block),
            )
            .icon(Icon::X),
        ];
        self.show_menu(items, at, window, cx);
    }

    // Drawing

    /// Above the settings of what is selected.
    pub(super) fn block_bar(
        &self,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let block = self.chosen_block()?;
        let open = self.document.open_branch(block);
        let has_strip = block.strip.is_some() || !block.keys.is_empty();
        let is_open = self.block_open && has_strip;
        let head = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(
                div()
                    .flex_1()
                    .child(heading("Conditions").text_size(px(13.))),
            )
            .child(
                tool("add branch", Icon::Plus, theme)
                    .tooltip(tip("Add a condition"))
                    .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                        let choose: Choose = Rc::new(|this, kind, cx| this.add_branch(kind, cx));
                        this.choose_condition(event.position(), choose, window, cx);
                    })),
            )
            // Dials and what is behind the strip change at once.
            .when(has_strip, |head| {
                head.child(
                    tool("block settings", Icon::GearSix, theme)
                        .tooltip(tip("How it changes"))
                        .when(is_open, |tool| tool.bg(theme.hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.block_open = !is_open;
                            cx.notify();
                        })),
                )
            });
        let change = is_open.then(|| self.change_rows(block.change, theme, cx));
        let mut rows = Vec::new();
        for (index, branch) in block.branches.iter().enumerate() {
            rows.push(self.branch_row(block, Some(index), theme, cx));
            if let Some(when) = branch.when.as_ref().filter(|_| open == Some(index)) {
                let editor = self.condition_box(
                    &Holder::Branch(block.id.clone()),
                    when,
                    &[],
                    theme,
                    window,
                    cx,
                );
                rows.push(
                    div()
                        .pl(px(NOW + 20.))
                        .pb(px(10.))
                        .pt(px(4.))
                        .child(editor)
                        .into_any_element(),
                );
            }
        }
        if block.otherwise().is_none() {
            rows.push(self.branch_row(block, None, theme, cx));
        }
        Some(
            div()
                .debug_selector(|| "block bar".into())
                .pb(px(14.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .border_b_1()
                .border_color(theme.border)
                .child(head)
                .children(change)
                .child(div().flex().flex_col().gap(px(2.)).children(rows)),
        )
    }

    /// "Otherwise if Firefox is open show Volume". None: when nothing fits.
    fn branch_row(
        &self,
        block: &Block,
        index: Option<usize>,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let branch = index.and_then(|index| block.branches.get(index));
        let when = branch.and_then(|branch| branch.when.as_ref());
        let is_open = self.document.open_branch(block) == index;
        let is_now = self.branch_now(block) == Some(index);
        let word = match (index, when) {
            (Some(0), Some(_)) => "If",
            (_, Some(_)) => "Otherwise if",
            (Some(0), None) => "Always",
            (_, None) => "Otherwise",
        };
        let number = index.map_or("rest".into(), |index| (index + 1).to_string());
        let items: Vec<&Item> = branch.map_or_else(Vec::new, |branch| branch.items().collect());
        let (icon, name) = match items.as_slice() {
            [] => (None, "nothing".to_string()),
            [one] => {
                let title = one.look.title.clone().filter(|title| !title.is_empty());
                let name = title.unwrap_or_else(|| self.name_of(one));
                (Some(self.icon_of(one)(15., theme.text)), name)
            }
            many => (None, format!("{} items", many.len())),
        };
        let mark = div()
            .id("now")
            .size(px(NOW))
            .flex_none()
            .when(is_now, |mark| {
                mark.debug_selector(|| format!("now {number}"))
                    .bg(theme.accent)
                    .tooltip(tip("This one fits right now"))
            });
        let (id, dropped) = (block.id.clone(), block.id.clone());
        let shows = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .max_w(px(200.))
            .child(div().text_color(theme.muted).child("show"))
            .children(icon)
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .when(items.is_empty(), |name| name.text_color(theme.muted))
                    .child(SharedString::from(name)),
            );
        let sentence = when.map(|when| self.words_of(when)).unwrap_or_default();
        let row = div()
            .id(SharedString::from(format!("branch {number}")))
            .debug_selector(|| format!("branch {number}"))
            .flex_1()
            .min_w_0()
            .h(px(32.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(8.))
            .border_1()
            .border_color(gpui::transparent_black())
            .cursor_pointer()
            .map(|row| {
                if is_open {
                    row.bg(theme.selected)
                } else {
                    row.bg(theme.panel).hover(|row| row.bg(theme.hover))
                }
            })
            .child(mark)
            .child(
                div()
                    .w(px(WORD))
                    .flex_none()
                    .whitespace_nowrap()
                    .text_color(theme.muted)
                    .child(word),
            )
            .child(div().flex_1().min_w_0().truncate().child(sentence))
            .child(shows)
            .on_click(cx.listener(move |this, _, _, cx| this.go_to_branch(&id, index, cx)));
        let row = row
            .drag_over::<Dragged>(move |style, _, _, _| target(style, theme))
            .on_drop(cx.listener(move |this, dragged: &Dragged, window, cx| {
                this.drop_on_branch(&dropped, index, dragged, window, cx);
            }));
        let menu = match index {
            Some(index) => tool(format!("branch menu {number}"), Icon::DotsThree, theme)
                .tooltip(tip("Change this branch"))
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    this.branch_menu(index, event.position(), window, cx);
                }))
                .into_any_element(),
            // The rows stay equally wide.
            None => div().size(px(32.)).flex_none().into_any_element(),
        };
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(keyboard(row, theme))
            .child(menu)
            .into_any_element()
    }

    /// One condition with its settings, or a group of them.
    pub(super) fn condition_box(
        &self,
        holder: &Holder,
        condition: &Condition,
        path: &[usize],
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (inner, is_not) = bare(condition);
        let name: String = path.iter().map(|step| format!(" {}", step + 1)).collect();
        let is_true = segments(format!("true{name}"), theme).children([false, true].map(|not| {
            let (path, holder) = (path.to_vec(), holder.clone());
            let text = if not { "Not true" } else { "True" };
            segment(text, not == is_not, theme).on_click(cx.listener(move |this, _, _, cx| {
                let change = |when: &mut Condition| {
                    if let Some(one) = at_path(when, &path) {
                        set_not(one, not);
                    }
                };
                this.change_when(&holder, change, cx);
            }))
        }));
        let remove = (!path.is_empty()).then(|| {
            let (path, holder) = (path.to_vec(), holder.clone());
            tool(format!("remove condition{name}"), Icon::X, theme)
                .tooltip(tip("Remove this condition"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change_when(&holder, |when| remove_at(when, &path), cx);
                }))
        });
        let line = || {
            div()
                .min_h(px(32.))
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
        };
        let list = match inner {
            Condition::Test(test) => {
                return self
                    .test_box(holder, test, path, line().child(is_true), theme, window, cx)
                    .children(remove.map(|remove| div().absolute().top_0().right_0().child(remove)))
                    .relative();
            }
            Condition::All { all: list } | Condition::Any { any: list } => list,
            // `bare` took it away.
            Condition::Not { .. } => return div(),
        };
        let is_any = matches!(inner, Condition::Any { .. });
        let kinds = segments(format!("group{name}"), theme).children([false, true].map(|any| {
            let (path, holder) = (path.to_vec(), holder.clone());
            let text = if any { "Any of" } else { "All of" };
            segment(text, any == is_any, theme).on_click(cx.listener(move |this, _, _, cx| {
                let change = |when: &mut Condition| {
                    let group = at_path(when, &path).map(bare_mut);
                    if let Some(group) = group
                        && let Some(list) = list_mut(group).map(std::mem::take)
                    {
                        *group = if any {
                            Condition::Any { any: list }
                        } else {
                            Condition::All { all: list }
                        };
                    }
                };
                this.change_when(&holder, change, cx);
            }))
        }));
        let add = {
            let (path, holder) = (path.to_vec(), holder.clone());
            tool(format!("add condition{name}"), Icon::Plus, theme)
                .tooltip(tip("Add a condition to this group"))
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    let (path, holder) = (path.clone(), holder.clone());
                    let choose: Choose = Rc::new(move |this, kind, cx| {
                        let new = new_test(kind);
                        let change = |when: &mut Condition| {
                            if let Some(list) = at_path(when, &path).and_then(list_mut) {
                                list.push(new);
                            }
                        };
                        this.change_when(&holder, change, cx);
                    });
                    this.choose_condition(event.position(), choose, window, cx);
                }))
        };
        let inside = list.iter().enumerate().map(|(step, one)| {
            let path: Vec<_> = path.iter().copied().chain([step]).collect();
            self.condition_box(holder, one, &path, theme, window, cx)
        });
        let inside: Vec<_> = inside.collect();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                line()
                    .child(kinds)
                    .child(is_true)
                    .child(add)
                    .child(div().flex_1())
                    .children(remove),
            )
            .child(
                div()
                    .pl(px(14.))
                    .border_l_2()
                    .border_color(theme.track)
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .children(inside),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn test_box(
        &self,
        holder: &Holder,
        test: &Test,
        path: &[usize],
        is_true: Div,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut infos = self.conditions.iter();
        let info = infos.find(|info| info.id == test.kind);
        let name = info.map_or("Unknown condition", |info| info.name.as_str());
        let steps: String = path.iter().map(|step| format!(" {}", step + 1)).collect();
        let kind = {
            let (path, holder) = (path.to_vec(), holder.clone());
            let current = test.kind.clone();
            drop_button(format!("condition{steps}"), name.to_string(), None, theme).on_click(
                cx.listener(move |this, event: &ClickEvent, window, cx| {
                    let (path, holder) = (path.clone(), holder.clone());
                    let choose: Choose = Rc::new(move |this, kind, cx| {
                        let change = |when: &mut Condition| {
                            if let Some(Condition::Test(test)) = at_path(when, &path).map(bare_mut)
                                && test.kind != kind
                            {
                                (test.kind, test.settings) = (kind.into(), json!({}));
                            }
                        };
                        this.change_when(&holder, change, cx);
                    });
                    let entries =
                        Self::entries_of(&this.conditions, &cx.entity(), &choose, &current);
                    this.show_menu(entries, event.position(), window, cx);
                }),
            )
        };
        let combine = {
            let (path, holder) = (path.to_vec(), holder.clone());
            button("Combine…", theme)
                .debug_selector(|| format!("combine{steps}"))
                .tooltip(tip("Add another condition to this one"))
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    let entries = [("And", false), ("Or", true)].map(|(word, any)| {
                        let (path, holder) = (path.clone(), holder.clone());
                        let choose: Choose = Rc::new(move |this, kind, cx| {
                            let new = new_test(kind);
                            let change = |when: &mut Condition| {
                                if let Some(one) = at_path(when, &path) {
                                    let list = vec![one.clone(), new];
                                    *one = if any {
                                        Condition::Any { any: list }
                                    } else {
                                        Condition::All { all: list }
                                    };
                                }
                            };
                            this.change_when(&holder, change, cx);
                        });
                        let entity = cx.entity();
                        let entries = Self::entries_of(&this.conditions, &entity, &choose, "");
                        Entry::submenu(word, entries)
                    });
                    this.show_menu(entries.into(), event.position(), window, cx);
                }))
        };
        let state = self.state_of(holder, &test.id);
        let state = state.map(|state| {
            let value = match state.value {
                Some(true) => "True right now",
                Some(false) => "Not true right now",
                None => "Not known right now",
            };
            match &state.message {
                Some(message) => format!("{value}: {message}"),
                None => value.into(),
            }
        });
        let item = self.test_items.iter().find(|item| item.id == test.id);
        let fields = item.zip(info).map(|(item, info)| {
            let own = |advanced: bool, cx: &mut Context<Self>| {
                let has_some = info.fields.iter().any(|field| field.advanced == advanced);
                has_some.then(|| self.own_fields(item, Some(&test.id), advanced, theme, window, cx))
            };
            let usual = own(false, cx);
            let advanced = own(true, cx);
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .children(self.item_grants(item, theme, cx))
                .children(usual)
                .children(advanced)
        });
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    // The button to remove it is there.
                    .when(!path.is_empty(), |line| line.pr(px(40.)))
                    .child(kind)
                    .child(is_true)
                    .child(keyboard(combine, theme)),
            )
            .children(fields)
            .children(state.map(|state| {
                div()
                    .text_size(px(12.))
                    .text_color(theme.muted)
                    .child(state)
            }))
    }

    /// The sign of a block on the deck.
    pub(super) fn block_mark(
        &self,
        block: &Block,
        id: impl Into<gpui::ElementId>,
        theme: Theme,
    ) -> Stateful<Div> {
        let is_chosen = self
            .chosen_block()
            .is_some_and(|chosen| chosen.id == block.id);
        let color = if is_chosen { theme.accent } else { theme.muted };
        div()
            .id(id)
            .debug_selector(|| "block mark".into())
            .child(Icon::ArrowsSplit.draw(super::deck::MARK, color))
            .tooltip(tip("Depends on conditions"))
    }

    /// How a slideshow or a block changes what it shows.
    pub(super) fn change_turn(
        &mut self,
        field: &str,
        change: impl FnOnce(&mut Turn),
        cx: &mut Context<Self>,
    ) {
        if self.chosen_show().is_some() {
            self.change_show(field, |show| change(&mut show.change), cx);
        } else {
            self.change_block(Some(field), |block| change(&mut block.change), cx);
        }
    }
}

impl Editor {
    fn words_of_value(&self, kind: &str, field: &Field, value: &Value) -> String {
        let name = self.name_of_value(kind, field, value);
        let text = name.map_or_else(|| value_text(value), |name| name.label);
        if text.trim().is_empty() {
            "…".into()
        } else {
            text
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test(id: &str) -> Condition {
        Condition::Test(Test {
            id: id.into(),
            kind: "when/a".into(),
            settings: Value::Null,
        })
    }

    #[test]
    fn a_group_of_one_is_no_group() {
        let mut when = Condition::Not {
            not: Box::new(Condition::All {
                all: vec![
                    test("a"),
                    Condition::Any {
                        any: vec![test("b"), test("c")],
                    },
                ],
            }),
        };
        assert_eq!(at_path(&mut when, &[1, 0]), Some(&mut test("b")));
        remove_at(&mut when, &[1, 0]);
        remove_at(&mut when, &[0]);
        assert_eq!(
            when,
            Condition::Not {
                not: Box::new(test("c"))
            }
        );
        // The last one stays.
        remove_at(&mut when, &[]);
        remove_at(&mut when, &[0]);
        assert_eq!(when.tests().len(), 1);
    }

    #[test]
    fn a_double_not_goes_away() {
        let mut when = Condition::Not {
            not: Box::new(Condition::Any {
                any: vec![
                    test("a"),
                    Condition::Not {
                        not: Box::new(test("b")),
                    },
                ],
            }),
        };
        remove_at(&mut when, &[0]);
        assert_eq!(when, test("b"));
        set_not(&mut when, true);
        set_not(&mut when, true);
        assert_eq!(
            when,
            Condition::Not {
                not: Box::new(test("b"))
            }
        );
    }
}
