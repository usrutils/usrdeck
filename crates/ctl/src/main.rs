// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

mod cli;
mod client;
mod words;

use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use clap::{CommandFactory, Parser, ValueEnum};
use serde_json::{Value, json};
use usrdeck_convert::Format;
use usrdeck_core::ipc::{Call, Event, Input, PluginInfo, Status};
use usrdeck_core::model::{Page, Profile};
use usrdeck_core::provider::Command as Order;

use cli::{Brightness, Cli, Command, ExportFormat, PageCommand, PluginCommand, ProfileCommand};
use client::Client;

/// Why a command did not work.
#[derive(Debug)]
pub enum Problem {
    NotRunning,
    /// The daemon ended in the middle of it.
    Lost,
    Failed(String),
    /// Nobody reads the output any more, as in `usrdeckctl watch | head`.
    Closed,
}

fn main() -> ExitCode {
    usrdeck_core::crash::catch("usrdeckctl", env!("CARGO_PKG_VERSION"));
    let cli = Cli::parse();
    let problem = match run(&cli) {
        Ok(()) | Err(Problem::Closed) => return ExitCode::SUCCESS,
        Err(problem) => problem,
    };
    let (text, code) = match problem {
        Problem::NotRunning => ("usrdeckd is not running".to_owned(), 3),
        Problem::Lost => ("usrdeckd has ended".to_owned(), 3),
        Problem::Failed(text) => (text, 1),
        Problem::Closed => return ExitCode::SUCCESS,
    };
    if cli.json {
        eprintln!("{}", json!({ "error": text }));
    } else {
        eprintln!("usrdeckctl: {text}");
    }
    ExitCode::from(code)
}

/// Prints one or the other. `value` can be null when there is nothing to say.
fn print(cli: &Cli, value: &Value, text: &str) -> Result<(), Problem> {
    let mut output = io::stdout().lock();
    let result = if cli.json {
        writeln!(output, "{value}")
    } else if text.is_empty() {
        Ok(())
    } else {
        writeln!(output, "{text}")
    };
    result.map_err(|_| Problem::Closed)
}

fn json(value: impl serde::Serialize) -> Result<Value, Problem> {
    serde_json::to_value(value).map_err(|error| Problem::Failed(error.to_string()))
}

fn run(cli: &Cli) -> Result<(), Problem> {
    if let Command::Completions { shell } = &cli.command {
        return completions(*shell);
    }
    let mut client = Client::connect()?;
    let client = &mut client;
    match &cli.command {
        Command::Status => {
            let status: Status = client.get(Call::Status)?;
            let profiles: Vec<Profile> = client.get(Call::Profiles)?;
            print(cli, &json(&status)?, &words::status(&status, &profiles))
        }
        Command::Profile(command) => profile(cli, client, command),
        Command::Page(command) => page(cli, client, command),
        Command::Brightness { value: None } => {
            let status: Status = client.get(Call::Status)?;
            let value = status.brightness;
            print(cli, &json!({ "brightness": value }), &format!("{value} %"))
        }
        Command::Brightness { value: Some(value) } => {
            let order = match *value {
                Brightness::Set(value) => Order::Brightness { value },
                Brightness::Change(by) => Order::ChangeBrightness { by },
            };
            done(cli, client, Call::Command(order))
        }
        Command::Press { key, dial, hold } => {
            let index = key - 1;
            let (down, up) = if *dial {
                (
                    Input::DialDown { dial: index },
                    Input::DialUp { dial: index },
                )
            } else {
                (Input::KeyDown { key: index }, Input::KeyUp { key: index })
            };
            client.call(Call::Input(down))?;
            thread::sleep(Duration::from_millis(*hold));
            done(cli, client, Call::Input(up))
        }
        Command::Turn { dial, steps } => {
            let (dial, steps) = (dial - 1, *steps);
            done(cli, client, Call::Input(Input::DialTurn { dial, steps }))
        }
        Command::Tap { x, y, long } => {
            let (x, y, long) = (*x, *y, *long);
            done(cli, client, Call::Input(Input::Tap { x, y, long }))
        }
        Command::Swipe { from, to } => {
            let (from, to) = ((*from, 50), (*to, 50));
            done(cli, client, Call::Input(Input::Swipe { from, to }))
        }
        Command::Plugin(PluginCommand::List) => {
            let plugins: Vec<PluginInfo> = client.get(Call::Plugins)?;
            print(cli, &json(&plugins)?, &words::plugins(&plugins))
        }
        Command::Plugin(PluginCommand::Reload) => done(cli, client, Call::ReloadPlugins),
        Command::Export {
            profile,
            file,
            format,
        } => export(cli, client, profile, file, *format),
        Command::Import { path } => import(cli, client, path),
        Command::Watch { pictures } => watch(cli, client, *pictures),
        Command::Quit => done(cli, client, Call::Quit),
        Command::Completions { .. } => Ok(()),
    }
}

fn done(cli: &Cli, client: &mut Client, call: Call) -> Result<(), Problem> {
    let value = client.call(call)?;
    print(cli, &value, "")
}

fn completions(shell: cli::Shell) -> Result<(), Problem> {
    use clap_complete::{Shell, generate};
    let shell = match shell {
        cli::Shell::Bash => Shell::Bash,
        cli::Shell::Zsh => Shell::Zsh,
        cli::Shell::Fish => Shell::Fish,
    };
    let mut text = Vec::new();
    generate(shell, &mut Cli::command(), "usrdeckctl", &mut text);
    io::stdout().write_all(&text).map_err(|_| Problem::Closed)
}

/// The id wins, then the exact name, then the name in any case.
fn find<'a, T>(
    entries: &'a [T],
    wanted: &str,
    what: &str,
    keys: impl Fn(&T) -> (&str, &str),
) -> Result<&'a T, Problem> {
    let lower = wanted.to_lowercase();
    let by_id = entries.iter().find(|entry| keys(entry).0 == wanted);
    let by_name = || {
        let exact: Vec<_> = entries.iter().filter(|e| keys(e).1 == wanted).collect();
        if exact.is_empty() {
            let is_like = |entry: &&T| keys(entry).1.to_lowercase() == lower;
            entries.iter().filter(is_like).collect()
        } else {
            exact
        }
    };
    let found = by_id.map_or_else(by_name, |entry| vec![entry]);
    match found[..] {
        [entry] => Ok(entry),
        [] => Err(Problem::Failed(format!("there is no {what} {wanted}"))),
        _ => Err(Problem::Failed(format!(
            "there are several called {wanted}, use the id"
        ))),
    }
}

fn find_profile<'a>(profiles: &'a [Profile], wanted: &str) -> Result<&'a Profile, Problem> {
    find(profiles, wanted, "profile", |profile| {
        (&profile.id, &profile.name)
    })
}

fn profile(cli: &Cli, client: &mut Client, command: &ProfileCommand) -> Result<(), Problem> {
    let profiles: Vec<Profile> = client.get(Call::Profiles)?;
    let status: Status = client.get(Call::Status)?;
    match command {
        ProfileCommand::List => {
            let short = profiles.iter().map(|profile| {
                json!({
                    "id": profile.id,
                    "name": profile.name,
                    "pages": profile.pages.len(),
                    "open": profile.id == status.profile,
                })
            });
            let names = profiles.iter().map(|p| (p.id.as_str(), p.name.as_str()));
            let text = words::list(names, &status.profile);
            print(cli, &short.collect(), &text)
        }
        ProfileCommand::Show { profile } => {
            let wanted = profile.as_ref().unwrap_or(&status.profile);
            let profile = find_profile(&profiles, wanted)?;
            print(cli, &json(profile)?, &words::profile(profile))
        }
        ProfileCommand::Switch { profile } => {
            let id = find_profile(&profiles, profile)?.id.clone();
            done(cli, client, Call::Command(Order::Profile { id }))
        }
    }
}

fn page(cli: &Cli, client: &mut Client, command: &PageCommand) -> Result<(), Problem> {
    let order = match command {
        PageCommand::Next => Order::NextPage,
        PageCommand::Previous => Order::PreviousPage,
        PageCommand::List | PageCommand::Switch { .. } => {
            let status: Status = client.get(Call::Status)?;
            let profiles: Vec<Profile> = client.get(Call::Profiles)?;
            let pages: &[Page] = &find_profile(&profiles, &status.profile)?.pages;
            let PageCommand::Switch { page } = command else {
                let short = pages.iter().map(|page| {
                    json!({
                        "id": page.id,
                        "name": page.name,
                        "open": page.id == status.page,
                    })
                });
                let names = pages.iter().map(|p| (p.id.as_str(), p.name.as_str()));
                let text = words::list(names, &status.page);
                return print(cli, &short.collect(), &text);
            };
            let page = find(pages, page, "page", |page| (&page.id, &page.name))?;
            Order::Page {
                id: page.id.clone(),
            }
        }
    };
    done(cli, client, Call::Command(order))
}

fn export(
    cli: &Cli,
    client: &mut Client,
    profile: &str,
    file: &Path,
    format: Option<ExportFormat>,
) -> Result<(), Problem> {
    let format = match format {
        Some(format) => format.0,
        None => guess(file).ok_or_else(|| {
            let formats = ExportFormat::value_variants().iter();
            let formats: Vec<_> = formats.map(|format| format.0.id()).collect();
            Problem::Failed(format!(
                "say which format it should be: --format {}",
                formats.join("|")
            ))
        })?,
    };
    let profiles: Vec<Profile> = client.get(Call::Profiles)?;
    let profile = find_profile(&profiles, profile)?;
    let report = usrdeck_convert::export(profile, format, file).map_err(Problem::Failed)?;
    notes(cli, &report.notes);
    let files: Vec<_> = report.files.iter().map(|file| file.display()).collect();
    let text: Vec<_> = files.iter().map(|file| format!("Wrote {file}")).collect();
    let value = json!({ "files": report.files, "notes": report.notes });
    print(cli, &value, &text.join("\n"))
}

/// Only endings that belong to one format.
fn guess(file: &Path) -> Option<Format> {
    let ending = file.extension()?.to_str()?;
    [Format::Usrdeck, Format::Elgato]
        .into_iter()
        .find(|format| format.extension().eq_ignore_ascii_case(ending))
}

fn import(cli: &Cli, client: &mut Client, path: &Path) -> Result<(), Problem> {
    let imported = usrdeck_convert::import(path).map_err(Problem::Failed)?;
    notes(cli, &imported.notes);
    let mut done = Vec::new();
    for profile in imported.profiles {
        let (id, name) = (profile.id.clone(), profile.name.clone());
        client.call(Call::SaveProfile(profile))?;
        done.push((id, name));
    }
    let short = done
        .iter()
        .map(|(id, name)| json!({ "id": id, "name": name }));
    let value = json!({ "profiles": short.collect::<Value>(), "notes": imported.notes });
    let text: Vec<_> = done
        .iter()
        .map(|(id, name)| format!("Added {name} ({id})"))
        .collect();
    print(cli, &value, &text.join("\n"))
}

fn notes(cli: &Cli, notes: &[String]) {
    if !cli.json {
        for note in notes {
            eprintln!("Note: {note}");
        }
    }
}

fn watch(cli: &Cli, client: &mut Client, pictures: bool) -> Result<(), Problem> {
    client.call(Call::Subscribe)?;
    while let Some(event) = client.event()? {
        if cli.json {
            if pictures || !matches!(event, Event::Picture { .. }) {
                print(cli, &json(&event)?, "")?;
            }
        } else if let Some(text) = words::event(&event) {
            print(cli, &Value::Null, &text)?;
        }
    }
    Err(Problem::Lost)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_by_id_or_name() {
        let entries = [("a", "Games"), ("b", "games"), ("c", "OBS"), ("Games", "x")];
        let get = |wanted| find(&entries, wanted, "profile", |entry| *entry).map(|entry| entry.0);
        assert_eq!(get("Games").unwrap(), "Games");
        assert_eq!(get("games").unwrap(), "b");
        assert_eq!(get("obs").unwrap(), "c");
        assert!(get("GAMES").is_err());
        assert!(get("nothing").is_err());
    }

    #[test]
    fn guesses_only_what_is_clear() {
        assert_eq!(guess(Path::new("a.usrdeckprofile")), Some(Format::Usrdeck));
        assert_eq!(
            guess(Path::new("a.streamDeckProfile")),
            Some(Format::Elgato)
        );
        assert_eq!(guess(Path::new("a.json")), None);
    }
}
