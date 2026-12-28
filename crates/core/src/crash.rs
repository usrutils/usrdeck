// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A file for every crash, and facts for problem reports. Nothing is sent anywhere.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod native;
#[cfg(windows)]
mod windows;

use std::backtrace::Backtrace;
use std::collections::HashSet;
use std::fmt::Display;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError, RwLock};
use std::{fs, panic, process, thread};

use jiff::ZonedDateTime;
use jiff::fmt::strtime;

use crate::{file, paths, version};

#[cfg(target_os = "linux")]
use linux as system;
#[cfg(windows)]
use windows as system;

/// Older reports are deleted.
const KEPT: usize = 20;

pub type Facts = Vec<(&'static str, String)>;

static PROGRAM: OnceLock<Facts> = OnceLock::new();
/// What a program added about itself.
static DETAILS: RwLock<String> = RwLock::new(String::new());
/// Places that have a report. An action that is started again crashes at the same one.
static SEEN: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// Every panic writes a report, and is still printed as usual. On Windows, so does a crash outside
/// of Rust, such as one in WebView2. Call it first in `main`, with `CARGO_PKG_VERSION`.
pub fn catch(name: &'static str, version: &str) {
    let mut all = vec![(name, version::version(version))];
    all.extend(system::facts());
    if PROGRAM.set(all).is_err() {
        return;
    }
    let folder = folder();
    #[cfg(windows)]
    native::catch(name, folder.clone());
    let usual = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        usual(info);
        let place = info.location().map(ToString::to_string);
        if place.is_some_and(|place| !is_new(place)) {
            return;
        }
        let thread = thread::current();
        let stack = Backtrace::force_capture();
        let text = report(info, thread.name(), &stack);
        match write(&folder, name, &text) {
            Ok(path) => eprintln!("{name}: wrote a crash report: {}", path.display()),
            Err(error) => eprintln!("{name}: cannot write a crash report: {error}"),
        }
    }));
}

fn report(what: &dyn Display, thread: Option<&str>, stack: &dyn Display) -> String {
    format!(
        "{what}\n\nThread: {}\nTime: {}\n{}{}\n{stack}",
        thread.unwrap_or("unnamed"),
        time("%Y-%m-%d %H:%M:%S %:z"),
        as_text(&facts()),
        // Locked while it is written: then the crash is about this, so do not wait.
        DETAILS
            .try_read()
            .map(|text| text.clone())
            .unwrap_or_default(),
    )
}

fn is_new(place: String) -> bool {
    match SEEN.try_lock() {
        Ok(mut seen) => seen.get_or_insert_default().insert(place),
        Err(_) => true,
    }
}

/// The program and the system it runs on.
pub fn facts() -> Facts {
    PROGRAM.get().cloned().unwrap_or_else(system::facts)
}

pub fn as_text(facts: &[(&'static str, String)]) -> String {
    let line = |(name, value): &(&str, String)| format!("{name}: {value}\n");
    facts.iter().map(line).collect()
}

/// Keeps more facts for a crash, when nobody can be asked any more. They replace the ones from
/// before. People publish reports, so nothing from a profile, no titles and no names of songs.
pub fn remember(details: &[(&'static str, String)]) {
    *DETAILS.write().unwrap_or_else(PoisonError::into_inner) = as_text(details);
}

/// The folder of the reports.
pub fn folder() -> PathBuf {
    paths::state().join("crashes")
}

/// The reports of all programs, oldest first.
pub fn reports() -> Vec<PathBuf> {
    reports_in(&folder())
}

/// The name of the program that crashed.
fn program_of(path: &Path) -> Option<&str> {
    let name = path.file_name()?.to_str()?.strip_suffix(".txt")?;
    let mut parts = name.split('_');
    let (date, _time, program) = (parts.next()?, parts.next()?, parts.next()?);
    (date.starts_with("20") && program.starts_with("usrdeck")).then_some(program)
}

fn reports_in(folder: &Path) -> Vec<PathBuf> {
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut files: Vec<_> = files
        .map(|file| file.path())
        .filter(|path| program_of(path).is_some())
        .collect();
    files.sort();
    files
}

fn time(format: &str) -> String {
    strtime::format(format, &ZonedDateTime::now()).unwrap_or_default()
}

fn write(folder: &Path, program: &str, text: &str) -> io::Result<PathBuf> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    fs::create_dir_all(folder)?;
    // Names sort by time, and two crashes in one second get different ones.
    let time = time("%Y-%m-%d_%H-%M-%S");
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    let path = folder.join(format!("{time}_{program}_{}-{count}.txt", process::id()));
    let mut file = file::create(&path, true)?;
    file.write_all(text.as_bytes())?;
    for path in reports_in(folder).iter().rev().skip(KEPT) {
        fs::remove_file(path).ok();
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use std::env;

    use super::*;

    #[test]
    fn keeps_the_newest_reports() {
        let folder = env::temp_dir().join(format!("usrdeck-crashes-{}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("notes.txt"), "mine").unwrap();
        let old = folder.join("2020-01-01_10-00-00_usrdeckd_1-0.txt");
        fs::write(&old, "old").unwrap();
        for _ in 0..KEPT {
            write(&folder, "usrdeck", "later").unwrap();
        }
        assert_eq!(reports_in(&folder).len(), KEPT);
        assert!(!old.exists() && folder.join("notes.txt").exists());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn only_our_own_files_are_reports() {
        let of = |name| program_of(Path::new(name)).map(str::to_owned);
        let good = "a/2026-12-27_10-00-00_usrdeck-web_7-0.txt";
        assert_eq!(of(good).as_deref(), Some("usrdeck-web"));
        assert_eq!(of("a/2026-12-27_notes.txt"), None);
        assert_eq!(of("a/2026-12-27_10-00-00_usrdeckd_7-0.txt~"), None);
    }
}
