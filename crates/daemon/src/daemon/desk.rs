// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! One for each deck: what is open on it and what it shows. The daemon works on one at a time,
//! `Daemon::desk`, and turns to another one when something is about that.

use super::closed::Preview;
use super::effects::Effects;
use super::fall::Falling;
use super::flash::Flash;
use super::notice::Board;
use super::panel::Panel;
use super::signal::Signal;
use super::standby::{Night, Rest};
use super::*;
use crate::state::Open;

/// Between the id of an item and the number of its deck.
const SEPARATOR: char = '~';

pub(super) struct Desk {
    /// Stays the same while the deck is there. Providers know items on number 0 by their ids, and
    /// those on others by names such as `id~2`, because one item can be on several decks.
    pub(super) number: usize,
    /// The serial number of the deck, also when it is gone. Empty: there never was one.
    pub(super) id: String,
    pub(super) deck: Option<DeckInfo>,
    pub(super) screen: Option<Box<Screen>>,
    pub(super) state: Open,
    /// The open page with what is pinned.
    pub(super) base: Page,
    /// The same with the open slides in place of the slideshows.
    pub(super) now: Page,
    /// Which items of `now` cover several keys.
    pub(super) spread: Spread,
    pub(super) shows: Shows,
    /// What scripts have changed for now.
    pub(super) layer: Layer,
    pub(super) blocks: Blocks,
    pub(super) menu: Option<OpenMenu>,
    pub(super) panel: Option<Panel>,
    /// The item that somebody pressed last, and when that was or when they let go. It may open a
    /// panel.
    pub(super) pressed: Option<(String, Instant)>,
    pub(super) flash: Flash,
    pub(super) signal: Option<Signal>,
    pub(super) effects: Effects,
    pub(super) fall: Option<Falling>,
    pub(super) rest: Rest,
    pub(super) preview: Preview,
    pub(super) board: Board,
    /// Some: it only stands in for another one, see `standby`.
    pub(super) night: Option<Night>,
    pub(super) shown: BTreeMap<String, Shown>,
    /// The items that providers got to know on this deck, with the provider of each, until
    /// `ToProvider::Away`.
    pub(super) known: BTreeMap<String, String>,
    pub(super) pictures: HashMap<Part, Arc<RgbaImage>>,
    /// On empty keys that are linked to a widget: which icon to show, and its picture.
    pub(super) hints: BTreeMap<u8, (String, Option<RgbaImage>)>,
    /// Keys to put together again, also when no item is there.
    pub(super) dirty_keys: BTreeSet<u8>,
    pub(super) is_strip_outdated: bool,
    pub(super) next_paint: Instant,
    pub(super) keys: BTreeMap<u8, Held>,
    pub(super) dials: BTreeMap<u8, Held>,
    /// Presses that may become double ones.
    pub(super) waiting: BTreeMap<Control, Waiting>,
}

impl Desk {
    pub(super) fn new(number: usize, id: String, state: Open) -> Self {
        let mut shows = Shows::default();
        shows.restore(&state.slides);
        Self {
            number,
            id,
            deck: None,
            screen: None,
            state,
            base: Page::default(),
            now: Page::default(),
            spread: Spread::default(),
            shows,
            layer: Layer::default(),
            blocks: Blocks::default(),
            menu: None,
            panel: None,
            pressed: None,
            flash: Flash::default(),
            signal: None,
            effects: Effects::default(),
            fall: None,
            rest: Rest::default(),
            preview: Preview::default(),
            board: Board::default(),
            night: None,
            shown: BTreeMap::new(),
            known: BTreeMap::new(),
            pictures: HashMap::new(),
            hints: BTreeMap::new(),
            dirty_keys: BTreeSet::new(),
            is_strip_outdated: false,
            next_paint: Instant::now(),
            keys: BTreeMap::new(),
            dials: BTreeMap::new(),
            waiting: BTreeMap::new(),
        }
    }

    /// Also one that covers this key from another one.
    pub(super) fn item_on_key(&self, key: u8) -> Option<&Item> {
        self.now.keys.get(&self.spread.owner(key))
    }
}

/// How providers know an item on this deck.
fn name(item: &str, desk: usize) -> String {
    match desk {
        0 => item.to_owned(),
        // People count from one.
        _ => format!("{item}{SEPARATOR}{}", desk + 1),
    }
}

/// The reverse of `name`.
fn parse(name: &str) -> (&str, usize) {
    let parts = name.rsplit_once(SEPARATOR);
    let parts = parts.and_then(|(item, number)| Some((item, number.parse::<usize>().ok()?)));
    match parts {
        Some((item, number)) if number > 1 => (item, number - 1),
        _ => (name, 0),
    }
}

/// The message with the name of the item on this deck.
pub(super) fn named(desk: usize, mut message: ToProvider) -> ToProvider {
    match &mut message {
        ToProvider::Show { item, .. }
        | ToProvider::Hide { item }
        | ToProvider::Settings { item, .. }
        | ToProvider::KeyDown { item }
        | ToProvider::KeyUp { item }
        | ToProvider::DialTurn { item, .. }
        | ToProvider::DialDown { item, .. }
        | ToProvider::DialUp { item, .. }
        | ToProvider::PressedTwice { item }
        | ToProvider::Tap { item, .. }
        | ToProvider::Swipe { item, .. }
        | ToProvider::Page { item, .. }
        | ToProvider::Panel { item, .. }
        | ToProvider::FlashEnded { item }
        | ToProvider::Away { item, .. } => *item = name(item, desk),
        ToProvider::Granted { item, .. }
        | ToProvider::Reply { item, .. }
        | ToProvider::Event { item, .. } => {
            if let Some(item) = item {
                *item = name(item, desk);
            }
        }
        ToProvider::Units(_)
        | ToProvider::Options { .. }
        | ToProvider::Awake { .. }
        | ToProvider::Button { .. }
        | ToProvider::Ask { .. }
        | ToProvider::Watch { .. }
        | ToProvider::Unwatch { .. }
        | ToProvider::Run { .. }
        | ToProvider::StopRun { .. }
        | ToProvider::Listened { .. }
        | ToProvider::Soundboards { .. }
        | ToProvider::LookUp { .. } => {}
    }
    message
}

impl Daemon {
    /// Somebody can see one that is connected.
    pub(super) fn is_a_deck_awake(&self) -> bool {
        // In standby, another desk has the screen.
        self.desks().any(|desk| desk.screen.is_some())
    }

    /// One for each deck.
    fn desks(&self) -> impl Iterator<Item = &Desk> {
        self.all_desks().filter(|desk| !desk.is_for_standby())
    }

    /// Also those that stand in for a deck in standby.
    fn all_desks(&self) -> impl Iterator<Item = &Desk> {
        std::iter::once(&self.desk).chain(&self.others)
    }

    /// False: there is no such deck, and nothing changes.
    pub(super) fn turn_to(&mut self, number: usize) -> bool {
        if self.desk.number == number {
            return true;
        }
        let mut others = self.others.iter_mut();
        let Some(other) = others.find(|desk| desk.number == number) else {
            return false;
        };
        std::mem::swap(&mut self.desk, other);
        true
    }

    /// Turns to each deck, and back.
    pub(super) fn on_all(&mut self, mut work: impl FnMut(&mut Self)) {
        let current = self.desk.number;
        let numbers: Vec<usize> = self.all_desks().map(|desk| desk.number).collect();
        for number in numbers {
            if self.turn_to(number) {
                work(self);
            }
        }
        self.turn_to(current);
    }

    /// The one that is connected for the longest time comes first.
    pub(super) fn in_order(&self) -> Vec<&Desk> {
        let mut desks: Vec<&Desk> = self.desks().collect();
        desks.sort_by_key(|desk| desk.number);
        desks
    }

    pub(super) fn shown_on(&self, desk: usize, item: &str) -> Option<&Shown> {
        let desk = self.all_desks().find(|one| one.number == desk)?;
        desk.shown.get(item)
    }

    /// The deck for everybody who does not choose one.
    pub(super) fn first(&self) -> &Desk {
        let first = self.desks().min_by_key(|desk| desk.number);
        first.unwrap_or(&self.desk)
    }

    /// The number of the deck that a connection is about.
    pub(super) fn desk_of(&self, connection: u64) -> usize {
        let connection = self.connections.get(&connection);
        let wanted = connection.and_then(|connection| connection.deck.as_ref());
        let chosen = wanted.and_then(|id| self.desks().find(|desk| desk.id == *id));
        chosen.unwrap_or_else(|| self.first()).number
    }

    /// The id of an item and the number of its deck, from the name that a provider uses.
    pub(super) fn split(&self, name: &str) -> (String, usize) {
        // Somebody can write an id that looks like the name of an item on another deck.
        match parse(name) {
            (item, desk) if desk > 0 && self.store.item(name).is_none() => (item.to_owned(), desk),
            _ => (name.to_owned(), 0),
        }
    }

    /// Turns to the deck of an item and returns its id. None: that deck is gone.
    pub(super) fn turn_to_item(&mut self, name: &str) -> Option<String> {
        let (item, desk) = self.split(name);
        self.turn_to(desk).then_some(item)
    }

    /// How providers know an item, on the current deck if it is there.
    pub(super) fn name_of(&self, item: &str) -> String {
        let mut desks = self.all_desks();
        let desk = desks.find(|desk| desk.shown.get(item).is_some_and(|shown| shown.is_told));
        name(item, desk.map_or(0, |desk| desk.number))
    }

    pub(super) fn deck_event(&mut self, event: DeckEvent) {
        match event {
            DeckEvent::Connected(screen) => self.deck_connected(screen),
            DeckEvent::Disconnected(id) => self.deck_gone(&id),
            DeckEvent::Blocked(blocked) => {
                for new in blocked.iter().filter(|new| !self.blocked.contains(new)) {
                    eprintln!("usrdeckd: {}", new.problem);
                }
                self.blocked = blocked;
                self.lay_out_for_blocked();
                self.on_all(|daemon| daemon.tell_status());
            }
            DeckEvent::Input(id, input) => {
                let desk = self.desks().find(|desk| desk.id == id);
                let desk = desk.filter(|desk| desk.deck.is_some());
                let Some(number) = desk.map(|desk| desk.number) else {
                    return;
                };
                self.turn_to(number);
                if self.check(input).is_ok() {
                    let deck = self.layout_deck();
                    self.is_counting = self.stats.count(input, &deck);
                    self.input_for_routines(input);
                    self.input(input, None);
                    self.is_counting = false;
                }
            }
        }
    }

    fn deck_connected(&mut self, screen: Box<Screen>) {
        let info = screen.info().clone();
        let has_other = self.desk.deck.is_some() || !self.others.is_empty();
        if has_other {
            let is_free = |number: &usize| self.desks().all(|desk| desk.number != *number);
            let number = (0..).find(is_free).unwrap_or_default();
            let state = self.state.take(&info.id);
            let desk = Desk::new(number, info.id.clone(), state);
            self.others.push(std::mem::replace(&mut self.desk, desk));
        } else if self.desk.id != info.id {
            // Until now this one was for a deck that is not there.
            self.release(|_| true);
            self.desk.state = self.state.take(&info.id);
            self.desk.shows.restore(&self.desk.state.slides);
            self.desk.id = info.id.clone();
        }
        self.used_last(&info);
        self.stats.connected(&info);
        screen.set_brightness(self.desk.state.brightness);
        // The deck is empty, so it needs all of them again.
        self.desk.pictures.clear();
        self.desk.deck = Some(info);
        self.desk.screen = Some(screen);
        self.note_use();
        self.settle();
        self.state_changed();
        self.decks_changed();
        self.paint_all();
        self.tell_status();
    }

    /// For the time without a deck, also after the next start.
    fn used_last(&mut self, deck: &DeckInfo) {
        self.state.last = deck.id.clone();
        self.state.layout = Some(deck.clone());
        self.layout = deck.clone();
    }

    /// The pages in the editor should fit the deck that is there, even if another program has it.
    fn lay_out_for_blocked(&mut self) {
        if self.desks().any(|desk| desk.deck.is_some()) {
            return;
        }
        let mut decks = self
            .blocked
            .iter()
            .filter_map(|blocked| blocked.deck.as_ref());
        let own = decks.clone().find(|deck| deck.id == self.desk.id);
        let Some(deck) = own.or_else(|| decks.next()).cloned() else {
            return;
        };
        if deck == self.layout {
            return;
        }
        self.release(|_| true);
        self.layout = deck;
        self.desk.pictures.clear();
        self.arrange_all();
        self.paint_all();
    }

    fn deck_gone(&mut self, id: &str) {
        let desk = self.desks().find(|desk| desk.id == id);
        let Some(number) = desk.map(|desk| desk.number) else {
            return;
        };
        self.turn_to(number);
        self.end_standby();
        self.stats.disconnected(id);
        let deck = self.desk.deck.take();
        self.desk.screen = None;
        self.desk.preview = Preview::default();
        self.desk.board = Board::default();
        if self.others.is_empty() {
            if let Some(deck) = deck {
                self.used_last(&deck);
                self.state_changed();
            }
            // The editor goes on without a deck, see `layout_deck`.
            self.release(|held| held.connection.is_none());
        } else {
            self.empty();
            let mut others = self.others.iter();
            let next = others.position(|desk| !desk.is_for_standby());
            self.desk = self.others.swap_remove(next.unwrap_or_default());
        }
        self.decks_changed();
        self.tell_status();
    }

    /// Lets everything go that is on the current deck.
    pub(super) fn empty(&mut self) {
        self.release(|_| true);
        self.desk.waiting.clear();
        self.desk.panel = None;
        for shown in std::mem::take(&mut self.desk.shown).into_values() {
            self.hide(&shown);
        }
    }

    fn decks_changed(&mut self) {
        let numbers: Vec<u64> = self.connections.keys().copied().collect();
        for number in numbers {
            self.move_connection(number, false);
        }
        self.arrange_all();
        self.watch_processor();
    }

    pub(super) fn arrange_all(&mut self) {
        let first = self.first();
        let (number, deck) = (first.number, first.deck.clone());
        let layout = || DeckInfo {
            simulated: true,
            ..self.layout.clone()
        };
        let deck = deck.or_else(|| self.is_watched(number).then(layout));
        if self.plugin_deck != deck {
            self.plugins.set_deck(deck.clone());
            self.plugin_deck = deck;
        }
        self.on_all(Self::arrange);
        self.tell_code();
        self.tell_conditions();
    }

    /// Without a deck there is nothing to slow down.
    pub(super) fn watch_processor(&mut self) {
        let has_deck = self.desks().any(|desk| desk.deck.is_some());
        let is_wanted = self.settings.slow_when_busy && has_deck;
        self.busy.turn(is_wanted, Instant::now());
    }

    /// From now on the connection is about this deck.
    pub(super) fn use_deck(&mut self, number: u64, deck: Option<String>) -> Result<(), String> {
        if let Some(id) = &deck
            && !self.state.decks.contains_key(id)
        {
            return Err(format!("there is no deck {id}"));
        }
        if let Some(connection) = self.connections.get_mut(&number) {
            connection.deck = deck;
        }
        Ok(())
    }

    /// Tells a connection everything about its deck, when that is another one now.
    pub(super) fn move_connection(&mut self, number: u64, is_forced: bool) {
        let desk = self.desk_of(number);
        let Some(connection) = self.connections.get_mut(&number) else {
            return;
        };
        if !connection.is_subscribed || (connection.desk == Some(desk) && !is_forced) {
            return;
        }
        connection.desk = Some(desk);
        let output = connection.output.clone();
        let current = self.desk.number;
        // The items there may rest until now, or have to go on for nobody.
        self.arrange_all();
        self.turn_to(desk);
        output.send(&Message::Event(Told::Status(self.status(&self.desk))));
        self.tell_everything(&output);
        self.tell_decks();
        self.turn_to(current);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_items_on_other_decks() {
        assert_eq!(name("a1", 0), "a1");
        assert_eq!(name("a1", 1), "a1~2");
        assert_eq!(parse("a1~2"), ("a1", 1));
        for own in ["a1", "a~", "a~1", "a~0", "a~b", "~"] {
            assert_eq!(parse(own), (own, 0));
        }
    }
}
