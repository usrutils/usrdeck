// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The calls of the plugin browser and of installations, see `core::catalog`. Only programs on the
//! socket can make them: `core::api`, which pages and plugins use, has no words for them.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde_json::json;
use usrdeck_catalog::{Approved, Here, Order, Prepared, Shop};
use usrdeck_core::catalog::{EntryKind, IS_OFF, InstallFrom, PATIENCE, Progress};
use usrdeck_core::ipc::PluginKind;
use usrdeck_pictures::packs;
use usrdeck_plugins::package::Package;
use uuid::Uuid;

use super::*;

/// Loads at the same time. The others wait.
const MOST_AT_ONCE: usize = 4;
const MOST_WAITING: usize = 500;
/// Between two reports of how far a load is.
const PAUSE: Duration = Duration::from_millis(100);

type Work = Box<dyn FnOnce() + Send>;

/// Threads that are there only while there is something to do.
#[derive(Clone, Default)]
struct Queue(Arc<Mutex<(VecDeque<Work>, usize)>>);

impl Queue {
    fn add(&self, work: Work) -> Result<(), String> {
        let mut inside = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if inside.0.len() >= MOST_WAITING {
            return Err("too many plugins are loading".into());
        }
        inside.0.push_back(work);
        if inside.1 >= MOST_AT_ONCE {
            return Ok(());
        }
        let queue = self.clone();
        let thread = thread::Builder::new().name("shop".into());
        match thread.spawn(move || queue.work()) {
            Ok(_) => {
                inside.1 += 1;
                Ok(())
            }
            // One of the others takes it.
            Err(_) if inside.1 > 0 => Ok(()),
            Err(error) => {
                inside.0.pop_back();
                Err(format!("cannot start a thread: {error}"))
            }
        }
    }

    fn work(&self) {
        loop {
            let mut inside = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(work) = inside.0.pop_front() else {
                inside.1 -= 1;
                return;
            };
            drop(inside);
            // A thread that is gone would be missed forever.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
        }
    }
}

struct Ticket {
    connection: u64,
    until: Instant,
    prepared: Box<Prepared>,
}

#[derive(Default)]
pub(super) struct Counter {
    /// None in tests.
    shop: Option<Arc<Shop>>,
    queue: Queue,
    /// What the user was asked and has not answered yet.
    tickets: BTreeMap<String, Ticket>,
    /// By connection and request. True: nobody wants it any more.
    loading: BTreeMap<(u64, u64), Arc<AtomicBool>>,
}

impl Counter {
    pub(super) fn due(&self) -> Option<Instant> {
        self.tickets.values().map(|ticket| ticket.until).min()
    }

    fn stop_loading(&self, connection: u64) {
        for ((own, _), is_over) in &self.loading {
            if *own == connection {
                is_over.store(true, Ordering::Relaxed);
            }
        }
    }
}

pub(super) fn is_for_shop(call: &Call) -> bool {
    matches!(
        call,
        Call::Browser
            | Call::SetBrowser { .. }
            | Call::SetPluginSource { .. }
            | Call::PluginCatalog { .. }
            | Call::PluginPreview { .. }
            | Call::PluginUpdates { .. }
            | Call::PrepareInstall { .. }
            | Call::ConfirmInstall { .. }
            | Call::CancelInstall { .. }
    )
}

impl Daemon {
    pub fn open_shop(&mut self, shop: Shop) {
        self.counter.shop = Some(Arc::new(shop));
    }

    /// `asker` is the connection and the id of its request.
    pub(super) fn ask_shop(&mut self, asker: (u64, u64), call: Call) {
        match self.try_shop(asker, call) {
            Ok(Some(value)) => self.reply(asker.0, asker.1, Ok(value)),
            // The answer comes later.
            Ok(None) => {}
            Err(problem) => self.reply(asker.0, asker.1, Err(problem)),
        }
    }

    fn try_shop(&mut self, asker: (u64, u64), call: Call) -> Result<Option<Value>, String> {
        let shop = self.counter.shop.clone().ok_or(IS_OFF)?;
        match call {
            Call::Browser => return Ok(Some(json!(shop.browser()))),
            Call::SetBrowser { enabled } => {
                shop.set_enabled(enabled)?;
                self.shop_changed(&shop);
            }
            Call::SetPluginSource { address } => {
                shop.set_source(address)?;
                self.shop_changed(&shop);
            }
            Call::PluginCatalog { refresh } => {
                let plugins = self.installed_plugins();
                self.load(asker, move || {
                    Ok(json!(shop.catalog(refresh, &here(plugins))?))
                })?;
                return Ok(None);
            }
            Call::PluginUpdates { refresh } => {
                let plugins = self.installed_plugins();
                self.load(asker, move || {
                    Ok(json!(shop.updates(refresh, &here(plugins))?))
                })?;
                return Ok(None);
            }
            Call::PluginPreview { id } => {
                self.load(asker, move || {
                    let png = shop.preview(&id)?;
                    Ok(BASE64_STANDARD.encode(&*png).into())
                })?;
                return Ok(None);
            }
            Call::PrepareInstall { from } => {
                self.prepare(asker, shop, from)?;
                return Ok(None);
            }
            Call::ConfirmInstall { ticket, trust } => {
                return self.confirm(asker, &shop, &ticket, trust);
            }
            Call::CancelInstall { ticket: None } => self.counter.stop_loading(asker.0),
            Call::CancelInstall { ticket: Some(name) } => {
                let tickets = &mut self.counter.tickets;
                tickets.retain(|own, ticket| *own != name || ticket.connection != asker.0);
            }
            _ => return Err("this is not for the plugin browser".into()),
        }
        Ok(Some(Value::Null))
    }

    /// Those that did not come with usrdeck.
    fn installed_plugins(&self) -> BTreeSet<String> {
        let list = self.plugins.list().into_iter();
        let list = list.filter(|info| info.kind != PluginKind::BuiltIn);
        list.map(|info| info.id).collect()
    }

    fn shop_changed(&mut self, shop: &Shop) {
        // What came from a list needs the browser until the end.
        let tickets = &mut self.counter.tickets;
        tickets.retain(|_, ticket| ticket.prepared.question.commit.is_none());
        self.tell(&Told::Browser(shop.browser()));
    }

    fn load(
        &self,
        (connection, id): (u64, u64),
        work: impl FnOnce() -> Result<Value, String> + Send + 'static,
    ) -> Result<(), String> {
        let events = self.events.clone();
        self.counter.queue.add(Box::new(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
            let result = result.unwrap_or_else(|_| Err("this did not work".into()));
            let _ = events.send(Event::Answered(connection, id, result));
        }))
    }

    fn prepare(
        &mut self,
        (connection, id): (u64, u64),
        shop: Arc<Shop>,
        from: InstallFrom,
    ) -> Result<(), String> {
        // Nobody answers two questions at once.
        self.counter.stop_loading(connection);
        let tickets = &mut self.counter.tickets;
        tickets.retain(|_, ticket| ticket.connection != connection);

        let is_over = Arc::new(AtomicBool::new(false));
        let events = self.events.clone();
        let flag = is_over.clone();
        let entry = match &from {
            InstallFrom::Catalog(entry) => entry.clone(),
            InstallFrom::File(path) => path.clone(),
        };
        let work = move || {
            let told = Mutex::new(None::<Instant>);
            let progress = |done: u64, total: u64| {
                let mut told = told.lock().unwrap_or_else(PoisonError::into_inner);
                if done == total || told.is_none_or(|told| told.elapsed() > PAUSE) {
                    *told = Some(Instant::now());
                    let entry = entry.clone();
                    let progress = Told::Installing(Progress { entry, done, total });
                    // It does not matter when one gets lost.
                    let _ = events.try_send(Event::TellOne(connection, progress));
                }
                !flag.load(Ordering::Relaxed)
            };
            let work = || shop.prepare(&from, &progress);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
            let result = result.unwrap_or_else(|_| Err("these files cannot be read".into()));
            let _ = events.send(Event::Prepared(connection, id, result.map(Box::new)));
        };
        self.counter.queue.add(Box::new(work))?;
        self.counter.loading.insert((connection, id), is_over);
        Ok(())
    }

    /// Everything is loaded and checked. The user gets the question now.
    pub(super) fn has_prepared(
        &mut self,
        connection: u64,
        id: u64,
        result: Result<Box<Prepared>, String>,
    ) {
        let is_over = self.counter.loading.remove(&(connection, id));
        let is_wanted = is_over.is_some_and(|flag| !flag.load(Ordering::Relaxed))
            && self.connections.contains_key(&connection);
        let result = result.and_then(|mut prepared| {
            // The browser can have been turned off since.
            let shop = self.counter.shop.as_ref();
            let is_open = shop.is_some_and(|shop| {
                let browser = shop.browser();
                browser.enabled && browser.source == prepared.question.source
            });
            // Those that come with usrdeck can have no folder, so the package does not know.
            let is_own = |info: &PluginInfo| {
                info.kind == PluginKind::BuiltIn && info.id == prepared.question.id
            };
            if prepared.question.kind != EntryKind::Icons && self.plugins.list().iter().any(is_own)
            {
                return Err(format!("the name {} is taken", prepared.question.id));
            }
            if !is_wanted || (prepared.question.commit.is_some() && !is_open) {
                return Err("it was cancelled".into());
            }
            let name = Uuid::new_v4().simple().to_string();
            prepared.question.ticket.clone_from(&name);
            let question = json!(prepared.question);
            let ticket = Ticket {
                connection,
                until: Instant::now() + Duration::from_secs(PATIENCE),
                prepared,
            };
            self.counter.tickets.insert(name, ticket);
            Ok(question)
        });
        self.reply(connection, id, result);
    }

    fn confirm(
        &mut self,
        asker: (u64, u64),
        shop: &Arc<Shop>,
        name: &str,
        trust: bool,
    ) -> Result<Option<Value>, String> {
        let tickets = &mut self.counter.tickets;
        let is_right =
            |ticket: &Ticket| ticket.connection == asker.0 && ticket.until > Instant::now();
        if !tickets.get(name).is_some_and(is_right) {
            return Err("there is no such question any more. Start the installation again".into());
        }
        let needs_trust = |ticket: &Ticket| ticket.prepared.question.needs_trust;
        if !trust && tickets.get(name).is_some_and(needs_trust) {
            return Err("the user has to say first that the author is trusted".into());
        }
        let ticket = tickets.remove(name).ok_or("it is gone")?;
        // Reading all files again takes a while for a large plugin.
        let (shop, events) = (shop.clone(), self.events.clone());
        self.counter.queue.add(Box::new(move || {
            let work = || match ticket.prepared.approve(trust)? {
                Approved::Plugin(package, order) => Ok(Err((package, order))),
                Approved::Icons(ready, mut order) => {
                    let is_there = ready.replaces().is_some();
                    let added = ready
                        .keep(is_there)
                        .map_err(|problem| problem.to_string())?;
                    let _ = events.send(Event::IconsReloaded);
                    order.installed.notes.extend(added.notes);
                    Ok(Ok(json!(shop.installed(order))))
                }
                Approved::Code(installed) => Ok(Ok(json!(installed))),
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
            let event = match result.unwrap_or_else(|_| Err("this did not work".into())) {
                Ok(Ok(value)) => Event::Answered(asker.0, asker.1, Ok(value)),
                Ok(Err((package, order))) => Event::Approved(asker, package, order),
                Err(problem) => Event::Answered(asker.0, asker.1, Err(problem)),
            };
            let _ = events.send(event);
        }))?;
        Ok(None)
    }

    /// The user said yes, and the files are still the same.
    pub(super) fn install(&mut self, asker: (u64, u64), package: Package, order: Order) {
        let id = package.id.clone();
        let result = self.reload_plugins(|plugins| plugins.install(package));
        let shop = self.counter.shop.clone();
        let result = result.and_then(|()| {
            let shop = shop.ok_or(IS_OFF)?;
            let mut installed = shop.installed(order);
            let plugins = self.plugins.list();
            let problem = plugins.into_iter().find(|info| info.id == id);
            if let Some(problem) = problem.and_then(|info| info.problem) {
                let note = format!("It is there, but does not run: {problem}");
                installed.notes.push(note);
            }
            Ok(json!(installed))
        });
        self.reply(asker.0, asker.1, result);
    }

    /// The connection is closed.
    pub(super) fn leave_shop(&mut self, connection: u64) {
        self.counter.stop_loading(connection);
        let tickets = &mut self.counter.tickets;
        tickets.retain(|_, ticket| ticket.connection != connection);
    }

    pub(super) fn forget_old_tickets(&mut self, now: Instant) {
        self.counter.tickets.retain(|_, ticket| ticket.until > now);
    }

    /// The user took it away.
    pub(super) fn forget_origin(&self, plugin: &str) {
        if let Some(shop) = &self.counter.shop
            && let Err(problem) = shop.forget(plugin)
        {
            eprintln!("usrdeckd: {problem}");
        }
    }
}

fn here(plugins: BTreeSet<String>) -> Here {
    let packs = packs::own().into_iter().map(|pack| pack.family);
    Here {
        plugins,
        packs: packs.collect(),
    }
}
