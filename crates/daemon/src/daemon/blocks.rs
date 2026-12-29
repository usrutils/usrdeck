// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! If blocks of the open pages: which branch each one shows, and the tests that decide it.
//!
//! A block on keys or the strip is a slideshow for the rest of the daemon, with a slide for each
//! branch. So it has the same changes, and its items come and go in the same way.

use usrdeck_core::action::{Choice, Field, FieldKind};
use usrdeck_core::block::{Block, BlockState, ConditionInfo, Test, TestState};

use super::code::{Pass, pass_of};
use super::shows::Step;
use super::*;

/// Another branch has to fit for this long, so that nothing flickers.
const CALM: Duration = Duration::from_millis(300);
/// How long the first answers may take after a page opens. Until then a change comes at once.
const FIRST: Duration = Duration::from_secs(1);
const MOST_TEXT: usize = 200;
const NOT_OFFERED: &str = "its plugin does not offer this";

/// The daemon answers these itself.
const PAGE: &str = "when/page";
const PROFILE: &str = "when/profile";
const DECK: &str = "when/deck";

/// On one deck.
#[derive(Default)]
pub(super) struct Blocks {
    /// Of the open page, with the pinned ones.
    active: Vec<Block>,
    /// Stays when the page is gone, so the same branch is there at first when it comes back.
    open: HashMap<String, Open>,
}

#[derive(Default)]
struct Open {
    /// The id of the branch. None: no branch fits.
    branch: Option<String>,
    /// The page was opened a moment ago, and not all answers are there.
    fresh_until: Option<Instant>,
    /// Another branch fits since then.
    next: Option<(Option<usize>, Instant)>,
    held: Option<Hold>,
    told: Option<BlockState>,
}

struct Hold {
    connection: u64,
    branch: Option<usize>,
}

/// A test that a provider watches, for all blocks that have the same one.
pub(super) struct Watch {
    kind: String,
    settings: Value,
    /// None: it has no code.
    pub(super) pass: Option<Pass>,
    value: Option<bool>,
    message: Option<String>,
    /// There is nothing more to wait for, even if the value is unknown.
    is_answered: bool,
}

impl Watch {
    fn is_for(&self, id: &str, test: &Test) -> bool {
        let is_same = self.kind == test.kind && self.settings == test.settings;
        // Code is allowed for one test only.
        is_same && (self.pass.is_none() || id == test.id)
    }

    fn set(&mut self, value: Option<bool>, message: Option<String>, is_answered: bool) {
        (self.value, self.message, self.is_answered) = (value, message, is_answered);
    }

    pub(super) fn provider(&self) -> &str {
        provider_of(&self.kind)
    }
}

impl Blocks {
    pub(super) fn has(&self, id: &str) -> bool {
        self.active.iter().any(|block| block.id == id)
    }

    /// The open branch of a block.
    pub(super) fn index(&self, block: &Block) -> Option<usize> {
        let open = self.open.get(&block.id)?;
        if let Some(hold) = &open.held {
            return hold.branch.filter(|branch| *branch < block.branches.len());
        }
        let id = open.branch.as_ref()?;
        block.branches.iter().position(|branch| branch.id == *id)
    }

    fn set(&mut self, id: &str, branch: Option<usize>) {
        let block = self.active.iter().find(|block| block.id == id);
        let branch = block.and_then(|block| block.branches.get(branch?));
        let branch = branch.map(|branch| branch.id.clone());
        self.open.entry(id.to_owned()).or_default().branch = branch;
    }

    /// When the first answers are late, or a branch that fits is there for long enough.
    fn due(&self, is_touched: bool) -> Option<Instant> {
        let open = self
            .active
            .iter()
            .filter_map(|block| self.open.get(&block.id));
        let times = open.filter_map(|open| {
            // The end of the touch wakes it up.
            let next = open.next.filter(|_| !is_touched);
            let next = next.map(|(_, since)| since + CALM);
            open.fresh_until.into_iter().chain(next).min()
        });
        times.min()
    }
}

fn own_condition(
    id: &str,
    name: &str,
    icon: &str,
    sentence: &str,
    options: Vec<(String, String)>,
) -> ConditionInfo {
    let options = options.into_iter().map(|(value, label)| Choice {
        value: value.into(),
        label,
        note: String::new(),
    });
    let field = Field {
        key: id.trim_start_matches("when/").into(),
        label: name.into(),
        note: String::new(),
        default: "".into(),
        advanced: false,
        help: None,
        needs: None,
        first: None,
        kind: FieldKind::Choice {
            options: options.collect(),
            search: None,
        },
        ask: false,
        only: None,
    };
    ConditionInfo {
        id: id.into(),
        name: name.into(),
        category: "Deck".into(),
        note: String::new(),
        icon: format!("ph-bold:{icon}"),
        sentence: sentence.into(),
        fields: vec![field],
        help: None,
    }
}

/// None: nothing is chosen.
fn is_one_of(settings: &Value, key: &str, wanted: &[&str]) -> Option<bool> {
    let own = settings.get(key).and_then(Value::as_str)?;
    (!own.is_empty()).then(|| wanted.contains(&own))
}

impl Daemon {
    /// The page changed, or was opened. `arrange` puts the open branches into it afterwards.
    pub(super) fn arrange_blocks(&mut self, blocks: Vec<Block>) {
        self.are_watches_outdated = true;
        let is_visible = self.is_visible();
        let old = std::mem::replace(&mut self.desk.blocks.active, blocks);
        if !is_visible {
            // Nobody sees it, and nothing is watched. It starts anew when somebody does.
            for open in self.desk.blocks.open.values_mut() {
                (open.fresh_until, open.next, open.told) = (None, None, None);
            }
            self.desk.blocks.active.clear();
        }
        let active = self.desk.blocks.active.iter();
        let new = active.filter(|block| !old.iter().any(|old| old.id == block.id));
        let new: Vec<String> = new.map(|block| block.id.clone()).collect();
        for id in new {
            let is_known = self.desk.blocks.open.contains_key(&id);
            let open = self.desk.blocks.open.entry(id.clone()).or_default();
            (open.next, open.told) = (None, None);
            open.fresh_until = Some(Instant::now() + FIRST);
            if !is_known {
                let block = self.desk.blocks.active.iter().find(|block| block.id == id);
                let branch = block.and_then(|block| self.choose(block));
                self.desk.blocks.set(&id, branch);
            }
        }
        let shows: Vec<(String, usize)> = self.block_slides().collect();
        for (id, slide) in shows {
            self.desk.shows.open_at(&id, slide);
        }
    }

    fn block_slides(&self) -> impl Iterator<Item = (String, usize)> + '_ {
        let blocks = &self.desk.blocks;
        let active = blocks.active.iter();
        active.map(|block| (block.id.clone(), block.slide(blocks.index(block))))
    }

    fn choose(&self, block: &Block) -> Option<usize> {
        block.choose(|test| self.test(test).value)
    }

    /// What a test says now. The second is false while the answer may still come.
    fn look_at(&self, test: &Test) -> (TestState, bool) {
        let settings = &test.settings;
        let state = |value: Option<bool>, message: Option<&str>| TestState {
            id: test.id.clone(),
            value,
            message: message.map(Into::into),
        };
        let own = match test.kind.as_str() {
            PAGE => {
                let page = self.page();
                let page = page.map_or(["", ""], |page| [&page.id, &page.name]);
                Some(is_one_of(settings, "page", &page))
            }
            PROFILE => {
                let profile = self.profile();
                let profile = profile.map_or(["", ""], |profile| [&profile.id, &profile.name]);
                Some(is_one_of(settings, "profile", &profile))
            }
            DECK => {
                let decks = self.in_order().into_iter();
                let decks = decks.filter_map(|desk| desk.deck.as_ref());
                let names: Vec<&str> = decks
                    .flat_map(|deck| [deck.id.as_str(), deck.name.as_str()])
                    .collect();
                Some(is_one_of(settings, "deck", &names))
            }
            _ => None,
        };
        if let Some(value) = own {
            let message = value.is_none().then_some("nothing is chosen yet");
            return (state(value, message), true);
        }
        let mut watches = self.watches.iter();
        match watches.find(|(id, watch)| watch.is_for(id, test)) {
            Some((_, watch)) => (
                state(watch.value, watch.message.as_deref()),
                watch.is_answered,
            ),
            None => (state(None, None), false),
        }
    }

    pub(super) fn test(&self, test: &Test) -> TestState {
        self.look_at(test).0
    }

    /// Somebody touches the deck, or something large is open. What is shown must not go away under
    /// a finger.
    fn is_touched(&self) -> bool {
        let desk = &self.desk;
        !desk.keys.is_empty()
            || !desk.dials.is_empty()
            || desk.menu.is_some()
            || desk.panel.is_some()
    }

    /// Not only a finger that opened this page a moment ago and still holds the old key.
    fn is_page_touched(&self) -> bool {
        let desk = &self.desk;
        let mut held = desk.keys.values().chain(desk.dials.values());
        desk.menu.is_some()
            || desk.panel.is_some()
            || held.any(|held| held.items.iter().any(|item| desk.shown.contains_key(item)))
    }

    pub(super) fn due_for_blocks(&self) -> Option<Instant> {
        self.desk.blocks.due(self.is_touched())
    }

    /// Opens other branches where it is time.
    pub(super) fn do_what_is_due_for_blocks(&mut self, now: Instant) {
        if self.desk.blocks.active.is_empty() {
            return;
        }
        let is_touched = self.is_touched();
        let is_page_touched = self.is_page_touched();
        let mut at_once = false;
        let mut slowly = Vec::new();
        let targets: Vec<_> = self
            .desk
            .blocks
            .active
            .iter()
            .map(|block| {
                let is_waiting = block.tests().any(|test| !self.look_at(test).1);
                let (now, target) = (self.desk.blocks.index(block), self.choose(block));
                (block.id.clone(), now, target, is_waiting)
            })
            .collect();
        for (id, old, target, is_waiting) in targets {
            let open = self.desk.blocks.open.entry(id.clone()).or_default();
            if open.held.is_some() || target == old {
                open.next = None;
                if !is_waiting {
                    open.fresh_until = None;
                }
                open.fresh_until.take_if(|until| *until <= now);
                continue;
            }
            if let Some(until) = open.fresh_until {
                // Without all answers, what was there the last time is the better guess.
                if is_waiting && until > now {
                    continue;
                }
                open.fresh_until = None;
                if !is_page_touched {
                    at_once = true;
                    self.desk.blocks.set(&id, target);
                    continue;
                }
            }
            match open.next {
                Some((next, since)) if next == target => {
                    // The time that passes during a touch counts.
                    if now >= since + CALM && !is_touched {
                        open.next = None;
                        slowly.push((id, target));
                    }
                }
                _ => open.next = Some((target, now)),
            }
        }
        let is_new = at_once || !slowly.is_empty();
        for (id, target) in slowly {
            self.turn_block(&id, target);
        }
        if is_new {
            self.arrange();
        }
        self.tell_blocks();
    }

    /// With the change that the user chose. `arrange` has to follow.
    fn turn_block(&mut self, id: &str, branch: Option<usize>) {
        let mut active = self.desk.blocks.active.iter();
        if let Some(block) = active.find(|block| block.id == id) {
            let slide = block.slide(branch);
            self.change_slide(id, &Step::To(slide));
        }
        self.desk.blocks.set(id, branch);
    }

    pub(super) fn hold_branch(
        &mut self,
        connection: u64,
        id: &str,
        branch: Option<u32>,
    ) -> Result<(), String> {
        let mut active = self.desk.blocks.active.iter();
        let block = active.find(|block| block.id == id);
        let block = block.ok_or_else(|| format!("there is no if block {id} on this page"))?;
        let count = block.branches.len();
        let branch = branch.map(|branch| branch as usize);
        if let Some(branch) = branch.filter(|branch| *branch > count) {
            return Err(format!("the if block has no branch {}", branch + 1));
        }
        let old = self.desk.blocks.index(block);
        let new = match branch {
            Some(branch) => Some(branch).filter(|branch| *branch < count),
            None => self.choose(block),
        };
        if old != new {
            self.turn_block(id, new);
        }
        let open = self.desk.blocks.open.entry(id.to_owned()).or_default();
        open.held = branch.map(|_| Hold {
            connection,
            branch: new,
        });
        self.arrange();
        self.tell_blocks();
        Ok(())
    }

    /// The connection ended, or is about another deck now.
    pub(super) fn end_holds(&mut self, connection: u64) {
        self.on_all(|daemon| {
            for open in daemon.desk.blocks.open.values_mut() {
                // It stays open until the conditions say something else.
                open.held.take_if(|hold| hold.connection == connection);
            }
        });
    }

    pub(super) fn block_states(&self) -> Vec<BlockState> {
        let blocks = &self.desk.blocks;
        let active = blocks.active.iter();
        active
            .map(|block| BlockState {
                block: block.id.clone(),
                open: blocks.index(block).map(|branch| branch as u32),
                is_held: blocks
                    .open
                    .get(&block.id)
                    .is_some_and(|open| open.held.is_some()),
                tests: block.tests().map(|test| self.test(test)).collect(),
            })
            .collect()
    }

    /// Only what is new.
    fn tell_blocks(&mut self) {
        if !self.is_watched(self.desk.number) {
            return;
        }
        for state in self.block_states() {
            let open = self.desk.blocks.open.entry(state.block.clone());
            let open = open.or_default();
            if open.told.as_ref() != Some(&state) {
                open.told = Some(state.clone());
                self.tell_here(&Told::Block(state));
            }
        }
    }

    /// All kinds of tests.
    pub(super) fn conditions(&self) -> Vec<ConditionInfo> {
        let lists = self
            .workers
            .iter()
            .filter_map(|worker| worker.conditions.as_ref());
        let mut all: Vec<ConditionInfo> = lists.flatten().cloned().collect();
        all.extend(self.own_conditions());
        all
    }

    fn own_conditions(&self) -> [ConditionInfo; 3] {
        let profiles = self.store.all();
        let pages = profiles.iter().flat_map(|profile| {
            let own = profile.pages.iter();
            own.map(|page| (page.id.clone(), format!("{} ({})", page.name, profile.name)))
        });
        let names = profiles.iter();
        let names = names.map(|profile| (profile.id.clone(), profile.name.clone()));
        let decks = self.in_order().into_iter();
        let decks = decks.filter_map(|desk| desk.deck.as_ref());
        let decks = decks.map(|deck| (deck.id.clone(), deck.name.clone()));
        [
            own_condition(
                PAGE,
                "Page",
                "files",
                "The page {page} is open",
                pages.collect(),
            ),
            own_condition(
                PROFILE,
                "Profile",
                "stack",
                "The profile {profile} is open",
                names.collect(),
            ),
            own_condition(
                DECK,
                "Deck",
                "squares-four",
                "The deck {deck} is connected",
                decks.collect(),
            ),
        ]
    }

    /// To programs that show a list. Only when it is something new.
    pub(super) fn tell_conditions(&mut self) {
        if !self.connections.values().any(|one| one.is_subscribed) {
            return;
        }
        let conditions = self.conditions();
        if self.told_conditions != conditions {
            self.told_conditions.clone_from(&conditions);
            self.tell(&Told::Conditions(conditions));
        }
    }

    /// None: no running provider has it.
    pub(super) fn condition_info(&self, kind: &str) -> Option<&ConditionInfo> {
        let lists = self
            .workers
            .iter()
            .filter_map(|worker| worker.conditions.as_ref());
        lists.flatten().find(|info| info.id == kind)
    }

    /// Tells providers which tests somebody can see, and which not any more.
    pub(super) fn arrange_watches(&mut self) {
        if !std::mem::take(&mut self.are_watches_outdated) {
            return;
        }
        let mut wanted: Vec<Test> = Vec::new();
        let is_foreign = |test: &&Test| ![PAGE, PROFILE, DECK].contains(&test.kind.as_str());
        self.on_all(|daemon| {
            let tests = daemon.desk.blocks.active.iter().flat_map(Block::tests);
            wanted.extend(tests.filter(is_foreign).cloned());
        });
        wanted.extend(self.routines.tests().filter(is_foreign).cloned());
        let old = std::mem::take(&mut self.watches);
        // Known ones first, so that they keep their names.
        for (id, watch) in old {
            if wanted.iter().any(|test| watch.is_for(&id, test)) {
                self.watches.insert(id, watch);
            } else {
                self.unwatch(watch.provider(), &id);
            }
        }
        for test in wanted {
            if self
                .watches
                .iter()
                .any(|(id, watch)| watch.is_for(id, &test))
            {
                continue;
            }
            if let Some(old) = self.watches.remove(&test.id) {
                // Its settings changed.
                self.unwatch(old.provider(), &test.id);
            }
            let watch = Watch {
                pass: self.pass_of_test(&test),
                kind: test.kind,
                settings: test.settings,
                value: None,
                message: None,
                is_answered: false,
            };
            self.watches.insert(test.id, watch);
        }
        let mut watches = std::mem::take(&mut self.watches);
        for (id, watch) in &mut watches {
            let pass = self.pass_of_watch(id, watch);
            if pass != watch.pass {
                // Other code, or it may do something else now.
                self.unwatch(watch.provider(), id);
                watch.pass = pass;
                watch.set(None, None, false);
            }
            self.watch(id, watch);
        }
        self.watches = watches;
    }

    fn unwatch(&mut self, provider: &str, id: &str) {
        let mut workers = self.workers.iter_mut();
        if let Some(worker) = workers.find(|worker| worker.name == provider)
            && worker.watched.remove(id)
        {
            worker.send(ToProvider::Unwatch { id: id.to_owned() });
            // Its code may have called something.
            self.forget(&(provider.to_owned(), Some(id.to_owned())));
        }
    }

    fn watch(&mut self, id: &str, watch: &mut Watch) {
        let provider = watch.provider().to_owned();
        let mut workers = self.workers.iter_mut();
        let Some(worker) = workers.find(|worker| worker.name == provider) else {
            let message = format!("the plugin {provider} is not running");
            return watch.set(None, Some(message), true);
        };
        let Some(conditions) = &worker.conditions else {
            // It is starting, or has none.
            return watch.set(None, Some(NOT_OFFERED.into()), false);
        };
        if !conditions.iter().any(|info| info.id == watch.kind) {
            return watch.set(None, Some(NOT_OFFERED.into()), true);
        }
        if watch
            .pass
            .as_ref()
            .is_some_and(|pass| pass.granted.is_none())
        {
            return watch.set(None, Some("nobody allowed this code yet".into()), true);
        }
        if !worker.watched.insert(id.to_owned()) {
            return;
        }
        watch.set(None, None, false);
        if let Some(pass) = &watch.pass {
            worker.send(ToProvider::Granted {
                item: Some(id.to_owned()),
                hash: pass.hash.clone(),
                permissions: pass.granted.clone().unwrap_or_default(),
            });
        }
        worker.send(ToProvider::Watch {
            id: id.to_owned(),
            condition: watch.kind.clone(),
            settings: watch.settings.clone(),
        });
    }

    fn pass_of_watch(&self, id: &str, watch: &Watch) -> Option<Pass> {
        let Some(info) = self.condition_info(&watch.kind) else {
            // What it is stays unknown while its provider is away.
            return watch.pass.clone();
        };
        pass_of(id, &watch.settings, &info.fields, &self.grants)
    }

    pub(super) fn pass_of_test(&self, test: &Test) -> Option<Pass> {
        let info = self.condition_info(&test.kind)?;
        pass_of(&test.id, &test.settings, &info.fields, &self.grants)
    }

    /// From a provider.
    pub(super) fn state_from(
        &mut self,
        provider: &str,
        id: &str,
        value: Option<bool>,
        message: Option<String>,
    ) {
        let mut workers = self.workers.iter();
        let is_known = workers.any(|worker| worker.name == provider && worker.watched.contains(id));
        if let Some(watch) = self.watches.get_mut(id).filter(|_| is_known) {
            let message = message.map(|text| text.chars().take(MOST_TEXT).collect());
            watch.set(value, message, true);
        }
    }
}
