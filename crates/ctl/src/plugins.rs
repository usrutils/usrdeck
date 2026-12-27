// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Plugins, and what the code of plugins and items may do.

use std::fs;
use std::io::{self, IsTerminal, Read, Write};
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::{Map, Value};
use usrdeck_core::action::ActionInfo;
use usrdeck_core::block::{Block, ConditionInfo, Test};
use usrdeck_core::grant::{CodeState, Permission, SubjectKind};
use usrdeck_core::ipc::{Call, PluginInfo, PluginKind};
use usrdeck_core::model::Profile;

use crate::cli::{Cli, CodeCommand, CodePart, Pair, PluginCommand, Where};
use crate::client::Client;
use crate::session::{Session, find, items};
use crate::spot::Spot;
use crate::values::value;
use crate::{Problem, done, json, print, words};

const CUSTOM: &str = "web/custom";
/// How long a plugin may take until it runs, and then until it has said how it is.
const STARTING: Duration = Duration::from_secs(1);
const ANSWERING: Duration = Duration::from_millis(200);
/// How long a plugin may take to look something up for its settings.
const SEARCHING: Duration = Duration::from_secs(15);

/// Tells the plugin of this action that somebody looks at its settings, and waits until it has
/// looked up what belongs into them. Only plugins that come with usrdeck do that.
pub fn look_at_action(client: &mut Client, action: &str) -> Result<(), Problem> {
    let own = |client: &mut Client| -> Result<Option<PluginInfo>, Problem> {
        let all: Vec<PluginInfo> = client.get(Call::Plugins)?;
        let id = action.split('/').next();
        let mut all = all
            .into_iter()
            .filter(|info| info.kind == PluginKind::BuiltIn && !info.removed && !info.changed);
        Ok(all.find(|info| Some(info.id.as_str()) == id))
    };
    let Some(info) = own(client)? else {
        return Ok(());
    };
    let _: Value = client.get(Call::LookAtPlugins { ids: vec![info.id] })?;
    let start = Instant::now();
    while own(client)?.is_some_and(|info| !info.running) && start.elapsed() < STARTING {
        sleep(ANSWERING / 10);
    }
    sleep(ANSWERING);
    let is_searching = |info: PluginInfo| info.options.is_some_and(|own| own.is_searching);
    while own(client)?.is_some_and(is_searching) && start.elapsed() < SEARCHING {
        sleep(ANSWERING / 2);
    }
    Ok(())
}

pub fn plugin(cli: &Cli, client: &mut Client, command: &PluginCommand) -> Result<(), Problem> {
    let named = |client: &mut Client, name: &str| -> Result<PluginInfo, Problem> {
        let all: Vec<PluginInfo> = client.get(Call::Plugins)?;
        let found = find(&all, name, "plugin", |plugin| (&plugin.id, &plugin.name))?;
        Ok(found.clone())
    };
    // One that comes with usrdeck may not run now. It starts and says how it is.
    let awake = |client: &mut Client, name: &str| -> Result<PluginInfo, Problem> {
        let info = named(client, name)?;
        if info.kind != PluginKind::BuiltIn || info.running || info.removed || info.changed {
            return Ok(info);
        }
        let ids = vec![info.id];
        let _: Value = client.get(Call::LookAtPlugins { ids })?;
        let start = Instant::now();
        while !named(client, name)?.running && start.elapsed() < STARTING {
            sleep(ANSWERING / 10);
        }
        sleep(ANSWERING);
        named(client, name)
    };
    match command {
        PluginCommand::List => {
            let plugins: Vec<PluginInfo> = client.get(Call::Plugins)?;
            print(cli, &json(&plugins)?, &words::plugins(&plugins))
        }
        PluginCommand::Reload => done(cli, client, Call::ReloadPlugins),
        PluginCommand::Settings { place, at } => {
            crate::items::settings_page(cli, client, place, at)
        }
        PluginCommand::Remove { plugin, yes } => {
            let info = named(client, plugin)?;
            let warning = info.options.map(|options| options.warning);
            if let Some(warning) = warning.filter(|warning| !warning.is_empty()) {
                sure(&warning, &format!("Remove {}?", info.name), *yes)?;
            }
            done(cli, client, Call::RemovePlugin { id: info.id })
        }
        PluginCommand::Add { plugin } => {
            let id = named(client, plugin)?.id;
            done(cli, client, Call::AddPlugin { id })
        }
        PluginCommand::Show { plugin } => {
            let info = awake(client, plugin)?;
            print(cli, &json(&info)?, &words::plugin(&info))
        }
        PluginCommand::Set { plugin, options } => {
            let info = awake(client, plugin)?;
            let values = option_values(&info, options)?;
            let id = info.id;
            done(cli, client, Call::SetPluginOptions { id, values })
        }
        PluginCommand::Press { plugin, button } => {
            let info = awake(client, plugin)?;
            let buttons = info.options.map(|options| options.buttons);
            let buttons = buttons.unwrap_or_default();
            if buttons.is_empty() {
                return Err(format!("{} has no buttons now", info.name).into());
            }
            let found = find(&buttons, button, "button", |own| (&own.id, &own.label))?;
            let button = found.id.clone();
            let id = info.id;
            done(cli, client, Call::PressPluginButton { id, button })
        }
        PluginCommand::Allow { plugin, only, yes } => {
            let id = named(client, plugin)?.id;
            allow(cli, client, SubjectKind::Plugin, &id, only, *yes)
        }
        PluginCommand::Forbid { plugin } => {
            let subject = named(client, plugin)?.id;
            let kind = SubjectKind::Plugin;
            done(cli, client, Call::Revoke { kind, subject })
        }
    }
}

fn option_values(info: &PluginInfo, pairs: &[Pair]) -> Result<Map<String, Value>, Problem> {
    let fields = info.options.as_ref().map(|options| &options.fields[..]);
    let fields = fields.unwrap_or_default();
    let names: Vec<_> = fields.iter().map(|field| field.key.as_str()).collect();
    let mut values = Map::new();
    for (name, text) in pairs {
        let field = fields.iter().find(|field| field.key == *name);
        let field = field.ok_or_else(|| match names[..] {
            [] => format!("{} has no settings now", info.name),
            _ => format!(
                "{} has no setting {name}. It has {}",
                info.name,
                names.join(", ")
            ),
        })?;
        values.insert(name.clone(), value(field, text)?);
    }
    Ok(values)
}

pub fn code(cli: &Cli, client: &mut Client, command: &CodeCommand) -> Result<(), Problem> {
    match command {
        CodeCommand::List => {
            let all: Vec<CodeState> = client.get(Call::Code)?;
            print(cli, &json(&all)?, &words::code(&all))
        }
        CodeCommand::Allow {
            place,
            only,
            at,
            yes,
        } => {
            let (id, _) = item(client, place, at)?;
            allow(cli, client, SubjectKind::Item, &id, only, *yes)
        }
        CodeCommand::Forbid { place, at } => {
            let (subject, _) = item(client, place, at)?;
            let kind = SubjectKind::Item;
            done(cli, client, Call::Revoke { kind, subject })
        }
        CodeCommand::Show { place, part, at } => {
            let (id, settings) = item(client, place, at)?;
            let usual = usual_code(client, &id)?;
            let text = |part: CodePart| {
                let text = settings.get(part.name()).or(usual.get(part.name()));
                let text = text.and_then(Value::as_str);
                text.unwrap_or_default().to_owned()
            };
            if let Some(part) = part {
                return print(cli, &json!({ (part.name()): text(*part) }), &text(*part));
            }
            let all = [CodePart::Html, CodePart::Css, CodePart::Js];
            let shown = all.map(|part| format!("--- {}\n{}", part.name(), text(part)));
            let mut value = Map::new();
            for part in all {
                value.insert(part.name().into(), text(part).into());
            }
            value.insert("wants".into(), settings.get("wants").cloned().into());
            print(cli, &Value::Object(value), &shown.join("\n"))
        }
        CodeCommand::Set {
            place,
            html,
            css,
            js,
            wants,
            at,
        } => {
            let (id, mut settings) = item(client, place, at)?;
            if !settings.is_object() {
                settings = json!({});
            }
            let files = [
                (CodePart::Html, html),
                (CodePart::Css, css),
                (CodePart::Js, js),
            ];
            let mut is_changed = wants.is_some();
            // The example of a new widget does not belong to the code from the files.
            let usual = usual_code(client, &id)?;
            let is_new = files.iter().all(|(part, _)| {
                let own = settings.get(part.name());
                own.is_none() || own == usual.get(part.name())
            });
            if is_new && files.iter().any(|(_, file)| file.is_some()) {
                for (part, _) in &files {
                    settings[part.name()] = "".into();
                }
            }
            for (part, file) in files {
                if let Some(file) = file {
                    settings[part.name()] = read(file)?.into();
                    is_changed = true;
                }
            }
            if !is_changed {
                return Err("nothing to change. Give --html, --css, --js or --wants".into());
            }
            if let Some(wants) = wants {
                let wants = permissions(wants)?;
                settings["wants"] = json(&wants)?;
            }
            let call = Call::SaveCode { item: id, settings };
            let state: CodeState = client.get(call)?;
            let text = match &state.granted {
                Some(granted) if *granted == state.wants => "",
                Some(_) => "It wants more than it may do. See usrdeckctl code allow",
                None => "It does not run before you allow it. See usrdeckctl code allow",
            };
            print(cli, &json(&state)?, text)
        }
    }
}

/// The example that a new widget starts with, by the names of its parts. What nobody changed is
/// not in the settings.
fn usual_code(client: &mut Client, id: &str) -> Result<Map<String, Value>, Problem> {
    let session = Session::open(client)?;
    let kind = test(&session.profiles, id).map(|test| test.kind.clone());
    let fields = if let Some(kind) = kind {
        let conditions: Vec<ConditionInfo> = client.get(Call::Conditions)?;
        let own = conditions.into_iter().find(|info| info.id == kind);
        own.map(|info| info.fields)
    } else {
        let actions: Vec<ActionInfo> = client.get(Call::Actions)?;
        let custom = actions.into_iter().find(|action| action.id == CUSTOM);
        custom.map(|action| action.fields)
    };
    let fields = fields.into_iter().flatten();
    Ok(fields.map(|field| (field.key, field.default)).collect())
}

/// A condition with this id, on any page.
fn test<'a>(profiles: &'a [Profile], id: &str) -> Option<&'a Test> {
    let pages = profiles
        .iter()
        .flat_map(|profile| profile.pages.iter().chain([&profile.pinned]));
    let mut tests = pages.flat_map(|page| &page.blocks).flat_map(Block::tests);
    tests.find(|test| test.id == id)
}

/// The id and the settings of an item, or of a condition.
fn item(client: &mut Client, place: &Spot, at: &Where) -> Result<(String, Value), Problem> {
    let session = Session::open(client)?;
    if let Spot::Id(id) = place
        && let Some(test) = test(&session.profiles, id)
    {
        return Ok((id.clone(), test.settings.clone()));
    }
    let found = session.locate(place, at)?;
    let all = items(&session.profiles[found.profile], found.site);
    let item = all.into_iter().find(|(spot, _)| *spot == found.spot);
    let (_, item) = item.ok_or_else(|| format!("there is nothing on {place}"))?;
    Ok((item.id.clone(), item.settings.clone()))
}

fn read(file: &Path) -> Result<String, Problem> {
    let mut text = String::new();
    let result = if file == Path::new("-") {
        io::stdin().read_to_string(&mut text).map(|_| text)
    } else {
        fs::read_to_string(file)
    };
    result.map_err(|error| format!("cannot read {}: {error}", file.display()).into())
}

fn permissions(names: &[String]) -> Result<Vec<Permission>, String> {
    let names = names.iter().filter(|name| *name != "none");
    names.map(|name| name.parse()).collect()
}

/// Shows what the code wants and asks, because this can give away the whole account.
fn allow(
    cli: &Cli,
    client: &mut Client,
    kind: SubjectKind,
    subject: &str,
    only: &[String],
    yes: bool,
) -> Result<(), Problem> {
    let all: Vec<CodeState> = client.get(Call::Code)?;
    let found = all
        .into_iter()
        .find(|state| state.kind == kind && state.subject == subject);
    let state = found.ok_or("it has no code that asks for something")?;
    let permissions = match only {
        [] => state.wants.clone(),
        only => permissions(only)?,
    };
    if let Some(other) = permissions.iter().find(|one| !state.wants.contains(one)) {
        let wants: Vec<_> = state.wants.iter().map(Permission::to_string).collect();
        return Err(format!("it does not ask for {other}, only for {}", wants.join(", ")).into());
    }
    let question = format!("Allow this to {}?", state.name);
    sure(&words::permissions(&permissions), &question, yes)?;
    let call = Call::Grant {
        kind,
        subject: subject.into(),
        hash: state.hash,
        permissions,
    };
    done(cli, client, call)
}

/// Asks on the terminal. A script has to say yes with an option.
fn sure(text: &str, question: &str, yes: bool) -> Result<(), Problem> {
    if yes {
        return Ok(());
    }
    if !io::stdin().is_terminal() {
        return Err(format!("{text}\nIf that is right, use --yes").into());
    }
    let mut out = io::stderr();
    let asked = write!(out, "{text}\n{question} [y/N] ").and_then(|()| out.flush());
    asked.map_err(|_| Problem::Closed)?;
    let mut answer = String::new();
    let _ = io::stdin().read_line(&mut answer);
    match answer.trim().to_lowercase().as_str() {
        "y" | "yes" => Ok(()),
        _ => Err("nothing was changed".into()),
    }
}
