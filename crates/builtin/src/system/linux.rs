// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::mem::MaybeUninit;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rustix::fs::inotify;
use rustix::time::{ClockId, clock_gettime};

use crate::worker::spawn;

pub fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// The time that the computer runs. It also counts sleep, and nobody can set it.
pub fn since_start() -> Duration {
    let boot = clock_gettime(ClockId::Boottime);
    Duration::new(boot.tv_sec as u64, boot.tv_nsec as u32)
}

/// Changes with the time zone.
pub fn zone_mark() -> Option<PathBuf> {
    std::fs::read_link("/etc/localtime").ok()
}

/// Tells when a file in the folder was written or went away, until `changed` returns false.
pub fn watch(folder: &Path, changed: impl Fn() -> bool + Send + 'static) {
    let Ok(watch) = inotify::init(inotify::CreateFlags::CLOEXEC) else {
        return;
    };
    let events = inotify::WatchFlags::CLOSE_WRITE
        | inotify::WatchFlags::MOVED_TO
        | inotify::WatchFlags::DELETE;
    if inotify::add_watch(&watch, folder, events).is_err() {
        return;
    }
    spawn("profiles", move || {
        let mut buffer = [MaybeUninit::uninit(); 4096];
        while rustix::io::read(&watch, &mut buffer).is_ok() {
            if !changed() {
                return;
            }
        }
    });
}
