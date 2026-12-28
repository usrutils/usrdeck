// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! On a bus of their own, so that no icon comes up in the tray of the one who runs them.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, sync_channel};
use std::time::Duration;

use usrdeck_core::ipc::Status;
use usrdeck_core::model::DeckInfo;
use usrdeck_core::provider::Command as Order;
use usrdeck_device::Simulated;
use zbus::{OwnedVariant, Variant};

use super::*;
use crate::tray::NOBODY;
use std::collections::HashMap;

const LONG: Duration = Duration::from_secs(10);

struct Bus(Child, String);

impl Bus {
    /// None: this computer has no dbus-daemon.
    fn start() -> Option<Self> {
        let mut child = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address"])
            .stdout(Stdio::piped())
            .spawn()
            .ok()?;
        let mut address = String::new();
        BufReader::new(child.stdout.take()?)
            .read_line(&mut address)
            .ok()?;
        Some(Self(child, address.trim().to_owned()))
    }

    async fn connect(&self) -> Connection {
        Builder::address(self.1.as_str()).build().await.unwrap()
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The part of the desktop that collects the icons.
struct Watcher(Sender<String>);

#[interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(&self, service: String) {
        let _ = self.0.try_send(service);
    }
}

fn view(page: &str) -> View {
    let pair = |id: &str, name: &str| (id.to_owned(), name.to_owned());
    View {
        status: Status {
            deck: Some(DeckInfo {
                name: "Deck <1>".into(),
                ..Simulated::info()
            }),
            layout: None,
            profile: "a".into(),
            page: page.into(),
            version: String::new(),
            problem: None,
            brightness: 50,
            standby: false,
        },
        profiles: vec![pair("a", "Main_1"), pair("b", "Games")],
        pages: vec![pair("p1", "First"), pair("p2", "Second")],
    }
}

/// The fake tray runs on the thread of the test, so nothing here may block.
async fn soon(items: &Receiver<String>) -> String {
    let (late, clock) = async_channel::bounded(1);
    thread::spawn(move || {
        thread::sleep(LONG);
        late.try_send(())
    });
    let too_late = async {
        clock.recv().await.unwrap();
        panic!("no icon came");
    };
    future::or(async { items.recv().await.unwrap() }, too_late).await
}

type Row = (i32, HashMap<String, OwnedVariant>);

async fn ask(bus: &Connection, item: &str, method: &str) -> zbus::Message {
    let path = Some("org.kde.StatusNotifierItem");
    bus.call_method(Some(item), ITEM_PATH, path, method, &(0, 0))
        .await
        .unwrap()
}

async fn rows(bus: &Connection, item: &str) -> Vec<Row> {
    let body = (Vec::<i32>::new(), Vec::<String>::new());
    let interface = Some("com.canonical.dbusmenu");
    bus.call_method(
        Some(item),
        MENU_PATH,
        interface,
        "GetGroupProperties",
        &body,
    )
    .await
    .unwrap()
    .body()
    .deserialize()
    .unwrap()
}

fn text(row: &Row, key: &str) -> Option<String> {
    let value = row.1.get(key)?;
    String::try_from(value.clone()).ok()
}

async fn click(bus: &Connection, item: &str, label: &str) {
    let rows = rows(bus, item).await;
    let row = rows
        .iter()
        .find(|row| text(row, "label").as_deref() == Some(label));
    let body = (row.unwrap().0, "clicked", Variant::from(0), 0_u32);
    let interface = Some("com.canonical.dbusmenu");
    bus.call_method(Some(item), MENU_PATH, interface, "Event", &body)
        .await
        .unwrap();
}

async fn tool_tip(bus: &Connection, item: &str) -> String {
    type Tip = (String, Vec<icon::Pixmap>, String, String);
    let body = ("org.kde.StatusNotifierItem", "ToolTip");
    let interface = Some("org.freedesktop.DBus.Properties");
    let reply = bus.call_method(Some(item), ITEM_PATH, interface, "Get", &body);
    let value: OwnedVariant = reply.await.unwrap().body().deserialize().unwrap();
    Tip::try_from(value).unwrap().3
}

#[test]
fn a_tray_shows_it_and_its_clicks_arrive() {
    let Some(bus) = Bus::start() else {
        eprintln!("skipped, there is no dbus-daemon");
        return;
    };
    let (events, inbox) = sync_channel(8);
    let (opened, opens) = mpsc::channel();
    let desk = Desk::new(events, Box::new(move |token| opened.send(token).unwrap()));
    let tray = Tray::start_on(Some(bus.1.clone()), desk);
    let next = || match inbox.recv_timeout(LONG) {
        Ok(Event::Request(NOBODY, request)) => request.call,
        _ => panic!("not a request"),
    };

    zbus::block_on(async {
        // The icon is there first and has to wait for the tray.
        tray.show(Some(view("p1")));
        thread::sleep(Duration::from_millis(300));
        let (found, items) = async_channel::unbounded();
        let desktop = bus.connect().await;
        desktop
            .object_server()
            .at(WATCHER_PATH, Watcher(found))
            .await
            .unwrap();
        desktop.request_name(WATCHER).await.unwrap();
        let item = soon(&items).await;
        assert!(item.starts_with("org.kde.StatusNotifierItem-"), "{item}");

        assert_eq!(
            tool_tip(&desktop, &item).await,
            "Deck &lt;1&gt;: Main_1, First"
        );
        let labels = |rows: &[Row]| -> Vec<String> {
            rows.iter().filter_map(|row| text(row, "label")).collect()
        };
        let on = |rows: &[Row]| -> Vec<String> {
            let is_on = |row: &&Row| row.1.get("toggle-state") == Some(&OwnedVariant::from(1));
            rows.iter()
                .filter(is_on)
                .filter_map(|row| text(row, "label"))
                .collect()
        };
        let all = rows(&desktop, &item).await;
        assert_eq!(
            labels(&all),
            [
                "Open usrdeck",
                "Profiles",
                "Main__1",
                "Games",
                "Pages",
                "First",
                "Second",
                "Quit"
            ]
        );
        assert_eq!(on(&all), ["Main__1", "First"]);

        ask(&desktop, &item, "Activate").await;
        assert_eq!(opens.recv_timeout(LONG).unwrap(), None);
        desktop
            .call_method(
                Some(item.as_str()),
                ITEM_PATH,
                Some("org.kde.StatusNotifierItem"),
                "ProvideXdgActivationToken",
                &"token",
            )
            .await
            .unwrap();
        click(&desktop, &item, "Open usrdeck").await;
        assert_eq!(opens.recv_timeout(LONG).unwrap().as_deref(), Some("token"));

        click(&desktop, &item, "Games").await;
        assert_eq!(next(), Call::Command(Order::Profile { id: "b".into() }));
        click(&desktop, &item, "Second").await;
        assert_eq!(next(), Call::Command(Order::Page { id: "p2".into() }));
        click(&desktop, &item, "Quit").await;
        assert_eq!(next(), Call::Quit);

        // The whole tree, as most trays read it.
        let body = (0, -1, Vec::<String>::new());
        let interface = Some("com.canonical.dbusmenu");
        let layout = desktop
            .call_method(
                Some(item.as_str()),
                MENU_PATH,
                interface,
                "GetLayout",
                &body,
            )
            .await
            .unwrap();
        assert_eq!(layout.body().signature().to_string(), "(u(ia{sv}av))");
        type Tree = (u32, (i32, HashMap<String, OwnedVariant>, Vec<OwnedVariant>));
        let (_, (_, _, top)): Tree = layout.body().deserialize().unwrap();
        assert_eq!(top.len(), 6);

        // Another page, then the tray starts again, then no deck.
        tray.show(Some(view("p2")));
        thread::sleep(Duration::from_millis(300));
        assert_eq!(on(&rows(&desktop, &item).await), ["Main__1", "Second"]);
        desktop.release_name(WATCHER).await.unwrap();
        desktop.request_name(WATCHER).await.unwrap();
        assert_eq!(soon(&items).await, item);
        let mut gone = view("p2");
        gone.status.deck = None;
        tray.show(Some(gone));
        thread::sleep(Duration::from_millis(300));
        assert_eq!(tool_tip(&desktop, &item).await, "No deck is connected");

        // Switched off, its name leaves the bus. Switched on, it comes back.
        tray.show(None);
        thread::sleep(Duration::from_millis(300));
        let name = zbus::names::BusName::try_from(item.as_str()).unwrap();
        let names = zbus::fdo::DBusProxy::new(&desktop).await.unwrap();
        assert!(!names.name_has_owner(name).await.unwrap());
        tray.show(Some(view("p1")));
        assert_eq!(soon(&items).await, item);
    });
}
