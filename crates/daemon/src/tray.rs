// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The icon in the tray of the desktop, as a StatusNotifierItem on the session bus.
//!
//! Desktops without a tray have nobody who listens to it. Then the icon waits quietly until a tray
//! starts, and the same is true for a session bus that is not there yet.

mod icon;
mod menu;
mod open;
#[cfg(test)]
mod tests;

use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use async_channel::{Receiver, Sender};
use futures_lite::{StreamExt, future};
use usrdeck_core::ipc::{Call, Request, Status};
use zbus::connection::Builder;
use zbus::object_server::SignalEmitter;
use zbus::{Connection, MatchRule, MessageStream, interface};

use self::menu::Menu;
use crate::daemon::Event;

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";
/// A tray that hangs must not stop the icon for long.
const PATIENCE: Duration = Duration::from_secs(5);
/// Until the next try when there is no session bus.
const PAUSE: Duration = Duration::from_secs(10);
/// No connection of the socket has this number, so the replies go nowhere.
const NOBODY: u64 = u64::MAX;

/// What the icon and its menu show.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub status: Status,
    /// Id and name of each profile.
    pub profiles: Vec<(String, String)>,
    /// Id and name of each page of the open profile.
    pub pages: Vec<(String, String)>,
}

pub struct Tray {
    views: Sender<Option<Box<View>>>,
}

impl Tray {
    /// Nothing is in the tray before the first `show`.
    pub fn start(events: SyncSender<Event>) -> Self {
        Self::start_on(None, Desk::new(events, Box::new(open::editor)))
    }

    /// `address` is the bus of a test.
    fn start_on(address: Option<String>, desk: Desk) -> Self {
        let (views, inbox) = async_channel::unbounded();
        let thread = thread::Builder::new().name("tray".into()).spawn(move || {
            zbus::block_on(run(address.as_deref(), &inbox, &Arc::new(desk)));
        });
        if let Err(error) = thread {
            eprintln!("usrdeckd: cannot start the tray icon: {error}");
        }
        Self { views }
    }

    /// None takes the icon away. It is fine to call this when nothing changed.
    pub fn show(&self, view: Option<View>) {
        let _ = self.views.try_send(view.map(Box::new));
    }
}

/// What the objects on the bus share.
struct Desk {
    events: SyncSender<Event>,
    /// Starts the editor. The text is the activation token of the click.
    open: Box<dyn Fn(Option<String>) + Send + Sync>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    view: Option<View>,
    menu: Menu,
    /// Wayland lets a program come to the front only with this. The tray gives it before a click.
    token: Option<String>,
}

impl Desk {
    fn new(events: SyncSender<Event>, open: Box<dyn Fn(Option<String>) + Send + Sync>) -> Self {
        Self {
            events,
            open,
            state: Mutex::default(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn open_editor(&self) {
        let token = self.state().token.take();
        (self.open)(token);
    }

    fn call(&self, call: Call) {
        let request = Request { id: 0, call };
        // A daemon that is too busy for a click loses it, instead of holding up the bus.
        let _ = self.events.try_send(Event::Request(NOBODY, request));
    }
}

async fn run(address: Option<&str>, inbox: &Receiver<Option<Box<View>>>, desk: &Arc<Desk>) {
    let mut wanted = None;
    loop {
        let Some(view) = wanted.take() else {
            match inbox.recv().await {
                Ok(view) => wanted = view,
                Err(_) => return,
            }
            continue;
        };
        {
            let mut state = desk.state();
            state.menu.update(&view);
            state.view = Some(*view);
        }
        match serve(address, inbox, desk).await {
            Ok(End::Off) => {}
            Ok(End::Stop) => return,
            // There is no bus, or it ended.
            Err(_) => {
                thread::sleep(PAUSE);
                wanted = desk.state().view.clone().map(Box::new);
                while let Ok(view) = inbox.try_recv() {
                    wanted = view;
                }
            }
        }
    }
}

enum End {
    Off,
    Stop,
}

/// Until the icon is switched off, the daemon ends or the bus is gone. Closing the connection takes
/// the icon out of the tray.
async fn serve(
    address: Option<&str>,
    inbox: &Receiver<Option<Box<View>>>,
    desk: &Arc<Desk>,
) -> zbus::Result<End> {
    let name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
    let bus = address.map_or_else(Builder::session, Builder::address);
    let bus = bus
        .method_timeout(PATIENCE)
        .serve_at(ITEM_PATH, Item(Arc::clone(desk)))
        .serve_at(MENU_PATH, menu::Object(Arc::clone(desk)))
        .name(name.as_str())
        .build()
        .await?;
    let owners = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender("org.freedesktop.DBus")
        .interface("org.freedesktop.DBus")
        .member("NameOwnerChanged")
        .add_arg(WATCHER)
        .build()?;
    let mut owners = MessageStream::for_match_rule(owners, &bus, None).await?;
    register(&bus, &name).await;

    enum Next {
        View(Option<Option<Box<View>>>),
        /// Whether there is a tray now.
        Watcher(Option<bool>),
    }
    loop {
        let view = async { Next::View(inbox.recv().await.ok()) };
        let watcher = async {
            let message = owners.next().await.and_then(Result::ok);
            Next::Watcher(message.map(|message| {
                let owners = message.body().deserialize::<(String, String, String)>();
                owners.is_ok_and(|(_, _, new)| !new.is_empty())
            }))
        };
        match future::or(view, watcher).await {
            Next::View(None) => return Ok(End::Stop),
            Next::View(Some(None)) => return Ok(End::Off),
            Next::View(Some(Some(view))) => change(&bus, desk, *view).await?,
            Next::Watcher(None) => return Err(zbus::Error::InvalidReply),
            Next::Watcher(Some(true)) => register(&bus, &name).await,
            Next::Watcher(Some(false)) => {}
        }
    }
}

/// Without a tray this fails, and `NameOwnerChanged` tells when there is one.
async fn register(bus: &Connection, name: &str) {
    let _ = bus
        .call_method(
            Some(WATCHER),
            WATCHER_PATH,
            Some(WATCHER),
            "RegisterStatusNotifierItem",
            &name,
        )
        .await;
}

async fn change(bus: &Connection, desk: &Desk, view: View) -> zbus::Result<()> {
    let (is_tip_new, revision) = {
        let mut state = desk.state();
        let is_tip_new = state.view.as_ref().map(tip) != Some(tip(&view));
        let revision = state.menu.update(&view).then_some(state.menu.revision);
        state.view = Some(view);
        (is_tip_new, revision)
    };
    if is_tip_new {
        Item::new_tool_tip(&SignalEmitter::new(bus, ITEM_PATH)?).await?;
    }
    if let Some(revision) = revision {
        menu::Object::layout_updated(&SignalEmitter::new(bus, MENU_PATH)?, revision, 0).await?;
    }
    Ok(())
}

/// One line about the deck.
fn tip(view: &View) -> String {
    let status = &view.status;
    let deck = match (&status.problem, &status.deck) {
        (Some(problem), _) => return problem.clone(),
        (None, None) => return "No deck is connected".into(),
        (None, Some(deck)) => &deck.name,
    };
    let name = |all: &[(String, String)], id: &str| {
        let entry = all.iter().find(|(other, _)| other == id);
        entry.map(|(_, name)| name.clone()).unwrap_or_default()
    };
    let profile = name(&view.profiles, &status.profile);
    let page = name(&view.pages, &status.page);
    format!("{deck}: {profile}, {page}")
}

/// The text of a tooltip can have markup.
fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

struct Item(Arc<Desk>);

#[interface(name = "org.kde.StatusNotifierItem", introspection_docs = false)]
impl Item {
    #[zbus(property)]
    fn category(&self) -> &'static str {
        "Hardware"
    }

    #[zbus(property)]
    fn id(&self) -> &'static str {
        "usrdeck"
    }

    #[zbus(property)]
    fn title(&self) -> &'static str {
        "usrdeck"
    }

    #[zbus(property)]
    fn status(&self) -> &'static str {
        "Active"
    }

    #[zbus(property)]
    fn icon_name(&self) -> &'static str {
        ""
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<icon::Pixmap> {
        icon::all()
    }

    /// Icon name, pictures, title and text.
    #[zbus(property)]
    fn tool_tip(&self) -> (String, Vec<icon::Pixmap>, String, String) {
        let text = self.0.state().view.as_ref().map(tip).unwrap_or_default();
        let text = escaped(&text);
        (String::new(), Vec::new(), "usrdeck".into(), text)
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn menu(&self) -> zbus::OwnedObjectPath {
        zbus::ObjectPath::from_static_str_unchecked(MENU_PATH).into()
    }

    fn activate(&self, _x: i32, _y: i32) {
        self.0.open_editor();
    }

    fn provide_xdg_activation_token(&self, token: String) {
        self.0.state().token = Some(token).filter(|token| !token.is_empty());
    }

    #[zbus(signal)]
    async fn new_tool_tip(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}
