// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The plugins that come with usrdeck. They are a part of this program, which starts itself once
//! more for each of them, so one that hangs or crashes does not touch the daemon.

use std::io::{BufRead, Write, stdin, stdout};
use std::process::exit;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Duration;

use signal_hook::consts::{SIGINT, SIGTERM};
use usrdeck_builtin::Bundled;
use usrdeck_core::api::Api;
use usrdeck_core::paths;
use usrdeck_core::provider::{FromProvider, ToProvider};
use usrdeck_core::version::version;
use usrdeck_plugins::Own;

pub const OPTION: &str = "--plugin";
/// The host waits a bit longer for the end.
const PATIENCE: Duration = Duration::from_secs(2);

struct Role {
    own: Bundled,
    description: &'static str,
    icon: &'static str,
}

/// In the order of the lists.
fn all() -> Vec<Role> {
    let [spotify, openxlr] = usrdeck_builtin::BUNDLED;
    vec![
        Role {
            own: spotify,
            description: "Controls Spotify and other players, and shows what plays",
            icon: include_str!("../assets/plugins/spotify.svg"),
        },
        Role {
            own: openxlr,
            description: "Levels, mutes and routes of OpenXLR",
            icon: include_str!("../assets/plugins/openxlr.svg"),
        },
        Role {
            own: Bundled {
                id: usrdeck_discord::NAME,
                name: "Discord",
                apis: usrdeck_discord::APIS,
                start: usrdeck_discord::start,
            },
            description: "Mute, deafen, voice channels and the volume of people in a call",
            icon: include_str!("../assets/plugins/discord.svg"),
        },
        Role {
            own: Bundled {
                id: usrdeck_weather::NAME,
                name: "Weather",
                apis: usrdeck_weather::APIS,
                start: usrdeck_weather::start,
            },
            description: "The weather now, in the next hours and on the next days, from \
                          Open-Meteo.com",
            icon: include_str!("../../weather/assets/icon.svg"),
        },
    ]
}

/// For the plugin host.
pub fn owns() -> Vec<Own> {
    let describe = |(name, note): &(&str, &str)| Api {
        name: (*name).into(),
        note: (*note).into(),
    };
    let own = |Role {
                   own,
                   description,
                   icon,
               }| Own {
        id: own.id.into(),
        name: own.name.into(),
        version: version(env!("CARGO_PKG_VERSION")),
        description: description.into(),
        icon: icon.into(),
        apis: own.apis.iter().map(describe).collect(),
        // Of the process that reads it. It is this program, also after its file was replaced.
        program: "/proc/self/exe".into(),
        arguments: vec![OPTION.into(), own.id.into()],
        // The key for play starts Spotify when it does not run.
        starts_programs: own.id == "spotify",
        leftovers: match own.id {
            usrdeck_weather::NAME => vec![paths::state().join("weather.json")],
            _ => Vec::new(),
        },
    };
    all().into_iter().map(own).collect()
}

/// For lists of processes, which show 15 letters, and for crash reports.
fn process(id: &str) -> String {
    format!("usrdeck-{id}")
}

enum Heard {
    Message(Box<ToProvider>),
    /// usrdeckd is gone, or wants this to end.
    End,
}

static IS_ENDING: AtomicBool = AtomicBool::new(false);

/// Is the plugin with this id until the standard input ends. It talks like every native plugin.
pub fn run(id: &str) -> Result<(), String> {
    let role = all().into_iter().find(|role| role.own.id == id);
    let role = role.ok_or_else(|| format!("no plugin called {id} comes with usrdeck"))?;
    let process: &str = process(id).leak();
    usrdeck_core::crash::catch(process, env!("CARGO_PKG_VERSION"));
    // It works without.
    let _ = std::fs::write("/proc/self/comm", process);

    let (heard, inbox) = channel();
    read(heard.clone())?;
    watch_signals(heard)?;
    let (outbox, mail) = channel();
    let writer = spawn("writer", move || write(&mail))?;
    let mut provider = (role.own.start)(outbox);
    while let Ok(Heard::Message(message)) = inbox.recv() {
        provider.handle(*message);
    }

    IS_ENDING.store(true, Ordering::Relaxed);
    // Whatever still hangs then is not worth waiting for.
    let _ = spawn("patience", || {
        thread::sleep(PATIENCE);
        exit(0);
    });
    provider.stop();
    drop(provider);
    let _ = writer.join();
    Ok(())
}

fn spawn(
    name: &str,
    work: impl FnOnce() + Send + 'static,
) -> Result<thread::JoinHandle<()>, String> {
    let thread = thread::Builder::new().name(name.into()).spawn(work);
    thread.map_err(|error| format!("cannot start a thread: {error}"))
}

fn read(heard: Sender<Heard>) -> Result<(), String> {
    spawn("reader", move || {
        for line in stdin().lock().lines().map_while(Result::ok) {
            match serde_json::from_str(&line) {
                Ok(message) => {
                    if heard.send(Heard::Message(message)).is_err() {
                        return;
                    }
                }
                // Without its text, because settings can be private.
                Err(error) => eprintln!("not a message: {:?}", error.classify()),
            }
        }
        let _ = heard.send(Heard::End);
    })
    .map(drop)
}

/// The end of usrdeckd arrives as a signal too.
fn watch_signals(heard: Sender<Heard>) -> Result<(), String> {
    let signals = signal_hook::iterator::Signals::new([SIGTERM, SIGINT]);
    let mut signals = signals.map_err(|error| format!("cannot watch for signals: {error}"))?;
    spawn("signals", move || {
        for _ in signals.forever() {
            let _ = heard.send(Heard::End);
        }
    })
    .map(drop)
}

fn write(mail: &Receiver<(String, FromProvider)>) {
    let mut out = stdout().lock();
    for (_, message) in mail {
        let Ok(mut line) = serde_json::to_vec(&message) else {
            continue;
        };
        line.push(b'\n');
        if out.write_all(&line).and_then(|()| out.flush()).is_err() {
            // Nobody reads any more. The end of the input comes in the same moment.
            return;
        }
    }
    // Nobody can send any more, but it should still run: its thread has crashed. The host starts
    // it again.
    if !IS_ENDING.load(Ordering::Relaxed) {
        exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_role_can_be_told_apart() {
        for role in all() {
            let process = process(role.own.id);
            assert!(process.len() <= 15, "{process}");
            assert!(role.icon.contains("<svg"), "{process}");
        }
    }
}
