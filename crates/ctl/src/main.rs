// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

mod catalog;
mod check;
mod cli;
mod client;
mod complete;
mod conditions;
mod items;
mod pages;
mod parts;
mod pictures;
mod plugins;
mod routines;
mod search;
mod session;
mod settings;
mod share;
mod shows;
mod soundboard;
mod spot;
mod values;
mod words;

use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use clap::{Parser, ValueEnum};
use serde_json::{Value, json};
use usrdeck_convert::Format;
use usrdeck_core::action::{ActionInfo, Place};
use usrdeck_core::crash;
use usrdeck_core::deck::{DeckDetails, DeckStatus};
use usrdeck_core::ipc::{Call, Event, Input, Status};
use usrdeck_core::model::Profile;
use usrdeck_core::provider::Command as Order;
use usrdeck_core::stats::Statistics;

use cli::{
    ActionCommand, Brightness, Cli, Command, DeckCommand, ExportFormat, NotificationCommand,
    StatisticsCommand,
};
use client::Client;
use session::find;

/// Why a command did not work.
#[derive(Debug)]
pub enum Problem {
    NotRunning,
    /// The daemon ended in the middle of it.
    Lost,
    Failed(String),
    /// Somebody else saved the profile while this command worked on it.
    Changed,
    /// Nobody reads the output any more, as in `usrdeckctl watch | head`.
    Closed,
}

impl From<String> for Problem {
    fn from(text: String) -> Self {
        Self::Failed(text)
    }
}

impl From<&str> for Problem {
    fn from(text: &str) -> Self {
        Self::Failed(text.into())
    }
}

/// As much as Linux gives the first thread. Windows gives it only 1 MB, which is not enough for all
/// commands together in a build without optimization.
const STACK: usize = 8 << 20;

fn main() -> ExitCode {
    usrdeck_core::crash::catch("usrdeckctl", env!("CARGO_PKG_VERSION"));
    let thread = thread::Builder::new().name("main".into()).stack_size(STACK);
    match thread.spawn(start).map(thread::JoinHandle::join) {
        Ok(Ok(code)) => code,
        // The panic has already said why.
        Ok(Err(_)) => ExitCode::from(101),
        Err(error) => {
            eprintln!("usrdeckctl: {error}");
            ExitCode::FAILURE
        }
    }
}

fn start() -> ExitCode {
    complete::answer();
    let cli = Cli::parse();
    let problem = match run(&cli) {
        Ok(()) | Err(Problem::Closed) => return ExitCode::SUCCESS,
        Err(problem) => problem,
    };
    let (text, code) = match problem {
        Problem::NotRunning => ("usrdeckd is not running".to_owned(), 3),
        Problem::Lost => ("usrdeckd has ended".to_owned(), 3),
        Problem::Failed(text) => (text, 1),
        Problem::Changed => ("somebody else changed the profile".to_owned(), 1),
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
    match &cli.command {
        Command::Completions { shell } => return completions(*shell),
        Command::Crashes => return crashes(cli),
        Command::CheckDeck { output } => return check::run(output.as_deref()),
        Command::Picture(command) => return pictures::picture(cli, command),
        Command::Icons(command) => {
            if pictures::icons(cli, command)? {
                match Client::connect() {
                    Ok(mut client) => client.call(Call::ReloadIcons).map(drop)?,
                    // It reads them when it starts.
                    Err(Problem::NotRunning) => {}
                    Err(problem) => return Err(problem),
                }
            }
            return Ok(());
        }
        _ => {}
    }
    let mut client = Client::connect()?;
    if let Some(deck) = &cli.deck {
        use_deck(&mut client, deck)?;
    }
    // Somebody else can change the same profile. Then the command starts again with the new one.
    for _ in 0..5 {
        match answer(cli, &mut client) {
            Err(Problem::Changed) => {}
            result => return result,
        }
    }
    Err("the profile changes all the time, try again later".into())
}

/// All later calls are about this deck.
fn use_deck(client: &mut Client, wanted: &str) -> Result<(), Problem> {
    let decks: Vec<DeckStatus> = client.get(Call::Decks)?;
    let found = find(&decks, wanted, "deck", |status| {
        (&status.deck.id, &status.deck.name)
    })?;
    let deck = Some(found.deck.id.clone());
    client.call(Call::UseDeck { deck })?;
    Ok(())
}

fn deck(cli: &Cli, client: &mut Client, command: &DeckCommand) -> Result<(), Problem> {
    match command {
        DeckCommand::List => {
            let decks: Vec<DeckStatus> = client.get(Call::Decks)?;
            print(cli, &json(&decks)?, &words::decks(&decks))
        }
        DeckCommand::Info => {
            let details: Option<DeckDetails> = client.get(Call::DeckDetails)?;
            let details = details.ok_or("no deck is connected")?;
            print(cli, &json(&details)?, &words::deck(&details))
        }
    }
}

fn answer(cli: &Cli, client: &mut Client) -> Result<(), Problem> {
    match &cli.command {
        Command::Status => {
            let status: Status = client.get(Call::Status)?;
            let profiles: Vec<Profile> = client.get(Call::Profiles)?;
            print(cli, &json(&status)?, &words::status(&status, &profiles))
        }
        Command::Profile(command) => pages::profile(cli, client, command),
        Command::Page(command) => pages::page(cli, client, command),
        Command::Deck(command) => deck(cli, client, command),
        Command::Fonts => {
            let fonts: Vec<String> = client.get(Call::Fonts)?;
            print(cli, &json(&fonts)?, &fonts.join("\n"))
        }
        Command::Item(command) => items::item(cli, client, command),
        Command::Action(command) => action(cli, client, command),
        Command::Slideshow(command) => shows::slideshow(cli, client, command),
        Command::Slide(command) => shows::slide(cli, client, command),
        Command::Soundboard(command) => soundboard::soundboard(cli, client, command),
        Command::Condition(command) => conditions::condition(cli, client, command),
        Command::Settings(command) => settings::settings(cli, client, command),
        Command::ShowTime => done(cli, client, Call::ShowTime),
        Command::ShowClosed => done(cli, client, Call::ShowClosed { closed: None }),
        Command::Notification(NotificationCommand::Try) => done(cli, client, Call::ShowNotice),
        Command::Notification(NotificationCommand::Apps) => {
            let apps: Vec<String> = client.get(Call::NoticeApps)?;
            print(cli, &json(&apps)?, &apps.join("\n"))
        }
        Command::ShowFall { what } => done(cli, client, Call::ShowFall { kind: what.kind() }),
        Command::Standby {
            what: cli::Standby::Status,
        } => {
            let status: Status = client.get(Call::Status)?;
            let text = if status.standby { "on" } else { "off" };
            print(cli, &json!({ "standby": status.standby }), text)
        }
        Command::Standby { what } => {
            let is_on = matches!(what, cli::Standby::On);
            done(cli, client, Call::Command(Order::Standby { is_on }))
        }
        Command::Statistics(StatisticsCommand::Show { year }) => {
            let year = *year;
            let statistics: Statistics = client.get(Call::Statistics { year })?;
            print(cli, &json(&statistics)?, &words::statistics(&statistics))
        }
        Command::Statistics(StatisticsCommand::Delete) => done(cli, client, Call::DeleteStatistics),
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
        Command::Plugin(command) => plugins::plugin(cli, client, command),
        Command::Code(command) => plugins::code(cli, client, command),
        Command::Routine(command) => routines::routine(cli, client, command),
        Command::Export {
            profile,
            file,
            format,
            with_sounds,
        } => export(cli, client, profile, file, *format, *with_sounds),
        Command::Import { path } => import(cli, client, path),
        Command::Watch { pictures } => watch(cli, client, *pictures),
        Command::Quit => done(cli, client, Call::Quit),
        Command::Crashes
        | Command::CheckDeck { .. }
        | Command::Picture(_)
        | Command::Icons(_)
        | Command::Completions { .. } => Ok(()),
    }
}

fn done(cli: &Cli, client: &mut Client, call: Call) -> Result<(), Problem> {
    let value = client.call(call)?;
    print(cli, &value, "")
}

fn completions(shell: cli::Shell) -> Result<(), Problem> {
    complete::script(match shell {
        cli::Shell::Bash => "bash",
        cli::Shell::Zsh => "zsh",
        cli::Shell::Fish => "fish",
    })
}

fn wanted(all: &[ActionInfo], search: Option<&str>, place: Option<Place>) -> Vec<ActionInfo> {
    let search = search.unwrap_or_default().to_lowercase();
    let is_wanted = |info: &&ActionInfo| {
        let mut texts = [&info.id, &info.name, &info.category].into_iter();
        texts.any(|text| text.to_lowercase().contains(&search))
            && place.is_none_or(|place| info.places.contains(&place))
    };
    all.iter().filter(is_wanted).cloned().collect()
}

fn action(cli: &Cli, client: &mut Client, command: &ActionCommand) -> Result<(), Problem> {
    let actions: Vec<ActionInfo> = client.get(Call::Actions)?;
    match command {
        ActionCommand::List { search, place } => {
            let found = wanted(&actions, search.as_deref(), place.map(Into::into));
            print(cli, &json(&found)?, &words::actions(found.iter()))
        }
        ActionCommand::Show { action } => {
            let info = find(&actions, action, "action", |info| (&info.id, &info.name))?;
            print(cli, &json(info)?, &words::action(info))
        }
    }
}

fn crashes(cli: &Cli) -> Result<(), Problem> {
    let reports = crash::reports();
    let text: Vec<_> = reports
        .iter()
        .map(|path| path.display().to_string())
        .collect();
    let text = if text.is_empty() {
        "There are no crash reports.".into()
    } else {
        text.join("\n")
    };
    let value = json!({ "folder": crash::folder(), "reports": reports });
    print(cli, &value, &text)
}

fn export(
    cli: &Cli,
    client: &mut Client,
    profile: &str,
    file: &Path,
    format: Option<ExportFormat>,
    with_sounds: bool,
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
    let profile = find(&profiles, profile, "profile", |p| (&p.id, &p.name))?;
    let sounds = usrdeck_convert::used_sounds(profile);
    let report = match (with_sounds, format) {
        (false, _) => usrdeck_convert::export(profile, format, file)?,
        (true, Format::Usrdeck) => usrdeck_convert::export_with_sounds(profile, file)?,
        (true, _) => return Err("only a file for usrdeck can have sounds in it".into()),
    };
    if !with_sounds && !sounds.files.is_empty() && format == Format::Usrdeck {
        let (count, size) = (sounds.files.len(), sounds.size() as f64 / 1024.0 / 1024.0);
        eprintln!(
            "usrdeckctl: {count} sound files with {size:.1} MiB are not in it, only their paths. \
             --with-sounds adds them"
        );
    }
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
    fn guesses_only_what_is_clear() {
        assert_eq!(guess(Path::new("a.usrdeckprofile")), Some(Format::Usrdeck));
        assert_eq!(
            guess(Path::new("a.streamDeckProfile")),
            Some(Format::Elgato)
        );
        assert_eq!(guess(Path::new("a.json")), None);
    }
}
