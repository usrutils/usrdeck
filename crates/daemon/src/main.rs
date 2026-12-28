// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

// Without a window for a console, which would come up at every start.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod busy;
mod check;
mod cli;
mod daemon;
mod drawings;
mod glide;
mod grants;
mod layout;
mod mailbox;
mod marks;
mod notices;
mod parts;
mod role;
mod schedule;
mod server;
mod services;
mod settings;
#[cfg(windows)]
mod shell;
mod slides;
mod state;
mod stats;
mod stop;
mod store;
#[cfg(test)]
mod testing;
mod tray;
mod worker;

use std::fs::{File, TryLockError};
use std::path::Path;
use std::process::ExitCode;
use std::sync::mpsc::{channel, sync_channel};

use usrdeck_catalog::Shop;
use usrdeck_core::version::version;
use usrdeck_core::{file, local, paths};
use usrdeck_device::{Decks, Event as DeckEvent, Simulated, Usb};

use cli::Command;
use daemon::{Daemon, Event};
use mailbox::Mailbox;
use tray::Tray;

fn main() -> ExitCode {
    #[cfg(windows)]
    usrdeck_core::process::windows::use_console();
    let command = cli::parse(std::env::args_os().skip(1)).unwrap_or_else(|problem| {
        eprintln!("usrdeckd: {problem}. Try usrdeckd --help");
        std::process::exit(2);
    });
    // A plugin has a name of its own in its crash reports.
    if !matches!(command, Command::Plugin(_)) {
        usrdeck_core::crash::catch("usrdeckd", env!("CARGO_PKG_VERSION"));
    }
    let result = match command {
        Command::Help => {
            println!("{}", cli::HELP);
            Ok(())
        }
        Command::Version => {
            println!("usrdeckd {}", version(env!("CARGO_PKG_VERSION")));
            Ok(())
        }
        Command::CheckDeck { simulate } => check(simulate.as_deref()),
        Command::Run { simulate } => run(simulate),
        Command::Plugin(id) => role::run(&id),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("usrdeckd: {problem}");
            ExitCode::FAILURE
        }
    }
}

/// None: real ones.
fn start_decks(
    simulate: Option<&str>,
    report: impl Fn(DeckEvent) + Send + Sync + 'static,
) -> Result<Decks, String> {
    Ok(match simulate {
        Some(models) => Decks::start(Simulated::several(models)?, report),
        None => Decks::start(Usb::default(), report),
    })
}

fn check(simulate: Option<&str>) -> Result<(), String> {
    // On Windows both would paint on the same deck.
    let _lock = match simulate {
        Some(_) => None,
        None => Some(single()?),
    };
    let (sender, events) = channel();
    let decks = start_decks(simulate, move |event| {
        let _ = sender.send(event);
    })?;
    let result = check::run(&events, &mut parts::Pixels::new(), simulate.is_none());
    drop(decks);
    result
}

fn run(simulate: Option<String>) -> Result<(), String> {
    let socket = paths::socket();
    let _lock = single()?;

    // Bounded, so that programs on the socket have to wait when the daemon is busy.
    let (sender, events) = sync_channel(256);
    let ends = sender.clone();
    stop::watch(move || {
        let _ = ends.send(Event::Stop);
    })?;

    let report = {
        let sender = sender.clone();
        move |event| {
            let _ = sender.send(Event::Deck(event));
        }
    };
    let decks = start_decks(simulate.as_deref(), report)?;

    let mail = sender.clone();
    let (mailbox, outbox) = Mailbox::start(move || {
        let _ = mail.send(Event::Mail);
    })
    .map_err(|error| error.to_string())?;

    let paths = daemon::Paths {
        profiles: paths::config().join("profiles"),
        state: paths::state().join("daemon.json"),
        settings: paths::config().join("daemon.json"),
        stats: paths::state().join("stats"),
        grants: paths::state().join("grants.json"),
        pictures: Some(usrdeck_pictures::Store::default()),
    };
    // A test must not put a second icon into the tray of the user.
    let has_tray = simulate.is_none() || std::env::var_os("USRDECK_TRAY").is_some();
    let tray = has_tray.then(|| Box::new(Tray::start(sender.clone())) as Box<dyn daemon::Tray>);
    let kept = paths::config().join("plugins.json");
    let removed = daemon::removed_plugins(&kept);
    let plugins = parts::Plugins::start(outbox.clone(), role::owns(), removed);
    let mut daemon = Daemon::new(
        paths,
        sender.clone(),
        mailbox,
        decks,
        Box::new(parts::Pixels::new()),
        Box::new(plugins),
        tray,
    )?;
    let answers = sender.clone();
    daemon.set_services(Box::new(services::System::start(move |answer| {
        let _ = answers.send(Event::Answer(answer));
    })));
    daemon.set_notices(Box::new(notices::listen));
    // After `Daemon::new`, which creates the folder of the profiles. An action watches it.
    let system = usrdeck_builtin::start_system(outbox.clone());
    let conditions = usrdeck_builtin::start_conditions(outbox.clone());
    let soundboard = usrdeck_builtin::start_soundboard(outbox);
    daemon.add_providers(vec![system, soundboard, conditions], false);
    daemon.keep_options(kept);
    daemon.open_shop(Shop::open(usrdeck_catalog::Paths {
        settings: paths::config().join("plugin-browser.json"),
        origins: paths::state().join("plugin-origins.json"),
        data: paths::data(),
        list: paths::state().join("plugin-list.json"),
    }));
    server::start(&socket, sender)?;
    daemon.run(events);
    local::remove(&socket);
    Ok(())
}

/// To be held until the end. It is gone when the program is, also after a crash.
fn single() -> Result<File, String> {
    let folder = paths::run();
    file::private_folder(&folder)
        .map_err(|error| format!("cannot use {}: {error}", folder.display()))?;
    lock(&folder.join("usrdeckd.lock"))
}

fn lock(path: &Path) -> Result<File, String> {
    let words = |error: std::io::Error| format!("cannot open {}: {error}", path.display());
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(words)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err("usrdeckd is already running".into()),
        Err(TryLockError::Error(error)) => Err(words(error)),
    }
}
