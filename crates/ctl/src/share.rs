// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Files with single items, to pass them on.

use std::path::Path;

use serde_json::json;
use usrdeck_convert::share::{self, At, Content, ContentKind, Inside, Known, Missing, Refused};
use usrdeck_core::action::ActionInfo;
use usrdeck_core::block::ConditionInfo;
use usrdeck_core::ipc::Call;
use usrdeck_core::model::DeckInfo;

use crate::cli::{Cli, Where};
use crate::session::{Found, PageAt, Session, page_of};
use crate::spot::Spot;
use crate::{Problem, notes, print};

struct Offer {
    actions: Vec<ActionInfo>,
    conditions: Vec<ConditionInfo>,
}

impl Offer {
    fn get(session: &mut Session) -> Result<Self, Problem> {
        Ok(Self {
            actions: session.actions()?,
            conditions: session.client.get(Call::Conditions)?,
        })
    }

    fn known(&self) -> Known<'_> {
        Known {
            actions: &self.actions,
            conditions: &self.conditions,
        }
    }
}

/// With a Stream Deck + when nobody knows of any, like `Shape`.
fn deck(session: &Session) -> DeckInfo {
    let layout = session.status.layout().cloned();
    layout.unwrap_or_else(|| DeckInfo {
        id: String::new(),
        name: String::new(),
        columns: 4,
        rows: 2,
        key_size: 120,
        dials: session.shape.dials,
        touch_keys: 0,
        strip: Some((session.shape.strip, 100)),
        simulated: true,
    })
}

fn at_of(session: &Session, found: &Found) -> At {
    let profile = &session.profiles[found.profile];
    let page = page_of(profile, found.site.page);
    At {
        page: matches!(found.site.page, PageAt::Page(_)).then(|| page.id.clone()),
        inside: found.site.slide.map(|(show, slide)| Inside::Slide {
            show: page.shows[show].id.clone(),
            slide,
        }),
    }
}

fn to_shared(spot: &Spot) -> Result<share::Spot, String> {
    Ok(match spot {
        Spot::Key(key) => share::Spot::Key(*key),
        Spot::Dial(dial) => share::Spot::Dial(*dial),
        Spot::Strip(x) => share::Spot::Strip(*x),
        Spot::Background => share::Spot::Background,
        Spot::Id(id) => return Err(crate::spot::no_item(id)),
    })
}

fn from_shared(spot: share::Spot) -> Spot {
    match spot {
        share::Spot::Key(key) => Spot::Key(key),
        share::Spot::Dial(dial) => Spot::Dial(dial),
        share::Spot::Strip(x) => Spot::Strip(x),
        share::Spot::Background => Spot::Background,
    }
}

fn list(contents: &[Content]) -> String {
    let mut text = String::new();
    let mut last = None;
    for content in contents {
        if last != Some(content.kind) {
            text += &format!("\n  {}", content.kind.text());
            last = Some(content.kind);
        }
        text += &match (content.kind, content.label.as_str()) {
            (ContentKind::Pictures, _) => format!(": {}", content.value),
            (ContentKind::Code, label) => format!("\n    {}: {label}", content.action),
            (_, "") => format!("\n    {}: {}", content.action, content.value),
            (_, label) => format!("\n    {}, {label}: {}", content.action, content.value),
        };
    }
    if text.is_empty() {
        return "It contains no commands, code, addresses or paths.".into();
    }
    format!("It contains:{text}")
}

fn missing_notes(missing: &[Missing]) -> impl Iterator<Item = String> {
    missing.iter().map(|missing| {
        format!(
            "The plugin {} is missing, for {}",
            missing.plugin,
            missing.actions.join(", ")
        )
    })
}

pub fn export(
    cli: &Cli,
    session: &mut Session,
    places: &[Spot],
    file: &Path,
    name: Option<&str>,
    at: &Where,
) -> Result<(), Problem> {
    let found = places.iter().map(|place| session.locate_whole(place, at));
    let found = found.collect::<Result<Vec<_>, _>>()?;
    let first = &found[0];
    let is_elsewhere = |other: &Found| (other.profile, other.site) != (first.profile, first.site);
    if found.iter().any(is_elsewhere) {
        return Err("all places have to be on the same page or slide".into());
    }
    let spots = found.iter().map(|found| to_shared(&found.spot));
    let spots = spots.collect::<Result<Vec<_>, _>>()?;
    let offer = Offer::get(session)?;
    let known = offer.known();
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let shared = share::pick(
        &session.profiles[first.profile],
        &at_of(session, first),
        &spots,
        &deck(session),
        name.unwrap_or(&stem),
        known,
    )?;
    let report = shared.write(file)?;
    notes(cli, &report.notes);
    let contents = shared.contents(known);
    let value = json!({ "files": report.files, "notes": report.notes, "contents": contents });
    let text = format!("Wrote {}\n{}", file.display(), list(&contents));
    print(cli, &value, &text)
}

pub fn import(
    cli: &Cli,
    session: &mut Session,
    file: &Path,
    place: &Spot,
    replace: bool,
    at: &Where,
) -> Result<(), Problem> {
    let found = session.locate_whole(place, at)?;
    let read = share::read(file)?;
    let offer = Offer::get(session)?;
    let known = offer.known();
    let placed = read.shared.place(
        &session.profiles[found.profile],
        &at_of(session, &found),
        &to_shared(&found.spot)?,
        &deck(session),
        known,
        replace,
    );
    let placed = placed.map_err(|refused| match refused {
        Refused::Taken(spots) => {
            let spots = spots.into_iter().map(|spot| from_shared(spot).to_string());
            let spots: Vec<String> = spots.collect();
            let spots = spots.join(", ");
            format!("there is something on {spots} already, --replace takes it away")
        }
        Refused::Unfit(text) => text,
    })?;
    let places: Vec<String> = placed
        .spots
        .iter()
        .map(|spot| from_shared(*spot).to_string())
        .collect();
    session.save(placed.profile)?;
    let missing = read.shared.missing(known);
    let contents = read.shared.contents(known);
    let mut all = [read.notes, placed.notes].concat();
    all.extend(missing_notes(&missing));
    notes(cli, &all);
    let value = json!({
        "places": places,
        "notes": all,
        "missing": missing,
        "contents": contents,
    });
    let text = format!("Added {}\n{}", places.join(", "), list(&contents));
    print(cli, &value, &text)
}
