// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The plugin browser, and installing from it or from a file.

use std::fs;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};

use serde_json::Value;
use usrdeck_core::catalog::{
    Browser, Catalog, Entry, EntryKind, IS_OFF, InstallFrom, Installed, Question, Removed, Update,
    Work, clean,
};
use usrdeck_core::grant::Permission;
use usrdeck_core::ipc::{Call, Event};

use crate::cli::{Cli, ConsentOptions, OnOff, SourceCommand};
use crate::client::Client;
use crate::plugins::sure;
use crate::{Problem, json, print, words};

/// The files of code for the widget Custom, and the settings that they are for.
const CODE: [(&str, &str); 3] = [
    ("index.html", "html"),
    ("style.css", "css"),
    ("main.js", "js"),
];

/// Says how to turn the browser on when that is what is missing.
fn explained(client: &mut Client, problem: Problem) -> Problem {
    let Problem::Failed(text) = &problem else {
        return problem;
    };
    if text != IS_OFF {
        return problem;
    }
    let source = client
        .get(Call::Browser)
        .map(|browser: Browser| browser.source);
    Problem::Failed(format!(
        "{IS_OFF}, and nothing was loaded. Turn it on with: usrdeckctl plugin browser on\n\
         It then loads the list and plugins from {} when you ask for it. That server sees your IP \
         address.",
        source.unwrap_or_else(|_| "the internet".into())
    ))
}

fn get<T: serde::de::DeserializeOwned>(client: &mut Client, call: Call) -> Result<T, Problem> {
    let result = client.get(call);
    result.map_err(|problem| explained(client, problem))
}

pub fn browser(cli: &Cli, client: &mut Client, state: Option<OnOff>) -> Result<(), Problem> {
    if let Some(state) = state {
        let enabled = state == OnOff::On;
        let _: Value = client.get(Call::SetBrowser { enabled })?;
    }
    show_browser(cli, client)
}

pub fn source(cli: &Cli, client: &mut Client, command: &SourceCommand) -> Result<(), Problem> {
    let address = match command {
        SourceCommand::Show => return show_browser(cli, client),
        SourceCommand::Set { address, yes } => {
            let text = format!(
                "Plugins then come from {address}. Nobody from usrutils has looked at those."
            );
            sure(&text, "Use this source?", *yes)?;
            Some(address.clone())
        }
        SourceCommand::Reset => None,
    };
    let _: Value = client.get(Call::SetPluginSource { address })?;
    show_browser(cli, client)
}

fn show_browser(cli: &Cli, client: &mut Client) -> Result<(), Problem> {
    let browser: Browser = client.get(Call::Browser)?;
    let state = if browser.enabled { "on" } else { "off" };
    let mut text = format!(
        "Plugin browser  {state}\nSource          {}",
        browser.source
    );
    if browser.is_custom {
        text += "\nThis is not the collection of usrutils. Nobody from usrutils has looked at what \
                 is there.";
    }
    print(cli, &json(&browser)?, &text)
}

pub fn browse(
    cli: &Cli,
    client: &mut Client,
    search: Option<&str>,
    category: Option<&str>,
    kind: Option<&str>,
) -> Result<(), Problem> {
    let mut catalog: Catalog = get(client, Call::PluginCatalog { refresh: false })?;
    if let Some(category) = category {
        let is_it = |own: &&usrdeck_core::catalog::Category| {
            own.id.eq_ignore_ascii_case(category) || own.name.eq_ignore_ascii_case(category)
        };
        let id = catalog
            .categories
            .iter()
            .find(is_it)
            .map(|own| own.id.clone());
        let id = id.ok_or_else(|| {
            let all: Vec<_> = catalog
                .categories
                .iter()
                .map(|own| own.id.as_str())
                .collect();
            format!(
                "there is no category {category}. There are {}",
                all.join(", ")
            )
        })?;
        catalog.entries.retain(|entry| entry.category == id);
    }
    if let Some(kind) = kind {
        catalog.entries.retain(|entry| entry.kind.id() == kind);
    }
    if let Some(search) = search {
        catalog.entries.retain(|entry| matches(entry, search));
    }
    let mut lines = origin(&catalog);
    if catalog.entries.is_empty() {
        lines.push("Nothing was found.".into());
    }
    lines.extend(catalog.entries.iter().map(line));
    print(cli, &json(&catalog)?, &lines.join("\n"))
}

/// Every word has to be somewhere.
fn matches(entry: &Entry, search: &str) -> bool {
    let texts = [&entry.id, &entry.name, &entry.author, &entry.description];
    let all = texts.into_iter().chain(&entry.tags);
    let all: Vec<String> = all.map(|text| text.to_lowercase()).collect();
    search
        .to_lowercase()
        .split_whitespace()
        .all(|word| all.iter().any(|text| text.contains(word)))
}

/// What to know about the list itself.
fn origin(catalog: &Catalog) -> Vec<String> {
    let mut lines = Vec::new();
    if catalog.is_custom {
        lines.push(format!(
            "From {}, which is not the collection of usrutils",
            catalog.source
        ));
    }
    if let Some(problem) = &catalog.offline {
        lines.push(format!(
            "This is the list of {}, because there is no newer one: {problem}",
            catalog.date
        ));
    }
    lines.extend(catalog.notes.iter().cloned());
    lines
}

fn line(entry: &Entry) -> String {
    let state = match (&entry.installed, &entry.problem) {
        (_, Some(_)) => ", has a problem".into(),
        (Some(version), None) => format!(", {version} is installed"),
        (None, None) => String::new(),
    };
    format!(
        "{} {} ({}, {}{state}): {}",
        entry.name,
        entry.version,
        entry.id,
        entry.kind.text(),
        entry.description
    )
}

pub fn info(cli: &Cli, client: &mut Client, id: &str) -> Result<(), Problem> {
    let catalog: Catalog = get(client, Call::PluginCatalog { refresh: false })?;
    let found = catalog.entries.iter().find(|entry| entry.id == id);
    let mut lines = origin(&catalog);
    let Some(entry) = found else {
        let removed = catalog.removed.iter().find(|removed| removed.id == id);
        let Some(removed) = removed else {
            return Err(format!("there is no {id} in the list").into());
        };
        lines.push(gone(removed));
        return print(cli, &json(removed)?, &lines.join("\n"));
    };
    lines.push(line(entry));
    let mut add = |name: &str, value: &str| {
        if !value.is_empty() {
            lines.push(format!("{name:<12}{value}"));
        }
    };
    add("Author", &entry.author);
    add(
        "License",
        entry.license.as_deref().unwrap_or("none for code"),
    );
    for work in &entry.artwork {
        add("Artwork", &self::work(work));
    }
    for work in &entry.parts {
        add("Part", &self::work(work));
    }
    add("Systems", &entry.platforms.join(", "));
    add("Tried on", &entry.tested.join(", "));
    add("Needs", &entry.needs.join(", "));
    add("Account", entry.account.as_deref().unwrap_or_default());
    for permission in &entry.permissions {
        add(
            "Asks for",
            &format!("{}: {}", permission.name, permission.why),
        );
    }
    for host in &entry.hosts {
        add("Server", &format!("{}: {}", host.name, host.why));
    }
    add("Review", &review(entry));
    for page in [&entry.page, &entry.homepage, &entry.source] {
        add("Page", page.as_deref().unwrap_or_default());
    }
    if entry.kind.is_link() {
        add("Install", "usrdeck does not load it. See its page");
    } else {
        add("Install", entry.blocked.as_deref().unwrap_or_default());
    }
    print(cli, &json(entry)?, &lines.join("\n"))
}

fn review(entry: &Entry) -> String {
    if entry.kind == EntryKind::Included {
        return String::new();
    }
    entry.reviewed.as_ref().map_or_else(
        || "nobody has read this version, only automatic checks ran".into(),
        |reviewed| format!("version {} on {}", reviewed.version, reviewed.date),
    )
}

fn work(work: &Work) -> String {
    let mut text = format!("{} by {}", work.license, work.author);
    if let Some(changes) = &work.changes {
        text += &format!(", changed: {changes}");
    }
    for (is_so, rule) in [
        (work.noncommercial, "not for commercial use"),
        (work.no_changes, "no changes allowed"),
        (work.share_alike, "changes only under the same license"),
    ] {
        if is_so {
            text += &format!(", {rule}");
        }
    }
    text
}

fn gone(removed: &Removed) -> String {
    format!(
        "{} ({}) was removed on {}: {} {}",
        removed.name, removed.versions, removed.date, removed.what, removed.todo
    )
}

pub fn updates(cli: &Cli, client: &mut Client) -> Result<(), Problem> {
    let all: Vec<Update> = get(client, Call::PluginUpdates { refresh: true })?;
    let mut lines = Vec::new();
    for update in &all {
        let (name, version) = (&update.name, &update.version);
        let state = if update.is_from_elsewhere {
            format!("came from {}, which is not the source now", update.source)
        } else if let Some(newer) = &update.newer {
            format!("{newer} is there. See usrdeckctl plugin get {}", update.id)
        } else if update.is_gone {
            "is not in the list any more".into()
        } else {
            "is up to date".into()
        };
        lines.push(format!("{name} {version}: {state}"));
        for permission in &update.new_permissions {
            lines.push(format!(
                "  Now asks for {}: {}",
                permission.name, permission.why
            ));
        }
        for host in &update.new_hosts {
            lines.push(format!("  Now talks to {}: {}", host.name, host.why));
        }
        if let Some(author) = &update.new_author {
            lines.push(format!("  Now by {author}"));
        }
        if let Some(problem) = &update.problem {
            lines.push(format!("  Has a problem: {problem}"));
        }
        if let Some(removed) = &update.removed {
            lines.push(format!("  {}", gone(removed)));
        }
    }
    if all.is_empty() {
        lines.push("Nothing here came from the plugin browser.".into());
    }
    print(cli, &json(&all)?, &lines.join("\n"))
}

pub fn install_file(
    cli: &Cli,
    client: &mut Client,
    path: &Path,
    consent: &ConsentOptions,
) -> Result<(), Problem> {
    let whole = path.canonicalize();
    let whole = whole.map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let whole = whole.to_str().ok_or("the path is no text")?;
    let from = InstallFrom::File(whole.into());
    install(cli, client, from, None, consent)
}

pub fn install_entry(
    cli: &Cli,
    client: &mut Client,
    id: &str,
    out: Option<&Path>,
    consent: &ConsentOptions,
) -> Result<(), Problem> {
    install(cli, client, InstallFrom::Catalog(id.into()), out, consent)
}

fn install(
    cli: &Cli,
    client: &mut Client,
    from: InstallFrom,
    out: Option<&Path>,
    consent: &ConsentOptions,
) -> Result<(), Problem> {
    let shows = !cli.json && io::stderr().is_terminal();
    let result = client.call_with(Call::PrepareInstall { from }, &mut |event| {
        if let Event::Installing(progress) = event
            && shows
        {
            let percent = progress.done * 100 / progress.total.max(1);
            let end = if progress.done >= progress.total {
                "\n"
            } else {
                ""
            };
            let _ = write!(io::stderr(), "\rLoading {percent} %{end}");
        }
    });
    let value = result.map_err(|problem| explained(client, problem))?;
    let question: Question =
        serde_json::from_value(value).map_err(|error| Problem::Failed(error.to_string()))?;
    let folder = out.map_or_else(|| PathBuf::from(&question.id), Path::to_path_buf);
    let text = facts(&question);
    if question.kind == EntryKind::Custom && folder.exists() {
        return Err(format!("{} is there already. Use --out", folder.display()).into());
    }
    if question.needs_trust && consent.yes && !consent.trust {
        return Err(format!("{text}\nIf you trust its author, use --yes with --trust").into());
    }
    if !consent.yes && !io::stdin().is_terminal() {
        let options = if question.needs_trust {
            "--yes --trust"
        } else {
            "--yes"
        };
        return Err(format!("{text}\nIf that is right, use {options}").into());
    }
    sure(&text, &ask(&question), consent.yes)?;
    let call = Call::ConfirmInstall {
        ticket: question.ticket,
        // Whoever answers on a terminal has read the warnings.
        trust: consent.trust || !consent.yes,
    };
    let installed: Installed = client.get(call)?;
    let mut lines = match &installed.code {
        Some(code) => save(code, &folder)?,
        None => vec![format!(
            "{} {} is installed.",
            installed.name, installed.version
        )],
    };
    if !question.permissions.is_empty() && installed.code.is_none() {
        lines.push(format!(
            "It may do nothing of what it asks for yet. See usrdeckctl plugin allow {}",
            installed.id
        ));
    }
    lines.extend(installed.notes.iter().cloned());
    print(cli, &json(&installed)?, &lines.join("\n"))
}

fn save(code: &Value, folder: &Path) -> Result<Vec<String>, Problem> {
    let wrong = |error: io::Error| format!("cannot write {}: {error}", folder.display());
    fs::create_dir(folder).map_err(wrong)?;
    for (file, key) in CODE {
        let text = code[key].as_str().unwrap_or_default();
        fs::write(folder.join(file), text).map_err(wrong)?;
    }
    let wants = code["wants"].as_array().into_iter().flatten();
    let wants: Vec<&str> = wants.filter_map(Value::as_str).collect();
    let wants = match wants[..] {
        [] => String::new(),
        _ => format!(" --wants {}", wants.join(",")),
    };
    let at = |file: &str| folder.join(file).display().to_string();
    Ok(vec![
        format!("The code is in {}.", folder.display()),
        format!(
            "Put it into a Custom widget with: usrdeckctl code set PLACE --html {} --css {} --js \
             {}{wants}",
            at("index.html"),
            at("style.css"),
            at("main.js")
        ),
    ])
}

fn ask(question: &Question) -> String {
    let (name, version) = (&question.name, &question.version);
    match &question.replaces {
        _ if question.kind == EntryKind::Custom => format!("Save the code of {name} {version}?"),
        Some(old) if old.version == *version => format!("Install {name} {version} again?"),
        Some(old) => format!("Replace {name} {} with {version}?", old.version),
        None => format!("Install {name} {version}?"),
    }
}

/// Everything before the question.
fn facts(question: &Question) -> String {
    let mut lines = vec![format!(
        "{} {} ({}, {})",
        question.name,
        question.version,
        question.id,
        question.kind.text()
    )];
    let mut add = |name: &str, value: &str| {
        if !value.is_empty() {
            lines.push(format!("{name:<12}{value}"));
        }
    };
    add("Author", &question.author);
    add("About", &question.description);
    add("License", question.license.as_deref().unwrap_or_default());
    if let Some(old) = &question.replaces
        && old.license != question.license
        && question.commit.is_some()
    {
        let license = old.license.as_deref().unwrap_or("not known");
        add(
            "License now",
            &format!("{license} for the version that you have"),
        );
    }
    for work in &question.artwork {
        add("Artwork", &self::work(work));
    }
    for work in &question.parts {
        add("Part", &self::work(work));
    }
    // The path of a file can have anything in it.
    add("From", &clean(&question.source, 500));
    add("Commit", question.commit.as_deref().unwrap_or_default());
    let files = if question.files == 1 { "file" } else { "files" };
    let kilobytes = question.bytes.div_ceil(1000);
    add(
        "Size",
        &format!("{} {files}, {kilobytes} KB", question.files),
    );
    add("Needs", &question.needs.join(", "));
    add("Account", question.account.as_deref().unwrap_or_default());
    for host in &question.hosts {
        let new = if host.is_new { "new, " } else { "" };
        add("Server", &format!("{new}{}: {}", host.name, host.why));
    }
    if let Some(reviewed) = &question.reviewed {
        add(
            "Review",
            &format!("version {} on {}", reviewed.version, reviewed.date),
        );
    }
    add("Page", question.page.as_deref().unwrap_or_default());
    let wants: Vec<Permission> = question
        .permissions
        .iter()
        .map(|asked| asked.permission.clone())
        .collect();
    if !wants.is_empty() || !question.kind.is_program() && question.kind != EntryKind::Icons {
        lines.push("It asks for this. It gets nothing before you allow it:".into());
        lines.push(words::permissions(&wants));
    }
    for asked in question.permissions.iter().filter(|asked| asked.is_new) {
        lines.push(format!("New since your version: {}", asked.permission));
    }
    for asked in question
        .permissions
        .iter()
        .filter(|asked| !asked.why.is_empty())
    {
        lines.push(format!(
            "The author about {}: {}",
            asked.permission, asked.why
        ));
    }
    for warning in &question.warnings {
        lines.push(format!("! {}", warning.text()));
    }
    if let Some(problem) = &question.problem {
        lines.push(format!("! It would not run now: {problem}"));
    }
    lines.join("\n")
}
