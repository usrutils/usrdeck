// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Settings whose options a plugin searches for, such as `place=Berlin`.

use usrdeck_core::action::{ActionInfo, Field, FieldKind, Found};
use usrdeck_core::ipc::Call;

use crate::Problem;
use crate::cli::Pair;
use crate::client::Client;
use crate::values::plain;

const SHOWN: usize = 10;

/// Searches for the texts in `pairs`, and puts what was meant into the options of the fields and
/// into `pairs`. `action` can also be the id of a plugin.
pub fn look_up(
    client: &mut Client,
    action: &str,
    fields: &mut [Field],
    pairs: &mut [Pair],
) -> Result<(), Problem> {
    for (name, text) in pairs {
        let Some(field) = fields.iter_mut().find(|field| field.key == *name) else {
            continue;
        };
        let FieldKind::Choice {
            options,
            search: Some(_),
        } = &mut field.kind
        else {
            continue;
        };
        if text.trim().is_empty() || options.iter().any(|option| plain(&option.value) == *text) {
            continue;
        }
        let found: Found = client.get(Call::LookUp {
            action: action.into(),
            key: name.clone(),
            text: text.clone(),
            known: Vec::new(),
        })?;
        let one = choose(name, text, &found)?;
        *text = plain(&one.value);
        options.push(one.clone());
    }
    Ok(())
}

/// For an action. Nothing is known about one that no running plugin has.
pub fn look_up_for(
    client: &mut Client,
    info: Option<&ActionInfo>,
    pairs: &[Pair],
) -> Result<(Option<ActionInfo>, Vec<Pair>), Problem> {
    let (mut info, mut pairs) = (info.cloned(), pairs.to_vec());
    if let Some(info) = &mut info {
        look_up(client, &info.id, &mut info.fields, &mut pairs)?;
    }
    Ok((info, pairs))
}

fn choose<'a>(
    name: &str,
    text: &str,
    found: &'a Found,
) -> Result<&'a usrdeck_core::action::Choice, String> {
    if let Some(problem) = &found.problem {
        return Err(format!("{name}: {problem}"));
    }
    if let Some(one) = found.only() {
        return Ok(one);
    }
    if found.options.is_empty() {
        return Err(match &*found.note {
            "" => format!("{name}: nothing was found for {text}"),
            note => format!("{name}: {note}"),
        });
    }
    let values = found.options.iter().map(|one| plain(&one.value));
    let values: Vec<_> = values.take(SHOWN).collect();
    let width = values.iter().map(|value| value.chars().count()).max();
    let width = width.unwrap_or(0);
    let rows = values.iter().zip(&found.options);
    let rows = rows.map(|(value, one)| match one.full_name() {
        // Many values have the name in them.
        name if value.contains(&name) => format!("  {value}"),
        name => format!("  {value:<width$}  {name}"),
    });
    let mut rows: Vec<_> = rows.collect();
    if found.options.len() > SHOWN {
        rows.push(format!("  and {} more", found.options.len() - SHOWN));
    }
    Err(format!(
        "{name}: several were found for {text}. Say which one, such as {name}=\"{}\"\n{}",
        values[0],
        rows.join("\n")
    ))
}
