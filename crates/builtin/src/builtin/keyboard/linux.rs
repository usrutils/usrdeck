// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A virtual keyboard through `/dev/uinput`. It works the same on Wayland and X11 and asks
//! nothing while it is used, but the user has to be allowed to open that file.

use std::io;
use std::time::{Duration, Instant};

use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, EventType, InputEvent, KeyCode};
use zbus::zvariant::OwnedVariant;

use crate::builtin::layout::{Layout, Stroke};

/// The desktop needs a moment before it listens to a new keyboard.
const SETTLE: Duration = Duration::from_millis(400);
/// Some programs lose keys that come faster.
const BETWEEN: Duration = Duration::from_millis(4);

struct Device {
    keys: VirtualDevice,
    ready: Instant,
}

#[derive(Default)]
pub struct Keys {
    device: Option<Device>,
    bus: Option<zbus::Connection>,
    layout: Option<((String, String), Layout)>,
}

impl Keys {
    pub fn open(&mut self) -> Result<(), String> {
        self.device().map(|_| ())
    }

    /// Without the device the desktop releases all of its keys.
    pub fn close(&mut self, _held: Vec<u16>) {
        self.device = None;
        self.bus = None;
    }

    pub fn text(&mut self, text: &str) -> Result<(), String> {
        let strokes = self.layout()?.text(text)?;
        self.emit(&events(&strokes))
    }

    pub fn emit(&mut self, keys: &[(u16, bool)]) -> Result<(), String> {
        let device = self.device()?;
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

    fn device(&mut self) -> Result<&mut Device, String> {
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
    pub fn layout(&mut self) -> Result<&Layout, String> {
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

fn create() -> io::Result<VirtualDevice> {
    // Up to 248. The next numbers are buttons of mice and gamepads.
    let keys: AttributeSet<KeyCode> = (1..=248).map(KeyCode::new).collect();
    VirtualDevice::builder()?
        .name("usrdeck keyboard")
        .with_keys(&keys)?
        .build()
}

/// The keys that go down and up for them.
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
        let mut keys = Keys::default();
        keys.emit(&[(240, true), (240, false)]).unwrap();
        println!("{}", keys.layout().unwrap().name);
    }
}
