// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A virtual keyboard through `/dev/uinput`. It works the same on Wayland and X11 and asks
//! nothing while it is used, but the user has to be allowed to open that file.

use std::collections::HashMap;
use std::io;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, EventType, InputEvent, KeyCode};
use zbus::zvariant::OwnedVariant;

use super::layout::{Layout, Stroke, media};
use crate::worker::{Out, spawn};

/// The desktop needs a moment before it listens to a new keyboard.
const SETTLE: Duration = Duration::from_millis(400);
/// Some programs lose keys that come faster.
const BETWEEN: Duration = Duration::from_millis(4);

enum Order {
    Wake,
    Sleep,
    /// Hold a combination until `Release`.
    Hold {
        item: String,
        keys: String,
    },
    Release {
        item: String,
    },
    Press {
        item: String,
        keys: String,
    },
    Media {
        item: String,
        key: String,
    },
    Text {
        item: String,
        text: String,
    },
}

/// Gives orders to the thread with the keyboard.
#[derive(Clone)]
pub struct Keyboard {
    orders: Sender<Order>,
}

impl Keyboard {
    pub fn start(out: Out) -> Self {
        let (orders, inbox) = channel();
        spawn("keyboard", move || Hands::new(out).run(inbox));
        Self { orders }
    }

    fn order(&self, order: Order) {
        let _ = self.orders.send(order);
    }

    /// Makes the keyboard before the first press, so that one is not late.
    pub fn wake(&self) {
        self.order(Order::Wake);
    }

    pub fn sleep(&self) {
        self.order(Order::Sleep);
    }

    pub fn hold(&self, item: &str, keys: &str) {
        let (item, keys) = (item.into(), keys.into());
        self.order(Order::Hold { item, keys });
    }

    pub fn release(&self, item: &str) {
        self.order(Order::Release { item: item.into() });
    }

    pub fn press(&self, item: &str, keys: &str) {
        let (item, keys) = (item.into(), keys.into());
        self.order(Order::Press { item, keys });
    }

    pub fn media(&self, item: &str, key: &str) {
        let (item, key) = (item.into(), key.into());
        self.order(Order::Media { item, key });
    }

    pub fn text(&self, item: &str, text: &str) {
        let (item, text) = (item.into(), text.into());
        self.order(Order::Text { item, text });
    }
}

struct Device {
    keys: VirtualDevice,
    ready: Instant,
}

/// The thread with the keyboard.
struct Hands {
    out: Out,
    device: Option<Device>,
    held: HashMap<String, Vec<u16>>,
    bus: Option<zbus::Connection>,
    layout: Option<((String, String), Layout)>,
}

impl Hands {
    fn new(out: Out) -> Self {
        Self {
            out,
            device: None,
            held: HashMap::new(),
            bus: None,
            layout: None,
        }
    }

    fn run(mut self, inbox: Receiver<Order>) {
        for order in inbox {
            let (item, result) = match order {
                Order::Wake => {
                    // A press reports it when this does not work.
                    let _ = self.open();
                    continue;
                }
                Order::Sleep => {
                    // Without the device the desktop releases all of its keys.
                    self.device = None;
                    self.held.clear();
                    self.bus = None;
                    continue;
                }
                Order::Hold { item, keys } => {
                    let result = self.hold(&item, &keys);
                    (item, result)
                }
                Order::Release { item } => {
                    let result = self.release(&item);
                    (item, result)
                }
                Order::Press { item, keys } => {
                    let result = self.hold(&item, &keys);
                    let result = result.and_then(|()| self.release(&item));
                    (item, result)
                }
                Order::Media { item, key } => {
                    let code = media(&key).ok_or_else(|| format!("There is no key {key:?}"));
                    let result = code.and_then(|code| self.emit(&[(code, true), (code, false)]));
                    (item, result)
                }
                Order::Text { item, text } => {
                    let result = self.text(&text);
                    (item, result)
                }
            };
            self.out.result(&item, result);
        }
    }

    fn hold(&mut self, item: &str, keys: &str) -> Result<(), String> {
        self.release(item)?;
        let keys = self.layout()?.shortcut(keys)?;
        self.held.insert(item.into(), keys.clone());
        let down: Vec<_> = keys.iter().map(|key| (*key, true)).collect();
        self.emit(&down)
    }

    fn release(&mut self, item: &str) -> Result<(), String> {
        let Some(keys) = self.held.remove(item) else {
            return Ok(());
        };
        let up: Vec<_> = keys.iter().rev().map(|key| (*key, false)).collect();
        self.emit(&up)
    }

    fn text(&mut self, text: &str) -> Result<(), String> {
        let strokes = self.layout()?.text(text)?;
        self.emit(&events(&strokes))
    }

    fn emit(&mut self, keys: &[(u16, bool)]) -> Result<(), String> {
        let device = self.open()?;
        let wait = device.ready.saturating_duration_since(Instant::now());
        std::thread::sleep(wait);
        for (key, down) in keys {
            let event = InputEvent::new(EventType::KEY.0, *key, i32::from(*down));
            let sent = device.keys.emit(&[event]);
            if let Err(error) = sent {
                self.device = None;
                return Err(format!("The key was not sent: {error}"));
            }
            std::thread::sleep(BETWEEN);
        }
        Ok(())
    }

    fn open(&mut self) -> Result<&mut Device, String> {
        if self.device.is_none() {
            let keys = create().map_err(|error| match error.kind() {
                io::ErrorKind::PermissionDenied => {
                    "No access to /dev/uinput. Install the udev rules of usrdeck, then log in again."
                        .to_string()
                }
                io::ErrorKind::NotFound => {
                    "There is no /dev/uinput. Load the kernel module uinput.".to_string()
                }
                _ => format!("The virtual keyboard does not work: {error}"),
            })?;
            self.device = Some(Device {
                keys,
                ready: Instant::now() + SETTLE,
            });
        }
        self.device.as_mut().ok_or_else(String::new)
    }

    /// The layout that is on now. The user may have switched it since the last press.
    fn layout(&mut self) -> Result<&Layout, String> {
        let names = zbus::block_on(self.layout_names()).unwrap_or_else(|_| {
            (
                from_environment("LAYOUT", "us"),
                from_environment("VARIANT", ""),
            )
        });
        if self
            .layout
            .as_ref()
            .is_none_or(|(known, _)| *known != names)
        {
            let layout = Layout::new(&names.0, &names.1)
                .ok_or_else(|| format!("The keyboard layout {} is unknown", names.0))?;
            self.layout = Some((names, layout));
        }
        let layout = self.layout.as_ref().map(|(_, layout)| layout);
        layout.ok_or_else(String::new)
    }

    /// Plasma knows which layout is on. Elsewhere it is the one of the system.
    async fn layout_names(&mut self) -> zbus::Result<(String, String)> {
        let bus = match &self.bus {
            Some(bus) => bus.clone(),
            None => zbus::Connection::session().await?,
        };
        self.bus = Some(bus.clone());
        if let Ok(names) = plasma_layout(&bus).await {
            return Ok(names);
        }
        let system = zbus::Connection::system().await?;
        let mut names = [String::new(), String::new()];
        for (name, property) in names.iter_mut().zip(["X11Layout", "X11Variant"]) {
            let reply = system
                .call_method(
                    Some("org.freedesktop.locale1"),
                    "/org/freedesktop/locale1",
                    Some("org.freedesktop.DBus.Properties"),
                    "Get",
                    &("org.freedesktop.locale1", property),
                )
                .await?;
            let value: OwnedVariant = reply.body().deserialize()?;
            let list = String::try_from(value).unwrap_or_default();
            // The first of `de,us`.
            *name = list.split(',').next().unwrap_or_default().to_string();
        }
        let [layout, variant] = names;
        if layout.is_empty() {
            return Err(zbus::Error::Failure("no layout is set".into()));
        }
        Ok((layout, variant))
    }
}

async fn plasma_layout(bus: &zbus::Connection) -> zbus::Result<(String, String)> {
    let call = async |method: &'static str| {
        let (name, path) = ("org.kde.keyboard", "/Layouts");
        let interface = Some("org.kde.KeyboardLayouts");
        bus.call_method(Some(name), path, interface, method, &())
            .await
    };
    let number: u32 = call("getLayout").await?.body().deserialize()?;
    let list: Vec<(String, String, String)> = call("getLayoutsList").await?.body().deserialize()?;
    let layout = list.into_iter().nth(number as usize);
    let (name, variant, _) = layout.ok_or(zbus::Error::Failure("no layout".into()))?;
    Ok((name, variant))
}

fn from_environment(name: &str, default: &str) -> String {
    std::env::var(format!("XKB_DEFAULT_{name}")).unwrap_or_else(|_| default.into())
}

fn events(strokes: &[Stroke]) -> Vec<(u16, bool)> {
    let mut events = Vec::new();
    for stroke in strokes {
        let held: Vec<u16> = stroke.modifiers().collect();
        events.extend(held.iter().map(|key| (*key, true)));
        events.extend([(stroke.key, true), (stroke.key, false)]);
        events.extend(held.iter().rev().map(|key| (*key, false)));
    }
    events
}

fn create() -> io::Result<VirtualDevice> {
    // Up to 248. The next numbers are buttons of mice and gamepads.
    let keys: AttributeSet<KeyCode> = (1..=248).map(KeyCode::new).collect();
    VirtualDevice::builder()?
        .name("usrdeck keyboard")
        .with_keys(&keys)?
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers_go_down_first_and_up_last() {
        let stroke = Stroke {
            key: 16,
            shift: true,
            alt_gr: true,
        };
        let expected = [
            (42, true),
            (100, true),
            (16, true),
            (16, false),
            (100, false),
            (42, false),
        ];
        assert_eq!(events(&[stroke]), expected);
    }

    /// Needs a desktop session. It presses a key that has no meaning in any layout.
    #[test]
    #[ignore = "needs a desktop session"]
    fn the_device_and_the_layout_of_this_computer() {
        let (outbox, inbox) = channel();
        let mut hands = Hands::new(Out::new("test", outbox));
        hands.emit(&[(240, true), (240, false)]).unwrap();
        println!("{}", hands.layout().unwrap().name);
        assert_eq!(inbox.try_iter().count(), 0);
    }
}
