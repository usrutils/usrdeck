// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::sync::OnceLock;
use std::thread;
use std::time::Duration;

use usrdeck_core::process::windows::leave_console;
use windows_sys::Win32::System::Console::{
    CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT, SetConsoleCtrlHandler,
};

use crate::shell;

type Stop = Box<dyn Fn() + Send + Sync>;

static STOP: OnceLock<Stop> = OnceLock::new();

/// Calls back on another thread. Only once in a program.
pub fn watch(stop: impl Fn() + Send + Sync + 'static) -> Result<(), String> {
    if STOP.set(Box::new(stop)).is_err() {
        return Err("somebody watches for the end already".into());
    }
    // The terminal shows its prompt again right after the start, so Ctrl+C there is not for us any
    // more. With a console of our own, or one that somebody gave us, it is.
    leave_console();
    // SAFETY: the function is there for the whole program. Without a console nobody calls it.
    unsafe { SetConsoleCtrlHandler(Some(on_console), 1) };
    if let Err(error) = shell::start(call) {
        // It still runs, but has no icon, and Windows ends it without asking.
        eprintln!("usrdeckd: cannot make a window: {error}");
    }
    Ok(())
}

/// Nothing to do: the end of its input tells a plugin, and its job ends it otherwise.
pub fn watch_plugin(_: impl Fn() + Send + Sync + 'static) -> Result<(), String> {
    Ok(())
}

fn call() {
    if let Some(stop) = STOP.get() {
        stop();
    }
}

unsafe extern "system" fn on_console(what: u32) -> i32 {
    call();
    if matches!(
        what,
        CTRL_CLOSE_EVENT | CTRL_LOGOFF_EVENT | CTRL_SHUTDOWN_EVENT
    ) {
        // Windows ends the program as soon as this returns.
        thread::sleep(Duration::from_secs(5));
    }
    1
}
