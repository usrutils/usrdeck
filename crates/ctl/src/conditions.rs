// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Places that show something else as long as a condition is true, and why they do.

use serde_json::{Value, json};
use usrdeck_core::action::{Field, FieldKind};
use usrdeck_core::block::{Block, BlockState, Branch, Condition, ConditionInfo, Test};
use usrdeck_core::ipc::Call;
use usrdeck_core::model::Page;

use crate::cli::{Cli, ConditionCommand};
use crate::client::Client;
use crate::session::{Session, find, page_of};
use crate::spot::Spot;
use crate::values::plain;
use crate::{Problem, print, words};

pub fn condition(
    cli: &Cli,
    client: &mut Client,
    command: &ConditionCommand,
) -> Result<(), Problem> {
    let kinds: Vec<ConditionInfo> = client.get(Call::Conditions)?;
    let at = match command {
        ConditionCommand::Kinds { search } => {
            let search = search.as_deref().unwrap_or_default().to_lowercase();
            let is_wanted = |info: &&ConditionInfo| {
                let mut texts = [&info.id, &info.name, &info.category].into_iter();
                texts.any(|text| text.to_lowercase().contains(&search))
            };
            let kinds: Vec<_> = kinds.iter().filter(is_wanted).collect();
            let text: Vec<_> = kinds.iter().map(|info| kind(info)).collect();
            return print(cli, &crate::json(&kinds)?, &text.join("\n"));
        }
        ConditionCommand::List { at } | ConditionCommand::Show { at, .. } => at,
    };
    // Only what is on the deck now has states.
    let states: Vec<BlockState> = client.get(Call::Blocks)?;
    let session = Session::open(client)?;
    let (profile, page) = session.page(at)?;
    let page = page_of(&session.profiles[profile], page);
    let state_of = |block: &Block| states.iter().find(|state| state.block == block.id);
    let value = |block: &Block| {
        Ok(json!({ "block": crate::json(block)?, "state": crate::json(state_of(block))? }))
    };
    match command {
        ConditionCommand::Show { place, .. } => {
            let block = block_of(page, place)?;
            let text = show(block, state_of(block), &kinds);
            print(cli, &value(block)?, &text)
        }
        _ => {
            let values: Result<Vec<_>, Problem> = page.blocks.iter().map(value).collect();
            let lines = page.blocks.iter().map(|block| line(block, state_of(block)));
            let text = lines.collect::<Vec<_>>().join("\n");
            print(cli, &Value::Array(values?), &text)
        }
    }
}

/// At a place such as `key1`, or with this name or id.
fn block_of<'a>(page: &'a Page, wanted: &str) -> Result<&'a Block, Problem> {
    let there = match wanted.parse() {
        Ok(Spot::Key(key)) => page.block_on_key(key),
        Ok(Spot::Dial(dial)) => page.block_on_dial(dial),
        Ok(Spot::Strip(x)) => page.block_at(x),
        Ok(Spot::Background) => page.block_behind(),
        _ => {
            let keys = |block: &'a Block| (block.id.as_str(), block.name.as_str());
            let blocks: Vec<_> = page.blocks.iter().collect();
            return find(&blocks, wanted, "place with conditions called", |block| {
                keys(block)
            })
            .copied();
        }
    };
    there.ok_or_else(|| format!("{wanted} has no conditions on this page").into())
}

/// The places that it has.
pub fn places(block: &Block) -> String {
    let mut parts: Vec<_> = block
        .keys
        .iter()
        .map(|key| Spot::Key(*key).to_string())
        .collect();
    parts.extend(block.dial.map(|dial| Spot::Dial(dial).to_string()));
    parts.extend(
        block
            .strip
            .map(|strip| format!("strip {} to {}", strip.x, strip.range().end)),
    );
    parts.extend(block.background.then(|| Spot::Background.to_string()));
    parts.join(", ")
}

/// Everything before what it shows.
pub fn heading(block: &Block) -> String {
    if block.name.is_empty() {
        format!("{} ({})", places(block), block.id)
    } else {
        format!("{}, {} ({})", block.name, places(block), block.id)
    }
}

fn line(block: &Block, state: Option<&BlockState>) -> String {
    let now = match state.map(|state| state.open) {
        None => "not on the deck now".into(),
        Some(None) => "nothing fits".into(),
        Some(Some(open)) => format!("shows {} of {}", open + 1, block.branches.len()),
    };
    format!("{}: {now}", heading(block))
}

fn show(block: &Block, state: Option<&BlockState>, kinds: &[ConditionInfo]) -> String {
    let mut lines = vec![line(block, state)];
    if state.is_some_and(|state| state.is_held) {
        lines.push("Somebody edits it, so it does not follow the conditions".into());
    }
    let open = state.and_then(|state| state.open);
    for (ix, branch) in block.branches.iter().enumerate() {
        let is_open = open.is_some_and(|open| open as usize == ix);
        let mark = if is_open { '*' } else { ' ' };
        let head = match &branch.when {
            None => "Otherwise".into(),
            Some(when) => format!("If {}{}", sentence(when, kinds), answer(when, state)),
        };
        lines.push(format!("{mark} {}  {head}", ix + 1));
        if let Some(when) = &branch.when {
            lines.extend(reasons(when, state, kinds));
        }
        let items = words::on_branch(branch);
        lines.extend(items.into_iter().map(|line| format!("     {line}")));
    }
    lines.join("\n")
}

fn value_of(state: Option<&BlockState>, test: &Test) -> Option<bool> {
    let mut tests = state?.tests.iter();
    tests.find(|state| state.id == test.id)?.value
}

/// Nothing when the deck shows another page.
fn answer(when: &Condition, state: Option<&BlockState>) -> &'static str {
    match state.map(|_| when.value(&|test| value_of(state, test))) {
        None => "",
        Some(Some(true)) => ": yes",
        Some(Some(false)) => ": no",
        Some(None) => ": unknown, which counts as no",
    }
}

/// Each part of a group with its answer, and what is known about a single one.
fn reasons(when: &Condition, state: Option<&BlockState>, kinds: &[ConditionInfo]) -> Vec<String> {
    let Some(known) = state else {
        return Vec::new();
    };
    let is_single = matches!(when, Condition::Test(_));
    let tests = when.tests().into_iter();
    let lines = tests.filter_map(|test| {
        let mut all = known.tests.iter();
        let message = all.find(|state| state.id == test.id)?.message.as_ref();
        let message = message.map_or(String::new(), |message| format!(" ({message})"));
        if is_single && message.is_empty() {
            return None;
        }
        let one = Condition::Test(test.clone());
        let (words, answer) = (sentence(&one, kinds), answer(&one, state));
        Some(format!("     {words}{answer}{message}"))
    });
    lines.collect()
}

fn sentence(when: &Condition, kinds: &[ConditionInfo]) -> String {
    let group = |list: &[Condition], word: &str| {
        let parts = list.iter().map(|one| match one {
            Condition::Test(_) | Condition::Not { .. } => sentence(one, kinds),
            _ => format!("({})", sentence(one, kinds)),
        });
        parts.collect::<Vec<_>>().join(word)
    };
    match when {
        Condition::All { all } => group(all, " and "),
        Condition::Any { any } => group(any, " or "),
        Condition::Not { not } => format!("not ({})", sentence(not, kinds)),
        Condition::Test(test) => {
            let Some(info) = kinds.iter().find(|info| info.id == test.kind) else {
                return format!("{} (nobody offers this condition)", test.kind);
            };
            let mut text = if info.sentence.is_empty() {
                info.name.clone()
            } else {
                info.sentence.clone()
            };
            for field in &info.fields {
                let value = test.settings.get(&field.key).unwrap_or(&field.default);
                text = text.replace(&format!("{{{}}}", field.key), &in_words(field, value));
            }
            text
        }
    }
}

fn in_words(field: &Field, value: &Value) -> String {
    if value.as_str().is_some_and(str::is_empty) {
        return format!("({} is not set)", field.label);
    }
    let label = match &field.kind {
        FieldKind::Choice { options, .. } => options
            .iter()
            .find(|option| option.value == *value)
            .map(|option| option.label.clone()),
        _ => None,
    };
    label.unwrap_or_else(|| plain(value))
}

fn kind(info: &ConditionInfo) -> String {
    let note = if info.note.is_empty() {
        String::new()
    } else {
        format!("\n    {}", info.note)
    };
    format!("{}  {}: {}{note}", info.id, info.category, info.name)
}

/// Whether an item is on a branch. Those are changed in the window.
pub fn has_item(page: &Page, id: &str) -> bool {
    let branches = page.blocks.iter().flat_map(|block| &block.branches);
    let mut items = branches.flat_map(Branch::items);
    items.any(|item| item.with_extras().any(|part| part.id == id))
}
