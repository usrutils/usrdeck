// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Desktops with `wlr-foreign-toplevel-management`, such as Sway and Hyprland.

use std::collections::HashMap;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;

use wayland_client::backend::ObjectId;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, event_created_child};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_handle_v1::{
    self as window, ZwlrForeignToplevelHandleV1 as Window,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_manager_v1::{
    self as manager, ZwlrForeignToplevelManagerV1 as Manager,
};

use super::{End, Tell, names_of, wait};

/// `activated` in the protocol.
const IN_FRONT: u32 = 2;

#[derive(Default)]
struct One {
    app: String,
    is_in_front: bool,
}

#[derive(Default)]
struct Windows {
    all: HashMap<ObjectId, One>,
    is_over: bool,
}

impl Windows {
    fn front(&self) -> Option<&str> {
        let mut all = self.all.values();
        all.find(|one| one.is_in_front).map(|one| one.app.as_str())
    }
}

/// The protocol has the states as numbers of 32 bits in the order of the computer.
fn is_in_front(states: &[u8]) -> bool {
    states.as_chunks().0.contains(&IN_FRONT.to_ne_bytes())
}

pub fn look(stopped: &UnixStream, tell: Tell) -> End {
    follow(stopped, tell).unwrap_or(End::Lost)
}

/// None: the connection is gone, or the desktop does not have it.
fn follow(stopped: &UnixStream, tell: Tell) -> Option<End> {
    let bus = Connection::connect_to_env().ok()?;
    let (globals, mut queue) = registry_queue_init::<Windows>(&bus).ok()?;
    let _manager: Manager = globals.bind(&queue.handle(), 1..=3, ()).ok()?;
    let mut windows = Windows::default();
    queue.roundtrip(&mut windows).ok()?;
    queue.roundtrip(&mut windows).ok()?;
    let mut told: Option<Option<String>> = None;
    while !windows.is_over {
        let front = windows.front().map(str::to_owned);
        if told.as_ref() != Some(&front) {
            if !tell(Ok(names_of(front.as_deref().unwrap_or_default()))) {
                return Some(End::Stopped);
            }
            told = Some(front);
        }
        queue.flush().ok()?;
        if let Some(guard) = queue.prepare_read() {
            if wait(Some(bus.as_fd()), stopped, None).is_none() {
                return Some(End::Stopped);
            }
            match guard.read() {
                Ok(_) => {}
                Err(wayland_client::backend::WaylandError::Io(error))
                    if error.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(_) => return None,
            }
        }
        queue.dispatch_pending(&mut windows).ok()?;
    }
    None
}

impl Dispatch<WlRegistry, GlobalListContents> for Windows {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<Manager, ()> for Windows {
    fn event(
        windows: &mut Self,
        _: &Manager,
        event: manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            manager::Event::Toplevel { toplevel } => {
                windows.all.insert(toplevel.id(), One::default());
            }
            manager::Event::Finished => windows.is_over = true,
            _ => {}
        }
    }

    event_created_child!(Windows, Manager, [
        manager::EVT_TOPLEVEL_OPCODE => (Window, ()),
    ]);
}

impl Dispatch<Window, ()> for Windows {
    fn event(
        windows: &mut Self,
        proxy: &Window,
        event: window::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let one = windows.all.entry(proxy.id()).or_default();
        match event {
            window::Event::AppId { app_id } => one.app = app_id,
            window::Event::State { state } => one.is_in_front = is_in_front(&state),
            window::Event::Closed => {
                windows.all.remove(&proxy.id());
                proxy.destroy();
            }
            // The title comes as well, and goes nowhere.
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_are_numbers() {
        let states = |numbers: &[u32]| -> Vec<u8> {
            numbers
                .iter()
                .flat_map(|number| number.to_ne_bytes())
                .collect()
        };
        assert!(is_in_front(&states(&[0, 2])));
        assert!(!is_in_front(&states(&[0, 1, 3])) && !is_in_front(&[]));
    }
}
