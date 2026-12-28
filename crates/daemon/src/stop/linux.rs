// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::thread;

use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::iterator::Signals;

/// Calls back on another thread.
pub fn watch(stop: impl Fn() + Send + Sync + 'static) -> Result<(), String> {
    on(&[SIGTERM, SIGINT, SIGHUP], stop)
}

/// The same for the process of a plugin. The end of usrdeckd arrives as a signal too.
pub fn watch_plugin(stop: impl Fn() + Send + Sync + 'static) -> Result<(), String> {
    on(&[SIGTERM, SIGINT], stop)
}

fn on(signals: &[i32], stop: impl Fn() + Send + 'static) -> Result<(), String> {
    let words = |error: std::io::Error| format!("cannot watch for signals: {error}");
    let mut signals = Signals::new(signals).map_err(words)?;
    thread::Builder::new()
        .name("signals".into())
        .spawn(move || signals.forever().for_each(|_| stop()))
        .map_err(words)?;
    Ok(())
}
