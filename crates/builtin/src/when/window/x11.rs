// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Desktops on X11, from `_NET_ACTIVE_WINDOW` and the class of that window.

use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    AtomEnum, ChangeWindowAttributesAux, ConnectionExt, EventMask, Window,
};
use x11rb::rust_connection::RustConnection;

use super::{End, Tell, names_of, wait};

/// Of a class, in 4 bytes each.
const LONGEST: u32 = 256;

pub fn look(stopped: &UnixStream, tell: Tell) -> End {
    follow(stopped, tell).unwrap_or(End::Lost)
}

/// None: the connection is gone, or the window manager does not tell.
fn follow(stopped: &UnixStream, tell: Tell) -> Option<End> {
    let (bus, screen) = RustConnection::connect(None).ok()?;
    let root = bus.setup().roots.get(screen)?.root;
    let mut atoms = [&b"_NET_ACTIVE_WINDOW"[..], b"_NET_SUPPORTING_WM_CHECK"]
        .map(|name| Some(bus.intern_atom(false, name).ok()?.reply().ok()?.atom));
    let (active, manager) = (atoms[0].take()?, atoms[1].take()?);
    // Only our own connection hears of the changes then.
    let changes = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
    bus.change_window_attributes(root, &changes)
        .ok()?
        .check()
        .ok()?;
    let window_in = |atom| -> Option<Window> {
        let reply = bus.get_property(false, root, atom, AtomEnum::WINDOW, 0, 1);
        reply.ok()?.reply().ok()?.value32()?.next()
    };
    window_in(manager)?;
    loop {
        let window = window_in(active).filter(|window| *window != 0);
        let names = window.map_or_else(Vec::new, |window| names_in(&class_of(&bus, window)));
        if !tell(Ok(names)) {
            return Some(End::Stopped);
        }
        loop {
            bus.flush().ok()?;
            match bus.poll_for_event().ok()? {
                Some(Event::PropertyNotify(event)) if event.atom == active => break,
                Some(_) => {}
                None => {
                    if wait(Some(bus.stream().as_fd()), stopped, None).is_none() {
                        return Some(End::Stopped);
                    }
                }
            }
        }
    }
}

/// Empty when the window is gone already.
fn class_of(bus: &RustConnection, window: Window) -> Vec<u8> {
    let (kind, text) = (AtomEnum::WM_CLASS, AtomEnum::STRING);
    let reply = bus.get_property(false, window, kind, text, 0, LONGEST);
    let reply = reply.ok().and_then(|reply| reply.reply().ok());
    reply.map(|reply| reply.value).unwrap_or_default()
}

/// The property has two names, each with a zero at the end.
fn names_in(class: &[u8]) -> Vec<String> {
    let names = class.split(|byte| *byte == 0);
    names
        .flat_map(|name| names_of(&String::from_utf8_lossy(name)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_class_has_two_names() {
        assert_eq!(
            names_in(b"some-window\0Some Program\0"),
            ["some-window", "some program"]
        );
        assert!(names_in(b"").is_empty());
    }
}
