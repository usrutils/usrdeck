// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What the shell offers for the word before the cursor. The shell starts this program for it, so
//! it can ask the daemon for the names of profiles, pages and actions.

use std::ffi::OsStr;
use std::io::{self, Write};

use clap::CommandFactory;
use clap::builder::StyledStr;
use clap_complete::env::{CompleteEnv, Shells};
use clap_complete::{ArgValueCompleter, CompletionCandidate};
use usrdeck_core::action::{ActionInfo, FieldKind};
use usrdeck_core::deck::DeckStatus;
use usrdeck_core::ipc::{Call, PluginInfo};
use usrdeck_core::model::Item;
use usrdeck_core::routine::Routine;

use crate::Problem;
use crate::cli::{Cli, Where};
use crate::client::Client;
use crate::session::{Session, items};
use crate::spot::Spot;
use crate::values::{LOOKS, allowed, plain};

/// The variable that tells which shell asks. The scripts of the shells set it.
const VARIABLE: &str = "USRDECKCTL_COMPLETE";
const NAME: &str = "usrdeckctl";

/// Answers a shell and ends the program, if it was started by one.
pub fn answer() {
    CompleteEnv::with_factory(Cli::command)
        .var(VARIABLE)
        .bin(NAME)
        .completer(NAME)
        .complete();
}

/// The script for a shell. It only starts this program, so it never gets old.
pub fn script(shell: &str) -> Result<(), Problem> {
    // The ones of clap do not know that bash splits words at `=`, and add a space after it in zsh.
    let own = match shell {
        "bash" => include_str!("complete.bash"),
        "zsh" => include_str!("complete.zsh"),
        _ => "",
    };
    if !own.is_empty() {
        let written = io::stdout().write_all(own.as_bytes());
        return written.map_err(|_| Problem::Closed);
    }
    let shells = Shells::builtins();
    let Some(shell) = shells.completer(shell) else {
        return Err(format!("there are no completions for {shell}").into());
    };
    let mut text = Vec::new();
    shell
        .write_registration(VARIABLE, NAME, NAME, NAME, &mut text)
        .map_err(|error| Problem::Failed(error.to_string()))?;
    io::stdout().write_all(&text).map_err(|_| Problem::Closed)
}

fn candidate(value: String, help: &str) -> CompletionCandidate {
    let help = (!help.is_empty()).then(|| StyledStr::from(help.replace('\n', " ")));
    CompletionCandidate::new(value).help(help)
}

/// `offer` gets the session and returns all values. Without a daemon there are none.
fn completer(
    offer: impl Fn(&mut Session) -> Option<Vec<CompletionCandidate>> + Send + Sync + 'static,
) -> ArgValueCompleter {
    ArgValueCompleter::new(move |current: &OsStr| {
        let current = current.to_string_lossy().to_lowercase();
        let all = || {
            let mut client = Client::connect_shortly().ok()?;
            if let Some(deck) = option("--deck") {
                crate::use_deck(&mut client, &deck).ok()?;
            }
            offer(&mut Session::open(&mut client).ok()?)
        };
        let mut all = all().unwrap_or_default();
        all.retain(|candidate| {
            let value = candidate.get_value().to_string_lossy().to_lowercase();
            value.starts_with(&current)
        });
        all
    })
}

/// The words that are typed already, after the `--` that the script puts before them.
fn typed() -> Vec<String> {
    let words = std::env::args().skip_while(|word| word != "--").skip(1);
    words.collect()
}

/// The value of an option that is typed already.
fn option(name: &str) -> Option<String> {
    let typed = typed();
    let ix = typed.iter().position(|word| word == name)?;
    typed.get(ix + 1).filter(|word| !word.is_empty()).cloned()
}

fn at() -> Where {
    let mut at = Where::default();
    at.page.profile = option("--profile");
    at.page.page = option("--page");
    at.page.pinned = typed().iter().any(|word| word == "--pinned");
    at.slideshow = option("--slideshow");
    at.slide = option("--slide").and_then(|slide| slide.parse().ok());
    at
}

pub fn decks() -> ArgValueCompleter {
    completer(|session| {
        let decks: Vec<DeckStatus> = session.client.get(Call::Decks).ok()?;
        let decks = decks.into_iter();
        let decks = decks.map(|status| candidate(status.deck.id, &status.deck.name));
        Some(decks.collect())
    })
}

pub fn plugins() -> ArgValueCompleter {
    completer(|session| {
        let plugins: Vec<PluginInfo> = session.client.get(Call::Plugins).ok()?;
        let plugins = plugins.into_iter();
        Some(
            plugins
                .map(|plugin| candidate(plugin.id, &plugin.name))
                .collect(),
        )
    })
}

pub fn routines() -> ArgValueCompleter {
    completer(|session| {
        let routines: Vec<Routine> = session.client.get(Call::Routines).ok()?;
        let names = routines.into_iter().map(|own| candidate(own.name, ""));
        Some(names.collect())
    })
}

pub fn profiles() -> ArgValueCompleter {
    completer(|session| {
        let profiles = session.profiles.iter();
        let names = profiles.map(|profile| candidate(profile.name.clone(), ""));
        Some(names.collect())
    })
}

pub fn pages() -> ArgValueCompleter {
    completer(|session| {
        let profile = session.profile(option("--profile").as_deref()).ok()?;
        let pages = session.profiles[profile].pages.iter();
        Some(pages.map(|page| candidate(page.name.clone(), "")).collect())
    })
}

pub fn slideshows() -> ArgValueCompleter {
    completer(|session| {
        let (profile, page) = session.page(&at().page).ok()?;
        let page = crate::session::page_of(&session.profiles[profile], page);
        let shows = page.shows.iter().map(|show| {
            if show.name.is_empty() {
                candidate(show.id.clone(), "")
            } else {
                candidate(show.name.clone(), "")
            }
        });
        Some(shows.collect())
    })
}

pub fn places() -> ArgValueCompleter {
    completer(|session| {
        let (profile, site) = session.site(&at()).ok()?;
        let used = items(&session.profiles[profile], site);
        let shape = &session.shape;
        let keys = (0..shape.keys).map(Spot::Key);
        let mut all: Vec<_> = keys.chain((0..shape.dials).map(Spot::Dial)).collect();
        let widgets = used.iter().map(|(spot, _)| spot);
        all.extend(
            widgets
                .filter(|spot| matches!(spot, Spot::Strip(_)))
                .cloned(),
        );
        let help = |spot: &Spot| {
            let item = used.iter().find(|(own, _)| own == spot);
            item.map_or(String::new(), |(_, item)| item.action.clone())
        };
        let all = all.iter();
        Some(
            all.map(|spot| candidate(spot.to_string(), &help(spot)))
                .collect(),
        )
    })
}

pub fn actions() -> ArgValueCompleter {
    completer(|session| {
        let actions = session.actions().ok()?;
        let actions = actions.into_iter();
        Some(actions.map(|info| candidate(info.id, &info.name)).collect())
    })
}

/// `name=`, and `name=value` once the name is there and has a list of values.
pub fn fields() -> ArgValueCompleter {
    completer(|session| {
        let actions = session.actions().ok()?;
        let info = meant(session, &actions)?;
        let mut all = Vec::new();
        for field in &info.fields {
            let name = &field.key;
            all.push(candidate(format!("{name}="), &allowed(field)));
            let mut value = |value: &str, help: &str| {
                all.push(candidate(format!("{name}={value}"), help));
            };
            match &field.kind {
                FieldKind::Switch => {
                    value("on", "");
                    value("off", "");
                }
                FieldKind::Choice { options, .. } => {
                    let options = options.iter();
                    for option in options.filter(|option| option.value != "") {
                        value(&plain(&option.value), &option.label);
                    }
                }
                _ => {}
            }
        }
        Some(only_values(all))
    })
}

/// The values of a setting only when its name is typed.
fn only_values(all: Vec<CompletionCandidate>) -> Vec<CompletionCandidate> {
    let current = typed().pop().unwrap_or_default();
    let has_name = current.contains('=');
    let is_wanted = |candidate: &CompletionCandidate| {
        candidate.get_value().to_string_lossy().ends_with('=') != has_name
    };
    all.into_iter().filter(is_wanted).collect()
}

/// The action that is typed, as in `item add`, or the one that is there, as in `item set`.
fn meant<'a>(session: &Session, actions: &'a [ActionInfo]) -> Option<&'a ActionInfo> {
    let find = |id: &str| actions.iter().find(|info| info.id == id);
    let words = typed();
    if let Some(info) = words.iter().find_map(|word| find(word)) {
        return Some(info);
    }
    let at = at();
    let mut found = words.iter().skip(3).filter_map(|word| {
        let spot: Spot = word.parse().ok()?;
        session.locate(&spot, &at).ok()
    });
    let found = found.next()?;
    let all = items(&session.profiles[found.profile], found.site);
    let (_, item) = all.into_iter().find(|(spot, _)| *spot == found.spot)?;
    let item: &Item = match &found.part {
        None => item,
        Some(id) => item.parts().find(|part| part.id == *id)?,
    };
    find(&item.action)
}

pub fn looks() -> ArgValueCompleter {
    ArgValueCompleter::new(|current: &OsStr| {
        let current = current.to_string_lossy();
        let names = LOOKS.iter().map(|name| format!("{name}="));
        let mut all: Vec<String> = names.collect();
        if current.contains('=') {
            all = ["on", "off"]
                .map(|value| format!("hide-title={value}"))
                .into();
        }
        let all = all.into_iter().filter(|name| name.starts_with(&*current));
        all.map(CompletionCandidate::new).collect()
    })
}

pub fn settings() -> ArgValueCompleter {
    ArgValueCompleter::new(|current: &OsStr| {
        let current = current.to_string_lossy();
        let names = crate::settings::names().into_iter();
        let names = names.filter(|name| name.starts_with(&*current));
        names.map(CompletionCandidate::new).collect()
    })
}
