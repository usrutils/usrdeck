// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Tells when a HID device appears. It sleeps until the kernel reports something.

use std::io;
use std::mem::MaybeUninit;
use std::thread;
use std::time::Duration;

use rustix::fs::inotify;

/// The system needs a moment to set the permissions of a new device.
const SETTLE: Duration = Duration::from_millis(200);

pub fn watch(changed: Box<dyn Fn() + Send>) -> io::Result<()> {
    let watcher = inotify::init(inotify::CreateFlags::CLOEXEC)?;
    let events = inotify::WatchFlags::CREATE | inotify::WatchFlags::ATTRIB;
    inotify::add_watch(&watcher, "/dev", events)?;
    thread::Builder::new()
        .name("hotplug".into())
        .spawn(move || {
            let mut buffer = [MaybeUninit::uninit(); 4096];
            let mut reader = inotify::Reader::new(&watcher, &mut buffer);
            loop {
                match reader.next() {
                    Ok(event) => {
                        let name = event.file_name().map(|name| name.to_bytes().to_vec());
                        if name.is_some_and(|name| name.starts_with(b"hidraw")) {
                            thread::sleep(SETTLE);
                            changed();
                        }
                    }
                    Err(rustix::io::Errno::INTR) => {}
                    Err(error) => {
                        eprintln!("usrdeck: cannot watch for new decks any more: {error}");
                        return;
                    }
                }
            }
        })?;
    Ok(())
}
