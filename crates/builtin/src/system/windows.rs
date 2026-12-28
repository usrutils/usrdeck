// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindCloseChangeNotification,
    FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject};
use windows::Win32::System::Time::{DYNAMIC_TIME_ZONE_INFORMATION, GetDynamicTimeZoneInformation};
use windows::Win32::System::WindowsProgramming::QueryInterruptTimePrecise;
use windows::core::HSTRING;

use crate::worker::spawn;

/// Most of what Windows offers needs this on every thread, as long as it is used there.
pub struct Com {
    is_ready: bool,
    stays: PhantomData<*const ()>,
}

impl Com {
    pub fn new() -> Self {
        // SAFETY: `drop` is on the same thread, because this has a mark that it cannot be sent.
        let is_ready = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        Self {
            is_ready,
            stays: PhantomData,
        }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.is_ready {
            // SAFETY: once for each time that it was made ready.
            unsafe { CoUninitialize() };
        }
    }
}

/// Wakes a thread that waits in Windows for this and something else.
pub struct Signal(pub HANDLE);

// SAFETY: every thread may use it, and it is closed when nobody has it any more.
unsafe impl Send for Signal {}
// SAFETY: as above.
unsafe impl Sync for Signal {}

impl Signal {
    pub fn new() -> windows::core::Result<Self> {
        // SAFETY: it has no name and no special rights.
        Ok(Self(unsafe { CreateEventW(None, false, false, None) }?))
    }

    /// The next wait ends at once, or the one that is on.
    pub fn set(&self) {
        // SAFETY: it is open.
        let _ = unsafe { SetEvent(self.0) };
    }
}

impl Drop for Signal {
    fn drop(&mut self) {
        // SAFETY: nobody else has it.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub fn home() -> Option<PathBuf> {
    std::env::home_dir()
}

/// The time that the computer runs. It also counts sleep, and nobody can set it.
pub fn since_start() -> Duration {
    // SAFETY: only a question.
    let ticks = unsafe { QueryInterruptTimePrecise() };
    // Each has 100 nanoseconds.
    Duration::from_micros(ticks / 10)
}

/// Changes with the time zone.
pub fn zone_mark() -> Option<PathBuf> {
    let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
    // SAFETY: the place for the answer is valid during the call.
    unsafe { GetDynamicTimeZoneInformation(&mut zone) };
    let name = zone.TimeZoneKeyName;
    let end = name
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(name.len());
    Some(String::from_utf16_lossy(&name[..end]).into())
}

/// Tells when a file in the folder was written or went away, until `changed` returns false.
pub fn watch(folder: &Path, changed: impl Fn() -> bool + Send + 'static) {
    let folder = HSTRING::from(folder);
    spawn("profiles", move || {
        let what = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE;
        // SAFETY: the handle stays here, and is closed at the end.
        unsafe {
            let Ok(news) = FindFirstChangeNotificationW(&folder, false, what) else {
                return;
            };
            while WaitForSingleObject(news, INFINITE) == WAIT_OBJECT_0
                && changed()
                && FindNextChangeNotification(news).is_ok()
            {}
            let _ = FindCloseChangeNotification(news);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn the_time_runs_on() {
        let start = since_start();
        std::thread::sleep(Duration::from_millis(30));
        let passed = since_start() - start;
        assert!((25..500).contains(&passed.as_millis()), "{passed:?}");
    }

    #[test]
    fn new_files_are_noticed() {
        let folder = std::env::temp_dir().join(format!("usrdeck-watch-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (sender, news) = channel();
        watch(&folder, move || sender.send(()).is_ok());
        std::thread::sleep(Duration::from_millis(300));
        assert!(news.try_recv().is_err());
        std::fs::write(folder.join("one"), "1").unwrap();
        news.recv_timeout(Duration::from_secs(10)).unwrap();
        drop(news);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
