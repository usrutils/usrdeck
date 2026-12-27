// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

mod check;
mod cli;
mod daemon;
mod drawings;
mod layout;
mod mailbox;
mod parts;
mod server;
mod state;
mod store;
#[cfg(test)]
mod testing;
mod worker;

use std::fs::{File, TryLockError};
use std::path::Path;
use std::process::ExitCode;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use usrdeck_core::model::DeckInfo;
use usrdeck_core::paths;
use usrdeck_device::{Event as DeckEvent, Screen, Simulated, Usb};

use cli::Command;
use daemon::{Daemon, Event};
use mailbox::Mailbox;

/// Finding a deck takes a few milliseconds. Plugins want to know it when they start.
const FIRST_LOOK: Duration = Duration::from_secs(2);

fn main() -> ExitCode {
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
            println!("usrdeckd {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Command::CheckDeck { simulate: true } => {
            check::run(Simulated::default(), &mut parts::Pixels::new())
        }
        Command::CheckDeck { simulate: false } => {
            check::run(Usb::default(), &mut parts::Pixels::new())
        }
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

fn run(simulate: bool) -> Result<(), String> {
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
    let screen = if simulate {
        Screen::start(Simulated::default(), report)
    } else {
        Screen::start(Usb::default(), report)
    };
    let (early, deck) = first_look(&events);

    let mail = sender.clone();
    let (mailbox, outbox) = Mailbox::start(move || {
        let _ = mail.send(Event::Mail);
    })
    .map_err(|error| error.to_string())?;

    let paths = daemon::Paths {
        profiles: paths::config().join("profiles"),
        state: paths::state().join("daemon.json"),
    };
    let plugins = parts::Plugins::start(outbox.clone(), deck);
    let mut daemon = Daemon::new(
        paths,
        sender.clone(),
        mailbox,
        screen,
        Box::new(parts::Pixels::new()),
        Box::new(plugins),
    )?;
    daemon.add_providers(parts::builtin(outbox), false);
    server::start(&socket, sender)?;
    daemon.run(early, events);
    let _ = std::fs::remove_file(socket);
    Ok(())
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

/// Everything up to the first message about the deck.
fn first_look(events: &Receiver<Event>) -> (Vec<Event>, Option<DeckInfo>) {
    let until = Instant::now() + FIRST_LOOK;
    let mut early = Vec::new();
    while let Ok(event) = events.recv_timeout(until.saturating_duration_since(Instant::now())) {
        let deck = match &event {
            Event::Deck(DeckEvent::Connected(info)) => Some(Some(info.clone())),
            Event::Deck(DeckEvent::Disconnected(_)) => Some(None),
            _ => None,
        };
        early.push(event);
        if let Some(deck) = deck {
            return (early, deck);
        }
    }
    (early, None)
}
