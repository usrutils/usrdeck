// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Answers the calls of pages and plugins, see `core::api`.
//!
//! Nothing here trusts the sender: the daemon looks up itself who asks, which code that is and
//! what the user allowed it, each time.

use std::cell::RefCell;
use std::collections::HashSet;

use serde_json::json;
use usrdeck_core::action::Place;
use usrdeck_core::api::{
    self, LookInfo, MOST_CALL, MOST_OPEN, MOST_PER_SECOND, MOST_PROFILE, MOST_REPLY, PageName,
    ProfileName, Topic,
};
use usrdeck_core::draw::GREEN;
use usrdeck_core::grant::{Permission, SubjectKind, is_code};
use usrdeck_core::routine::ACTION;
use usrdeck_core::units;

use super::routines::WEB;
use super::*;
use crate::services::{Answer, Ask, Order, PlayerDo, Services, Source, address};

const PATIENCE: Duration = Duration::from_secs(api::PATIENCE);
const SECOND: Duration = Duration::from_secs(1);
/// Something that the user sees or that starts a program counts as much as this many calls.
const HEAVY: u32 = 10;
/// Opening the browser more than once in a second is no use to anybody.
const HEAVIEST: u32 = MOST_PER_SECOND / 2 + 1;
/// Events that wait to be told. More are dropped.
const MOST_EVENTS: usize = 512;
/// Pages that called once. Those that are gone are forgotten when there are more.
const MOST_GUESTS: usize = 200;
/// An action that a page started has this long until it is hidden again.
const SHORT: Duration = Duration::from_secs(10);
const MOST_SHORT: usize = 128;

/// The provider, and the item as the provider knows it. None: the plugin itself.
type Who = (String, Option<String>);

/// A page or plugin that called.
struct Guest {
    /// Its input is held under this number, like that of a connection.
    number: u64,
    /// The code that called.
    hash: String,
    open: BTreeSet<u64>,
    topics: BTreeSet<Topic>,
    second: Instant,
    spent: u32,
    /// It may hold keys down.
    has_pressed: bool,
}

impl Guest {
    fn spend(&mut self, cost: u32) -> Result<(), String> {
        if self.second.elapsed() > SECOND {
            (self.second, self.spent) = (Instant::now(), 0);
        }
        self.spent = self.spent.saturating_add(cost);
        if self.spent > MOST_PER_SECOND {
            return Err("too many calls in a second".into());
        }
        Ok(())
    }
}

struct Waiting {
    who: Who,
    id: u64,
    until: Instant,
    /// The plugin that has to answer. None: a service.
    plugin: Option<String>,
}

/// An action that runs without an item.
struct Short {
    until: Instant,
    provider: String,
    item: String,
    /// The routine that started it.
    routine: Option<String>,
}

/// Something that happened, until it is told.
struct Heard {
    /// If it is about one deck.
    desk: Option<usize>,
    topic: Topic,
    value: Value,
    /// See `Api::cause`.
    cause: BTreeSet<String>,
}

/// Who asks, as the daemon sees it.
pub(super) struct Caller {
    pub(super) subject: String,
    pub(super) name: String,
    pub(super) hash: String,
    pub(super) granted: Vec<Permission>,
}

pub(super) struct Api {
    services: Box<dyn Services>,
    guests: HashMap<Who, Guest>,
    waiting: BTreeMap<u64, Waiting>,
    pub(super) next: u64,
    events: RefCell<Vec<Heard>>,
    /// What routines listen to.
    pub(super) routine_topics: BTreeSet<Topic>,
    /// The routines that led to what happens at this moment.
    pub(super) cause: BTreeSet<String>,
    watched: HashSet<Source>,
    /// Plugins that know that somebody listens to them.
    listened: HashSet<String>,
    short: Vec<Short>,
}

impl Api {
    pub(super) fn new(services: Box<dyn Services>) -> Self {
        Self {
            services,
            guests: HashMap::new(),
            waiting: BTreeMap::new(),
            next: 0,
            events: RefCell::default(),
            routine_topics: BTreeSet::new(),
            cause: BTreeSet::new(),
            watched: HashSet::new(),
            listened: HashSet::new(),
            short: Vec::new(),
        }
    }

    /// If this plugin starts again, it has to be told again.
    pub(super) fn stopped(&mut self, plugin: &str) {
        self.listened.remove(plugin);
    }

    pub(super) fn order(&mut self, ticket: u64, order: Order) {
        self.services.ask(ticket, order);
    }

    /// The routine that started an action without an item.
    pub(super) fn routine_of(&self, item: &str) -> Option<String> {
        let mut short = self.short.iter();
        short.find(|short| short.item == item)?.routine.clone()
    }

    pub(super) fn due(&self) -> Option<Instant> {
        let waiting = self.waiting.values().map(|waiting| waiting.until);
        let short = self.short.iter().map(|short| short.until);
        waiting.chain(short).min()
    }

    /// Keeps an event until `Daemon::do_what_is_due_for_pages`.
    fn hear(&self, desk: Option<usize>, topic: Topic, value: impl FnOnce() -> Value) {
        let mut guests = self.guests.values();
        if !guests.any(|guest| guest.topics.contains(&topic))
            && !self.routine_topics.contains(&topic)
        {
            return;
        }
        let mut events = self.events.borrow_mut();
        if events.len() < MOST_EVENTS {
            events.push(Heard {
                desk,
                topic,
                value: value(),
                cause: self.cause.clone(),
            });
        }
    }

    /// Of the events for programs on the socket, those that pages can get too.
    pub(super) fn overhear(&self, desk: Option<usize>, event: &Told) {
        let topic = match event {
            Told::Status(_) | Told::Slide { .. } => Topic::Deck,
            Told::Input(_) => Topic::Input,
            Told::Profile(_) | Told::ProfileDeleted { .. } => Topic::Profiles,
            Told::Settings(_) => {
                self.hear(desk, Topic::Look, || Value::Null);
                Topic::Profiles
            }
            // Pictures are too many, and grants are nobody's business.
            Told::Picture { .. }
            | Told::Code(_)
            | Told::Console(_)
            | Told::Decks(_)
            | Told::Actions(_)
            | Told::Plugins(_)
            | Told::Panel { .. }
            | Told::Browser(_)
            | Told::Installing(_)
            | Told::Conditions(_)
            | Told::Block(_)
            | Told::Routines(_)
            | Told::Routine(_)
            | Told::Failed { .. } => return,
        };
        self.hear(desk, topic, || json!(event));
    }
}

fn source_of(topic: &Topic) -> Option<Source> {
    Some(match topic {
        Topic::System => Source::System,
        Topic::Player => Source::Player,
        Topic::Sound => Source::Sound,
        _ => return None,
    })
}

fn is_longer(value: &Value, most: usize) -> bool {
    serde_json::to_vec(value).map_or(true, |text| text.len() > most)
}

impl Daemon {
    /// Without this, pages get no values of the computer.
    pub fn set_services(&mut self, services: Box<dyn Services>) {
        self.api = Api::new(services);
    }

    /// Err: there is nobody who could ask.
    fn caller(&self, (provider, item): &Who) -> Result<Caller, String> {
        let nobody = || "this item is not on the deck".to_owned();
        if let Some(id) = item.as_ref().filter(|_| provider == WEB)
            && self.routines.desk_of(id).is_some()
        {
            let mut routines = self.routines().iter();
            let routine = routines.find(|routine| routine.id == *id);
            let routine = routine.ok_or("this routine is gone")?;
            let (hash, granted) = self.pass_of_routine(routine).ok_or("it has no script")?;
            return Ok(Caller {
                subject: id.clone(),
                name: routine.name.clone(),
                hash,
                granted: granted.ok_or("the script is not allowed any more")?,
            });
        }
        if let Some(name) = item {
            if let Some(watch) = self
                .watches
                .get(name)
                .filter(|it| it.provider() == provider)
            {
                let pass = watch.pass.as_ref().ok_or_else(nobody)?;
                let granted = self.grants.get(SubjectKind::Item, name, &pass.hash);
                return Ok(Caller {
                    subject: name.clone(),
                    name: "A condition".into(),
                    hash: pass.hash.clone(),
                    granted: granted.unwrap_or_default(),
                });
            }
            let (id, desk) = self.split(name);
            let shown = self.shown_on(desk, &id).filter(|shown| shown.is_told);
            let shown = shown.ok_or_else(nobody)?;
            let item = &shown.slot.item;
            if provider_of(&item.action) != provider {
                return Err(nobody());
            }
            if let Some(pass) = &shown.pass {
                // Asked again, because the user may have changed it since.
                let granted = self.grants.get(SubjectKind::Item, &id, &pass.hash);
                let info = self.info(&item.action).map(|info| info.name.clone());
                return Ok(Caller {
                    name: item.look.title.clone().or(info).unwrap_or_default(),
                    subject: id,
                    hash: pass.hash.clone(),
                    granted: granted.unwrap_or_default(),
                });
            }
        }
        if provider == usrdeck_core::soundboard::PROVIDER {
            return Ok(self.soundboard_caller());
        }
        // The page belongs to a plugin, and so does its code.
        let mut list = self.plugin_list().into_iter();
        let info = list.find(|info| info.id == *provider);
        let info = info.ok_or("this plugin is not there")?;
        Ok(Caller {
            subject: info.id,
            name: info.name,
            hash: info.hash,
            granted: info.granted.unwrap_or_default(),
        })
    }

    /// What the user allowed a native plugin.
    pub(super) fn granted_to(&self, plugin: &str) -> Result<Vec<Permission>, String> {
        let who = (plugin.to_owned(), None);
        self.caller(&who).map(|caller| caller.granted)
    }

    pub(super) fn page_calls(
        &mut self,
        provider: &str,
        id: u64,
        item: Option<String>,
        call: Value,
    ) {
        let who = (provider.to_owned(), item);
        let result = match self.routine_who(&who) {
            Some(routine) => self.as_routine(&routine, |daemon| daemon.try_call(&who, id, call)),
            None => self.try_call(&who, id, call),
        };
        match result {
            Ok(Some(value)) => self.reply_page(&who, id, Ok(value)),
            // Somebody else answers.
            Ok(None) => {}
            Err(error) => self.reply_page(&who, id, Err(error)),
        }
    }

    /// The routine whose script calls.
    fn routine_who(&self, (provider, item): &Who) -> Option<String> {
        let id = item.as_ref().filter(|_| provider == WEB)?;
        self.routines.desk_of(id).map(|_| id.clone())
    }

    fn try_call(&mut self, who: &Who, id: u64, call: Value) -> Result<Option<Value>, String> {
        let caller = self.caller(who)?;
        self.welcome(who, &caller.hash);
        let guest = self.api.guests.get_mut(who).ok_or("too many pages call")?;
        guest.spend(1)?;
        if guest.open.contains(&id) {
            return Err(format!("the call {id} is still open"));
        }
        let number = guest.number;
        if is_longer(&call, MOST_PROFILE) {
            return Err("the call is too long".into());
        }
        let is_long = is_longer(&call, MOST_CALL);
        let call: api::Call =
            serde_json::from_value(call).map_err(|error| format!("this is no call: {error}"))?;
        if is_long && !matches!(call, api::Call::SaveProfile(_)) {
            return Err("the call is too long".into());
        }
        for needed in call.needs() {
            if !caller.granted.contains(&needed) {
                return Err(format!("not allowed: {needed}"));
            }
        }
        guest.spend(match call {
            api::Call::Notify { .. } | api::Call::Run { .. } | api::Call::RunAction { .. } => HEAVY,
            api::Call::Open { .. } => HEAVIEST,
            _ => 0,
        })?;
        // The rest is about the deck that the page is on.
        self.turn_to_caller(who)?;
        let routine = self.routine_who(who);
        if let Some(routine) = &routine {
            self.note_echo(routine, &call);
        }

        let order = match call {
            api::Call::System => Order::Ask(Ask::System),
            api::Call::Player => Order::Ask(Ask::Player),
            api::Call::PlayerDo(what) => Order::Ask(Ask::PlayerDo(match what {
                api::PlayerDo::Toggle => PlayerDo::Toggle,
                api::PlayerDo::Next => PlayerDo::Next,
                api::PlayerDo::Previous => PlayerDo::Previous,
                api::PlayerDo::Seek { to } => PlayerDo::Seek { to },
            })),
            api::Call::Sound => Order::Ask(Ask::Sound),
            api::Call::SetSound { id, level, muted } => {
                if level.is_some_and(|level| !(0.0..=1.0).contains(&level)) {
                    return Err("the level goes from 0 to 1".into());
                }
                Order::Ask(Ask::SetSound { id, level, muted })
            }
            api::Call::Notify { title, text } => Order::Notify { title, text },
            api::Call::Run { program, arguments } => Order::Run { program, arguments },
            api::Call::Open { address: text } => Order::Open(address(&text)?),
            api::Call::Ask { plugin, name, with } => {
                self.ask_plugin(who, id, &caller, plugin, name, with)?;
                return Ok(None);
            }
            other => return self.answer_page(who, number, other).map(Some),
        };
        let ticket = self.wait_for(who, id, None)?;
        self.api.services.ask(ticket, order);
        Ok(None)
    }

    /// The calls that the daemon can answer at once.
    fn answer_page(&mut self, who: &Who, number: u64, call: api::Call) -> Result<Value, String> {
        let call = match call {
            api::Call::Status => Call::Status,
            api::Call::Decks => Call::Decks,
            api::Call::Command(command) if self.routine_who(who).is_some() => {
                self.with_brightness(|daemon| daemon.answer(number, Call::Command(command)))?;
                return Ok(Value::Null);
            }
            api::Call::Command(command) => Call::Command(command),
            api::Call::Input(input) => {
                if let Some(guest) = self.api.guests.get_mut(who) {
                    guest.has_pressed = true;
                }
                Call::Input(input)
            }
            api::Call::Profiles => Call::Profiles,
            api::Call::SaveProfile(profile) => Call::SaveProfile(profile),
            api::Call::DeleteProfile { id } => Call::DeleteProfile { id },
            api::Call::Settings => Call::Settings,
            api::Call::SaveSettings(settings) => Call::SaveSettings(settings),
            api::Call::RunAction { action, settings } => {
                let routine = self.routine_who(who);
                self.run_action(&action, settings, routine.as_deref())?;
                return Ok(Value::Null);
            }
            api::Call::Look => return Ok(json!(self.look(who))),
            api::Call::Pages => return Ok(json!(self.page_names())),
            api::Call::Icon { name } => {
                let is_name = name.contains(':') && !name.contains(['/', '\\']);
                let icon = is_name.then(|| usrdeck_render::icon_svg(&name)).flatten();
                return Ok(icon.ok_or("there is no such icon")?.into());
            }
            api::Call::Subscribe { topics } => {
                if let Some(guest) = self.api.guests.get_mut(who) {
                    guest.topics.extend(topics);
                }
                return Ok(Value::Null);
            }
            api::Call::Unsubscribe { topics } => {
                if let Some(guest) = self.api.guests.get_mut(who) {
                    guest.topics.retain(|topic| !topics.contains(topic));
                }
                return Ok(Value::Null);
            }
            api::Call::Items
            | api::Call::ChangeLook { .. }
            | api::Call::ClearSpot { .. }
            | api::Call::PutItem { .. }
            | api::Call::Restore
            | api::Call::Keep => {
                if self.routine_who(who).is_none() {
                    return Err("only a routine can do this".into());
                }
                return self.change_deck(call);
            }
            api::Call::System
            | api::Call::Player
            | api::Call::PlayerDo(_)
            | api::Call::Sound
            | api::Call::SetSound { .. }
            | api::Call::Notify { .. }
            | api::Call::Run { .. }
            | api::Call::Open { .. }
            | api::Call::Ask { .. } => return Err("this takes a while".into()),
        };
        self.answer(number, call)
    }

    /// Knows the caller from now on. With other code it is somebody new.
    fn welcome(&mut self, who: &Who, hash: &str) {
        let known = self.api.guests.get(who);
        if known.is_some_and(|guest| guest.hash != hash) {
            self.forget(who);
        } else if known.is_some() {
            return;
        }
        if self.api.guests.len() >= MOST_GUESTS {
            let all: Vec<Who> = self.api.guests.keys().cloned().collect();
            for old in all {
                if self.caller(&old).is_err() {
                    self.forget(&old);
                }
            }
        }
        if self.api.guests.len() >= MOST_GUESTS {
            return;
        }
        self.api.next += 1;
        let guest = Guest {
            // Connections count from below.
            number: u64::MAX - self.api.next,
            hash: hash.into(),
            open: BTreeSet::new(),
            topics: BTreeSet::new(),
            second: Instant::now(),
            spent: 0,
            has_pressed: false,
        };
        self.api.guests.insert(who.clone(), guest);
    }

    /// Its open calls get no answer any more, because the new code could take it for its own.
    pub(super) fn forget(&mut self, who: &Who) {
        self.api.waiting.retain(|_, waiting| waiting.who != *who);
        if let Some(guest) = self.api.guests.remove(who) {
            self.let_go(guest.number);
        }
    }

    /// Releases what the page of an item on the current deck holds down.
    pub(super) fn let_go_of(&mut self, item: &str) {
        let desk = self.desk.number;
        let mut numbers = Vec::new();
        for ((_, name), guest) in &self.api.guests {
            let name = name.as_ref().filter(|_| guest.has_pressed);
            if name.is_some_and(|name| self.split(name) == (item.to_owned(), desk)) {
                numbers.push(guest.number);
            }
        }
        for number in numbers {
            self.let_go(number);
        }
    }

    fn let_go(&mut self, number: u64) {
        self.on_all(|daemon| daemon.release(|held| held.connection == Some(number)));
    }

    /// Err: the deck of a routine is gone, and another one is not meant.
    fn turn_to_caller(&mut self, who: &Who) -> Result<(), String> {
        if let Some(desk) = self
            .routine_who(who)
            .and_then(|id| self.routines.desk_of(&id))
        {
            let is_there = self.turn_to_or_awake(desk);
            let problem = "the deck is not connected any more";
            return is_there.then_some(()).ok_or(problem.into());
        }
        let (provider, item) = who;
        let mut workers = self.workers.iter();
        let desk = match item {
            Some(item) => Some(self.split(item).1),
            None => {
                let worker = workers.find(|worker| worker.name == *provider);
                worker.map(|worker| worker.desk)
            }
        };
        if !desk.is_some_and(|desk| self.turn_to_or_awake(desk)) {
            self.turn_to(self.first().number);
        }
        Ok(())
    }

    fn wait_for(&mut self, who: &Who, id: u64, plugin: Option<String>) -> Result<u64, String> {
        let guest = self.api.guests.get_mut(who).ok_or("too many pages call")?;
        if guest.open.len() >= MOST_OPEN {
            return Err("too many calls are open".into());
        }
        guest.open.insert(id);
        self.api.next += 1;
        let waiting = Waiting {
            who: who.clone(),
            id,
            until: Instant::now() + PATIENCE,
            plugin,
        };
        self.api.waiting.insert(self.api.next, waiting);
        Ok(self.api.next)
    }

    fn finish(&mut self, ticket: u64, result: Result<Value, String>) {
        let Some(waiting) = self.api.waiting.remove(&ticket) else {
            return;
        };
        if let Some(guest) = self.api.guests.get_mut(&waiting.who) {
            guest.open.remove(&waiting.id);
        }
        self.reply_page(&waiting.who, waiting.id, result);
    }

    fn reply_page(&mut self, (provider, item): &Who, id: u64, result: Result<Value, String>) {
        let result = match result {
            Ok(value) if is_longer(&value, MOST_REPLY) => {
                Outcome::Error("the answer is too long".into())
            }
            Ok(value) => Outcome::Ok(value),
            Err(error) => Outcome::Error(error),
        };
        let reply = ToProvider::Reply {
            id,
            item: item.clone(),
            result,
        };
        self.send_as_is(provider, reply);
    }

    /// For messages that have the name of the item already.
    pub(super) fn send_as_is(&mut self, provider: &str, message: ToProvider) {
        let mut workers = self.workers.iter_mut();
        if let Some(worker) = workers.find(|worker| worker.name == provider) {
            worker.send(message);
        }
    }

    fn ask_plugin(
        &mut self,
        who: &Who,
        id: u64,
        caller: &Caller,
        plugin: String,
        name: String,
        with: Value,
    ) -> Result<(), String> {
        let is_running = self.workers.iter().any(|worker| worker.name == plugin);
        let mut list = self.plugin_list().into_iter();
        let info = list.find(|info| info.id == plugin);
        let info = info.ok_or_else(|| format!("there is no plugin {plugin}"))?;
        if info.removed {
            return Err(format!("the plugin {} is removed", info.name));
        }
        if info.changed {
            return Err(format!("the plugin {} is off", info.name));
        }
        if !is_running {
            return Err(format!("the plugin {} is not running", info.name));
        }
        if !info.apis.iter().any(|api| api.name == name) {
            return Err(format!("{} does not offer {name}", info.name));
        }
        let ticket = self.wait_for(who, id, Some(plugin.clone()))?;
        let message = ToProvider::Ask {
            id: ticket,
            from: caller.subject.clone(),
            from_name: caller.name.clone(),
            name,
            with,
        };
        self.send_as_is(&plugin, message);
        Ok(())
    }

    /// A plugin can only answer what it was asked itself.
    pub(super) fn plugin_answers(&mut self, provider: &str, ticket: u64, result: Outcome) {
        if look_up::is_own(ticket) {
            self.has_told_sounds(provider, ticket, result);
            return;
        }
        let waiting = self.api.waiting.get(&ticket);
        if waiting.is_some_and(|waiting| waiting.plugin.as_deref() == Some(provider)) {
            let result = match result {
                Outcome::Ok(value) => Ok(value),
                Outcome::Error(error) => Err(error),
            };
            self.finish(ticket, result);
        }
    }

    pub(super) fn plugin_emits(&mut self, provider: &str, name: &str, with: &Value) {
        let topic = Topic::Plugin(provider.into());
        self.api
            .hear(None, topic, || json!({"name": name, "with": with}));
    }

    pub(super) fn service_answers(&mut self, answer: Answer) {
        match answer {
            Answer::Reply { id, result } => {
                let waiting = self.api.waiting.get(&id);
                if waiting.is_some_and(|waiting| waiting.plugin.is_none()) {
                    self.finish(id, result);
                }
            }
            Answer::Changed { topic, value } => {
                let topic = match topic {
                    Source::System => Topic::System,
                    Source::Player => Topic::Player,
                    Source::Sound => Topic::Sound,
                };
                self.api.hear(None, topic, || value);
            }
        }
    }

    /// Presses an action that is not on the deck.
    pub(super) fn run_action(
        &mut self,
        action: &str,
        settings: Value,
        routine: Option<&str>,
    ) -> Result<(), String> {
        if action == ACTION && routine.is_some() {
            // Nobody could tell what led to it.
            return Err("a routine starts another one with the command routine".into());
        }
        let info = self.info(action);
        let info = info.ok_or_else(|| format!("there is no action {action}"))?;
        // It would need a question of its own.
        if is_code(info) {
            return Err("an action with code cannot be started like this".into());
        }
        if self.api.short.len() >= MOST_SHORT {
            return Err("too many actions are running".into());
        }
        let mut places = [Place::Key, Place::Dial, Place::Strip].into_iter();
        let place = places.find(|place| info.places.contains(place));
        let place = place.ok_or("this action has no place")?;
        let (width, height) = match place {
            Place::Key => (120, 120),
            Place::Dial => (0, 0),
            Place::Strip => (info.width, 100),
        };
        self.api.next += 1;
        // No item has such an id, because usrdeck makes them without spaces.
        let item = format!("started {}", self.api.next);
        let provider = provider_of(action).to_owned();
        let show = ToProvider::Show {
            item: item.clone(),
            action: action.into(),
            settings,
            place,
            position: 0,
            width,
            height,
            look: Look::default(),
        };
        let one = || item.clone();
        let press = match place {
            Place::Key => vec![
                ToProvider::KeyDown { item: one() },
                ToProvider::KeyUp { item: one() },
            ],
            Place::Dial => vec![
                ToProvider::DialDown {
                    item: one(),
                    dial: 0,
                },
                ToProvider::DialUp {
                    item: one(),
                    dial: 0,
                },
            ],
            Place::Strip => vec![ToProvider::Tap {
                item: one(),
                x: width / 2,
                y: height / 2,
                long: false,
            }],
        };
        let mut workers = self.workers.iter_mut();
        if let Some(worker) = workers.find(|worker| worker.name == provider) {
            // Its commands are about this one.
            worker.desk = self.desk.number;
        }
        for message in std::iter::once(show).chain(press) {
            self.send_as_is(&provider, message);
        }
        self.api.short.push(Short {
            until: Instant::now() + SHORT,
            provider,
            item,
            routine: routine.map(Into::into),
        });
        Ok(())
    }

    fn look(&self, (_, item): &Who) -> LookInfo {
        let named = item.as_ref().map(|item| self.split(item));
        let shown = named.and_then(|(id, desk)| self.shown_on(desk, &id));
        let look = shown.map(|shown| &shown.slot.item.look);
        let accent = look.and_then(|look| look.accent.clone());
        let accent = accent.or_else(|| self.settings.accent.clone());
        let font = look.and_then(|look| look.font.clone());
        LookInfo {
            accent: accent.unwrap_or_else(|| GREEN.into()),
            font: font.or_else(|| self.settings.font.clone()),
            units: self.settings.units.resolve(),
            locale: units::language(),
        }
    }

    fn page_names(&self) -> Vec<ProfileName> {
        let page = |page: &Page| PageName {
            id: page.id.clone(),
            name: page.name.clone(),
            parent: page.parent.clone(),
        };
        let profiles = self.store.all().into_iter();
        let names = profiles.map(|profile| ProfileName {
            id: profile.id.clone(),
            name: profile.name.clone(),
            pages: profile.pages.iter().map(page).collect(),
        });
        names.collect()
    }

    /// Late answers, events, and what is left over from pages that went away.
    pub(super) fn do_what_is_due_for_pages(&mut self, now: Instant) {
        let mut late = Vec::new();
        for (ticket, waiting) in &self.api.waiting {
            let is_there = |name: &String| self.workers.iter().any(|worker| worker.name == *name);
            if waiting.plugin.as_ref().is_some_and(|name| !is_there(name)) {
                late.push((*ticket, "the plugin has stopped"));
            } else if waiting.until <= now {
                late.push((*ticket, "there was no answer in time"));
            }
        }
        for (ticket, problem) in late {
            self.finish(ticket, Err(problem.into()));
        }
        let short = std::mem::take(&mut self.api.short).into_iter();
        let (over, short): (Vec<_>, Vec<_>) = short.partition(|short| short.until <= now);
        self.api.short = short;
        for Short { provider, item, .. } in over {
            self.send_as_is(&provider, ToProvider::Hide { item });
        }
        let api = &self.api;
        if !api.guests.is_empty()
            || !api.routine_topics.is_empty()
            || !api.watched.is_empty()
            || !api.listened.is_empty()
        {
            self.tell_pages();
        }
    }

    /// Tells the plugins that come with usrdeck whether somebody listens to them, so they do no work
    /// for nobody.
    fn tell_listened(&mut self, open: &[(Who, Option<usize>, BTreeSet<Topic>)]) {
        let mut listened = HashSet::new();
        let topics = open.iter().flat_map(|(_, _, topics)| topics);
        for topic in topics.chain(&self.api.routine_topics) {
            if let Topic::Plugin(id) = topic
                && self.is_bundled(id)
                && self.workers.iter().any(|worker| worker.name == *id)
            {
                listened.insert(id.clone());
            }
        }
        let old = std::mem::replace(&mut self.api.listened, listened.clone());
        for id in listened.symmetric_difference(&old) {
            let is_on = listened.contains(id);
            self.send_as_is(id, ToProvider::Listened { is_on });
        }
    }

    fn tell_pages(&mut self) {
        let topics = self.api.routine_topics.iter();
        let mut watched: HashSet<Source> = topics.filter_map(source_of).collect();
        let mut open = Vec::new();
        let mut gone = Vec::new();
        for (who, guest) in &self.api.guests {
            if guest.topics.is_empty() && !guest.has_pressed {
                continue;
            }
            let caller = self.caller(who).ok();
            let Some(caller) = caller.filter(|caller| caller.hash == guest.hash) else {
                if guest.has_pressed {
                    gone.push((who.clone(), guest.number));
                }
                continue;
            };
            let is_granted = |topic: &&Topic| {
                let needed = topic.needs();
                needed.is_none_or(|needed| caller.granted.contains(&needed))
            };
            let topics: BTreeSet<Topic> = guest.topics.iter().filter(is_granted).cloned().collect();
            watched.extend(topics.iter().filter_map(source_of));
            let desk = match self.routine_who(who) {
                Some(routine) => self.routines.desk_of(&routine),
                None => who.1.as_ref().map(|item| self.split(item).1),
            };
            open.push((who.clone(), desk, topics));
        }
        // Nobody else would let go of the keys that they hold.
        for (who, number) in gone {
            self.let_go(number);
            if let Some(guest) = self.api.guests.get_mut(&who) {
                guest.has_pressed = false;
            }
        }
        for source in [Source::System, Source::Player, Source::Sound] {
            let is_on = watched.contains(&source);
            if is_on != self.api.watched.contains(&source) {
                self.api.services.watch(source, is_on);
            }
        }
        self.api.watched = watched;
        self.tell_listened(&open);

        for heard in self.api.events.take() {
            let Heard {
                desk,
                topic,
                value,
                cause,
            } = heard;
            if is_longer(&value, MOST_REPLY) {
                continue;
            }
            if self.api.routine_topics.contains(&topic) {
                let old = std::mem::replace(&mut self.api.cause, cause);
                self.event_for_routines(desk, &topic, &value);
                self.api.cause = old;
            }
            for (who, own, topics) in &open {
                let is_elsewhere = desk.zip(*own).is_some_and(|(desk, own)| desk != own);
                if is_elsewhere || !topics.contains(&topic) {
                    continue;
                }
                let event = match topic {
                    Topic::Look => json!(self.look(who)),
                    _ => value.clone(),
                };
                let mut workers = self.workers.iter_mut();
                let worker = workers.find(|worker| worker.name == who.0);
                // Events may get lost, but nothing else that the provider has to know.
                if let Some(worker) = worker.filter(|worker| worker.has_room()) {
                    worker.send(ToProvider::Event {
                        item: who.1.clone(),
                        topic: topic.clone(),
                        event,
                    });
                }
            }
        }
    }
}
