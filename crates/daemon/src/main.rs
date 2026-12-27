// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

mod busy;
mod check;
mod cli;
mod daemon;
mod drawings;
mod glide;
mod grants;
mod layout;
mod mailbox;
mod parts;
mod server;
mod services;
mod settings;
mod slides;
mod state;
mod stats;
mod store;
#[cfg(test)]
mod testing;
mod tray;
mod worker;

use std::fs::{File, TryLockError};
use std::path::Path;
use std::process::ExitCode;
use std::sync::mpsc::{SyncSender, channel, sync_channel};
use std::thread;

use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use usrdeck_builtin::Bundled;
use usrdeck_core::paths;
use usrdeck_core::version::version;
use usrdeck_device::{Decks, Event as DeckEvent, Simulated, Usb};

use cli::Command;
use daemon::{Daemon, Event};
use mailbox::Mailbox;
use tray::Tray;

fn main() -> ExitCode {
    usrdeck_core::crash::catch("usrdeckd", env!("CARGO_PKG_VERSION"));
    let command = cli::parse(std::env::args_os().skip(1)).unwrap_or_else(|problem| {
        eprintln!("usrdeckd: {problem}. Try usrdeckd --help");
        std::process::exit(2);
    });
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
    let (sender, events) = channel();
    let decks = start_decks(simulate, move |event| {
        let _ = sender.send(event);
    })?;
    let result = check::run(&events, &mut parts::Pixels::new());
    drop(decks);
    result
}

fn run(simulate: Option<String>) -> Result<(), String> {
    let socket = paths::socket();
    if let Some(folder) = socket.parent() {
        server::private_folder(folder)?;
    }
    // Held until the end. It is gone when the program is, also after a crash.
    let _lock = lock(&socket.with_extension("lock"))?;

    // Bounded, so that programs on the socket have to wait when the daemon is busy.
    let (sender, events) = sync_channel(256);
    watch_signals(sender.clone())?;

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
    let plugins = parts::Plugins::start(outbox.clone());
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
    // After `Daemon::new`, which creates the folder of the profiles. An action watches it.
    let system = usrdeck_builtin::start_system(outbox.clone());
    daemon.add_providers(vec![system], false);
    let kept = paths::config().join("plugins.json");
    daemon.add_bundled(bundled(), outbox, kept);
    server::start(&socket, sender)?;
    daemon.run(events);
    let _ = std::fs::remove_file(socket);
    Ok(())
}

/// The plugins that come with usrdeck, in the order of the lists.
fn bundled() -> Vec<Bundled> {
    let builtin = usrdeck_builtin::BUNDLED.iter().map(|one| Bundled {
        id: one.id,
        name: one.name,
        apis: one.apis,
        start: one.start,
    });
    let discord = Bundled {
        id: usrdeck_discord::NAME,
        name: "Discord",
        apis: usrdeck_discord::APIS,
        start: usrdeck_discord::start,
    };
    builtin.chain([discord]).collect()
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

fn watch_signals(events: SyncSender<Event>) -> Result<(), String> {
    let words = |error: std::io::Error| format!("cannot watch for signals: {error}");
    let mut signals =
        signal_hook::iterator::Signals::new([SIGTERM, SIGINT, SIGHUP]).map_err(words)?;
    thread::Builder::new()
        .name("signals".into())
        .spawn(move || {
            for _ in signals.forever() {
                let _ = events.send(Event::Stop);
            }
        })
        .map_err(words)?;
    Ok(())
}
