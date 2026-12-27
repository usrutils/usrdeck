// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A file for every crash, and facts for problem reports. Nothing is sent anywhere.

use std::backtrace::Backtrace;
use std::collections::HashSet;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError, RwLock};
use std::{env, fs, panic, process, thread};

use jiff::ZonedDateTime;
use jiff::fmt::strtime;

use crate::{paths, version};

/// Older reports are deleted.
const KEPT: usize = 20;

pub type Facts = Vec<(&'static str, String)>;

static PROGRAM: OnceLock<Facts> = OnceLock::new();
/// What a program added about itself.
static DETAILS: RwLock<String> = RwLock::new(String::new());
/// Places that have a report. An action that is started again crashes at the same one.
static SEEN: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// Every panic writes a report, and is still printed as usual. Call it first in `main`, with
/// `CARGO_PKG_VERSION`.
pub fn catch(name: &'static str, version: &str) {
    let mut all = vec![(name, version::version(version))];
    all.extend(system());
    if PROGRAM.set(all).is_err() {
        return;
    }
    let folder = folder();
    let usual = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        usual(info);
        let place = info.location().map(ToString::to_string);
        if place.is_some_and(|place| !is_new(place)) {
            return;
        }
        let thread = thread::current();
        let text = format!(
            "{info}\n\nThread: {}\nTime: {}\n{}{}\n{}",
            thread.name().unwrap_or("unnamed"),
            time("%Y-%m-%d %H:%M:%S %:z"),
            as_text(&facts()),
            // Locked while it is written: then the crash is about this, so do not wait.
            DETAILS
                .try_read()
                .map(|text| text.clone())
                .unwrap_or_default(),
            Backtrace::force_capture(),
        );
        match write(&folder, name, &text) {
            Ok(path) => eprintln!("{name}: wrote a crash report: {}", path.display()),
            Err(error) => eprintln!("{name}: cannot write a crash report: {error}"),
        }
    }));
}

fn is_new(place: String) -> bool {
    match SEEN.try_lock() {
        Ok(mut seen) => seen.get_or_insert_default().insert(place),
        Err(_) => true,
    }
}

/// The program and the system it runs on.
pub fn facts() -> Facts {
    PROGRAM.get().cloned().unwrap_or_else(system)
}

fn system() -> Facts {
    let mut facts = Vec::new();
    let release = fs::read_to_string("/etc/os-release").unwrap_or_default();
    let name = release
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="));
    facts.push(("System", name.unwrap_or("Linux").trim_matches('"').into()));
    if let Ok(kernel) = fs::read_to_string("/proc/sys/kernel/osrelease") {
        let kernel = format!("{}, {}", kernel.trim(), env::consts::ARCH);
        facts.push(("Kernel", kernel));
    }
    let desktop: Vec<_> = ["XDG_CURRENT_DESKTOP", "XDG_SESSION_TYPE"]
        .into_iter()
        .filter_map(|name| env::var(name).ok().filter(|value| !value.is_empty()))
        .collect();
    if !desktop.is_empty() {
        facts.push(("Desktop", desktop.join(", ")));
    }
    facts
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
    let mut options = fs::File::options();
    let mut file = options
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&path)?;
    file.write_all(text.as_bytes())?;
    for path in reports_in(folder).iter().rev().skip(KEPT) {
        fs::remove_file(path).ok();
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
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
