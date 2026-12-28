// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, HANDLE, HWND, LPARAM, WAIT_OBJECT_0,
};
use windows::Win32::Storage::EnhancedStorage::{PKEY_AppUserModel_ID, PKEY_Link_TargetParsingPath};
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindCloseChangeNotification,
    FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows::Win32::Storage::Packaging::Appx::{GetApplicationUserModelId, GetPackageFullName};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::Threading::{
    CreateEventW, INFINITE, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW, SetEvent, WaitForSingleObject,
};
use windows::Win32::System::Time::{DYNAMIC_TIME_ZONE_INFORMATION, GetDynamicTimeZoneInformation};
use windows::Win32::System::WindowsProgramming::QueryInterruptTimePrecise;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{IShellItem2, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId};
use windows::core::{BOOL, HSTRING, PWSTR};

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

/// The id of an app from the store, such as `Microsoft.Paint_8wekyb3d8bbwe!App`, by the number of
/// its process.
pub fn app_id(process: u32) -> Option<String> {
    let mut id = [0u16; 512];
    let mut size = id.len() as u32;
    // SAFETY: only questions, and the process is closed again.
    let found = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        // Most programs are not from the store, and this question is the cheaper one.
        let mut length = 0;
        let found = match GetPackageFullName(process, &mut length, None) {
            ERROR_INSUFFICIENT_BUFFER => {
                let place = Some(PWSTR(id.as_mut_ptr()));
                GetApplicationUserModelId(process, &mut size, place)
            }
            other => other,
        };
        let _ = CloseHandle(process);
        found
    };
    if found != ERROR_SUCCESS {
        return None;
    }
    let end = id.iter().position(|unit| *unit == 0)?;
    Some(String::from_utf16_lossy(&id[..end]))
}

/// What the Start menu knows about an app.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct App {
    /// In the language of the user.
    pub title: Option<String>,
    /// The program that its shortcut starts, in small letters. Apps from the store have none.
    pub file: Option<String>,
}

/// By the id of the app, which programs from elsewhere can have too, such as `MSEdge`. The shell
/// is asked only once for each.
pub fn app(id: &str) -> App {
    static KNOWN: Mutex<BTreeMap<String, App>> = Mutex::new(BTreeMap::new());
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(app) = known.get(id) {
        return app.clone();
    }
    // Ids are made up by programs, and there is no need to keep all of them.
    if known.len() >= 200 {
        known.clear();
    }
    let app = ask_shell(id);
    known.insert(id.into(), app.clone());
    app
}

pub fn app_title(id: &str) -> Option<String> {
    app(id).title
}

/// The shell wants a thread that is set up for it, and here most of them are not.
fn on_shell_thread<T: Send + 'static>(ask: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let answer = thread::spawn(|| {
        // SAFETY: both calls are on the same thread, and nothing from the shell is left then.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
            let answer = ask();
            CoUninitialize();
            Some(answer)
        }
    });
    answer.join().ok()?
}

fn ask_shell(id: &str) -> App {
    // Anything else would be a place in a folder.
    if id.is_empty() || id.contains(['\\', '/']) {
        return App::default();
    }
    let place = HSTRING::from(format!(r"shell:AppsFolder\{id}"));
    let ask = move || {
        // SAFETY: COM runs on this thread, and the texts are only used once.
        unsafe {
            let item = SHCreateItemFromParsingName::<_, _, IShellItem2>(&place, None).ok()?;
            let title = item.GetDisplayName(SIGDN_NORMALDISPLAY).ok();
            let file = item.GetString(&PKEY_Link_TargetParsingPath).ok();
            Some(App {
                title: title.and_then(|text| take(text)),
                file: file
                    .and_then(|text| take(text))
                    .map(|file| file.to_lowercase()),
            })
        }
    };
    on_shell_thread(ask).flatten().unwrap_or_default()
}

/// None for a text without anything in it.
///
/// # Safety
/// The text has to be from the shell and nobody else may use it.
unsafe fn take(text: PWSTR) -> Option<String> {
    // SAFETY: the caller made sure of it.
    let copy = unsafe {
        let copy = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0.cast()));
        copy
    };
    Some(copy).filter(|copy| !copy.trim().is_empty())
}

/// The file of a process, with its folder.
pub fn file_of(process: u32) -> Option<String> {
    let mut path = [0u16; 1024];
    let mut size = path.len() as u32;
    // SAFETY: only questions, and the process is closed again.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let place = PWSTR(path.as_mut_ptr());
        let found = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, place, &mut size);
        let _ = CloseHandle(process);
        found.ok()?;
    }
    Some(String::from_utf16_lossy(&path[..size as usize]))
}

/// The program that has a window with this id, in small letters. Programs without a shortcut, or
/// with an id for each profile, tell it only there.
pub fn file_of_window(id: &str) -> Option<String> {
    struct Search {
        id: String,
        process: Option<u32>,
    }
    /// Goes on until a window has the id.
    unsafe extern "system" fn look(window: HWND, search: LPARAM) -> BOOL {
        // SAFETY: it is the one from below, which waits for the end. The text is used once.
        unsafe {
            let search = &mut *(search.0 as *mut Search);
            let store = SHGetPropertyStoreForWindow::<IPropertyStore>(window);
            let value = store.and_then(|store| store.GetValue(&PKEY_AppUserModel_ID));
            let own = value
                .and_then(|value| PropVariantToStringAlloc(&value))
                .ok();
            let own = own.and_then(|text| take(text));
            if own.is_some_and(|own| own.eq_ignore_ascii_case(&search.id)) {
                let mut process = 0;
                GetWindowThreadProcessId(window, Some(&mut process));
                search.process = Some(process);
            }
            search.process.is_none().into()
        }
    }
    if id.is_empty() {
        return None;
    }
    let mut search = Search {
        id: id.into(),
        process: None,
    };
    let ask = move || {
        // SAFETY: the search lives until all windows were looked at. The end before the last one
        // counts as an error.
        let _ = unsafe { EnumWindows(Some(look), LPARAM(&raw mut search as isize)) };
        search.process
    };
    let process = on_shell_thread(ask).flatten()?;
    file_of(process).map(|file| file.to_lowercase())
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
    fn only_apps_have_a_title() {
        assert_eq!(app_id(std::process::id()), None);
        assert_eq!(app_id(0), None);
        for _ in 0..2 {
            assert_eq!(app_title("No.Such_app!App"), None);
        }
        assert_eq!(app_title(r"..\..\x"), None);
        assert_eq!(app_title(""), None);
    }

    /// Only reads. Prints the names of what runs, for somebody to look at.
    #[test]
    #[ignore = "needs apps from the store"]
    fn titles_of_this_computer() {
        for process in (4..50_000).step_by(4) {
            if let Some(id) = app_id(process) {
                println!("{id}: {:?}", app_title(&id));
            }
        }
        for id in [
            "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic",
            "MSEdge",
        ] {
            println!("{id}: {:?}, window of {:?}", app(id), file_of_window(id));
        }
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
