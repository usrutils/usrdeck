// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The settings of the daemon by name. The names come from the settings themselves, so new ones
//! are here without a change.

use std::path::Path;

use serde_json::{Map, Value};
use usrdeck_core::ipc::{Call, RATES, SLOW_RATES, Settings};
use usrdeck_core::model::Profile;
use usrdeck_core::signal::SECONDS;
use usrdeck_core::standby::{LONGEST, NEVER};
use usrdeck_pictures::Store;

use crate::cli::{Cli, SettingsCommand};
use crate::client::Client;
use crate::session::find;
use crate::values::{color, plain, switch};
use crate::{Problem, json, print};

/// Names such as `units.temperature` with their values, sorted.
fn flat(settings: &Value) -> Vec<(String, Value)> {
    fn walk(value: &Value, path: &str, all: &mut Vec<(String, Value)>) {
        match value {
            Value::Object(fields) if !fields.is_empty() => {
                for (name, value) in fields {
                    let dot = if path.is_empty() { "" } else { "." };
                    walk(value, &format!("{path}{dot}{name}"), all);
                }
            }
            value => all.push((path.into(), value.clone())),
        }
    }
    let mut all = Vec::new();
    walk(settings, "", &mut all);
    all.sort_by(|one, other| one.0.cmp(&other.0));
    all
}

pub fn names() -> Vec<String> {
    let default = serde_json::to_value(Settings::default()).unwrap_or_default();
    flat(&default).into_iter().map(|(name, _)| name).collect()
}

fn put(settings: &mut Value, name: &str, value: Value) {
    let mut place = settings;
    for part in name.split('.') {
        if !place.is_object() {
            *place = Value::Object(Map::new());
        }
        place = &mut place[part];
    }
    *place = value;
}

/// As the font is called on this computer, in any case.
pub fn font_name(client: &mut Client, wanted: &str) -> Result<String, Problem> {
    let fonts: Vec<String> = client.get(Call::Fonts)?;
    let mut all = fonts.into_iter();
    all.find(|font| font.to_lowercase() == wanted.to_lowercase())
        .ok_or_else(|| format!("there is no font {wanted}, see usrdeckctl fonts").into())
}

fn profile_id(client: &mut Client, wanted: &str) -> Result<String, Problem> {
    let profiles: Vec<Profile> = client.get(Call::Profiles)?;
    let found = find(&profiles, wanted, "profile", |profile| {
        (&profile.id, &profile.name)
    });
    Ok(found?.id.clone())
}

/// Limits that the types do not have.
fn check(settings: &Settings) -> Result<(), String> {
    if !RATES.contains(&settings.pictures_per_second) {
        let rates = RATES.map(|rate| rate.to_string()).join(", ");
        return Err(format!("pictures_per_second takes {rates}"));
    }
    if !SLOW_RATES.contains(&settings.slow_rate) {
        let rates = SLOW_RATES.map(|rate| rate.to_string()).join(", ");
        return Err(format!("slow_rate takes {rates}"));
    }
    if !(20..=100).contains(&settings.busy_limit) {
        return Err("busy_limit takes 20 to 100".into());
    }
    for (name, seconds) in [
        ("time_signal_before", settings.time_signal_before),
        ("time_signal_after", settings.time_signal_after),
    ] {
        if !SECONDS.contains(&seconds) {
            return Err(format!("{name} takes 1 to {} seconds", SECONDS.end()));
        }
    }
    let own = settings.decks.values();
    let own = own.filter_map(|deck| deck.standby.as_ref());
    for standby in own.chain([&settings.standby]) {
        if !(NEVER..=LONGEST).contains(&standby.minutes) {
            return Err(format!("standby.minutes takes 1 to {LONGEST}, or never"));
        }
        if standby.brightness > 100 {
            return Err("standby.brightness takes 0 to 100".into());
        }
    }
    let own = settings.decks.values();
    let own = own.filter_map(|deck| deck.closed.as_ref());
    for closed in own.chain([&settings.closed]) {
        if closed.brightness.is_some_and(|percent| percent > 100) {
            return Err("closed.brightness takes 0 to 100".into());
        }
    }
    Ok(())
}

/// What a deck can have for itself as a whole.
const GROUPS: [&str; 2] = ["standby", "closed"];

/// `decks.AB1.standby.minutes` becomes `decks.AB1.standby`, `standby` and `standby.minutes`.
fn group_of_deck(name: &str) -> Option<(&str, &str, &str)> {
    let (deck, rest) = name.strip_prefix("decks.")?.split_once('.')?;
    let group = rest.split_once('.').map_or(rest, |(group, _)| group);
    let end = "decks..".len() + deck.len() + group.len();
    GROUPS.contains(&group).then(|| (&name[..end], group, rest))
}

fn known(name: &str) -> Result<String, String> {
    if let Some((own, group, rest)) = group_of_deck(name) {
        if rest == group {
            return Ok(name.into());
        }
        let own = own.strip_suffix(group).unwrap_or(own);
        return Ok(format!("{own}{}", known(rest)?));
    }
    // Settings of one deck, by its serial number.
    if name.starts_with("decks.") && name.ends_with(".font") && name.split('.').count() == 3 {
        return Ok(name.into());
    }
    let plain = |name: &str| name.to_lowercase().replace('-', "_");
    let names = names();
    let found = names.iter().find(|known| plain(known) == plain(name));
    found
        .cloned()
        .ok_or_else(|| format!("there is no setting {name}. There are {}", names.join(", ")))
}

/// A picture that is there already, or a file that becomes one.
fn picture_name(value: &str) -> Result<String, Problem> {
    let store = Store::default();
    if store.path(value).is_some() {
        return Ok(value.into());
    }
    Ok(store.add_file(Path::new(value))?)
}

/// The first reading of the text that the settings accept.
fn set(settings: &Settings, name: &str, text: &str) -> Result<Settings, String> {
    let default = serde_json::to_value(Settings::default()).unwrap_or_default();
    let common = group_of_deck(name).map_or(name, |(.., rest)| rest);
    let default = flat(&default)
        .into_iter()
        .find(|(known, _)| known == common);
    let is_switch = default.is_some_and(|(_, value)| value.is_boolean());
    let is_color = name.ends_with("accent") || name.ends_with("color");
    let is_never = name.ends_with("standby.minutes") && text == "never";
    let values = if is_never {
        vec![NEVER.into()]
    } else if is_switch {
        let value = switch(text).ok_or_else(|| format!("{name} takes on or off, not {text}"))?;
        vec![value.into()]
    } else if is_color {
        let color = color(text);
        vec![
            color
                .ok_or_else(|| format!("{name} takes a color such as #3fd15f, not {text}"))?
                .into(),
        ]
    } else {
        let number = serde_json::from_str::<Value>(text).ok();
        let text = Value::from(text);
        number
            .filter(Value::is_number)
            .into_iter()
            .chain([text])
            .collect()
    };
    let mut problem = String::new();
    for value in values {
        let mut changed = serde_json::to_value(settings).map_err(|error| error.to_string())?;
        if let Some((own, group, _)) = group_of_deck(name)
            && changed
                .pointer(&format!("/{}", own.replace('.', "/")))
                .is_none()
        {
            // Only this one is different from the other decks.
            let common = changed[group].clone();
            put(&mut changed, own, common);
        }
        put(&mut changed, name, value);
        match serde_json::from_value(changed) {
            Ok(settings) => return check(&settings).map(|()| settings),
            // serde lists the allowed values.
            Err(error) => problem = format!("{name}: {error}"),
        }
    }
    Err(problem)
}

pub fn settings(cli: &Cli, client: &mut Client, command: &SettingsCommand) -> Result<(), Problem> {
    let settings: Settings = client.get(Call::Settings)?;
    let value = json(&settings)?;
    let all = flat(&value);
    match command {
        SettingsCommand::List => {
            let width = all.iter().map(|(name, _)| name.len()).max().unwrap_or(0);
            let lines = all
                .iter()
                .map(|(name, value)| format!("{name:<width$}  {}", plain(value)));
            let text: Vec<_> = lines.collect();
            print(cli, &value, &text.join("\n"))
        }
        SettingsCommand::Get { name } => {
            let name = known(name)?;
            let value = all.iter().find(|(own, _)| *own == name);
            let value = value.map_or(Value::Null, |(_, value)| value.clone());
            print(cli, &json!({ (name.as_str()): value }), &plain(&value))
        }
        SettingsCommand::Set { name, value } => {
            let name = known(name)?;
            let is_font = name == "font" || name.ends_with(".font");
            let value = if is_font {
                &font_name(client, value)?
            } else if name.ends_with("standby.profile") {
                &profile_id(client, value)?
            } else if name.ends_with("closed.picture") {
                &picture_name(value)?
            } else {
                value
            };
            let settings = set(&settings, &name, value)?;
            crate::done(cli, client, Call::SaveSettings(settings))
        }
        SettingsCommand::Reset { name } => {
            let name = known(name)?;
            let default = flat(&json(Settings::default())?);
            let common = group_of_deck(&name).map_or(name.as_str(), |(.., rest)| rest);
            let is_whole = GROUPS.contains(&common);
            let default = default
                .into_iter()
                .find(|(own, _)| *own == common && !is_whole);
            let mut changed = value;
            put(
                &mut changed,
                &name,
                default.map_or(Value::Null, |(_, value)| value),
            );
            let settings: Settings = serde_json::from_value(changed)
                .map_err(|error| Problem::Failed(error.to_string()))?;
            crate::done(cli, client, Call::SaveSettings(settings))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use usrdeck_core::closed::ClosedShows;
    use usrdeck_core::effect::Effect;

    #[test]
    fn a_deck_with_its_own_standby_starts_with_the_common_one() {
        let mut settings = Settings::default();
        settings.standby.on = true;
        settings.standby.brightness = 5;
        let name = known("decks.AB1.standby.Minutes").unwrap();
        let settings = set(&settings, &name, "30").unwrap();
        let settings = set(&settings, "decks.AB1.standby.on", "off").unwrap();
        let own = settings.decks["AB1"].standby.as_ref().unwrap();
        assert_eq!((own.on, own.minutes, own.brightness), (false, 30, 5));
        assert_eq!(settings.standby.minutes, 10);
    }

    #[test]
    fn values_are_checked() {
        let settings = Settings::default();
        let set = |name: &str, text: &str| set(&settings, &known(name).unwrap(), text);
        assert!(!set("tray", "off").unwrap().tray);
        assert!(set("tray", "maybe").is_err());
        let accent = set("accent", "#F0A").unwrap().accent;
        assert_eq!(accent.as_deref(), Some("#ff00aa"));
        assert!(set("accent", "red").is_err());
        let changed = set("units.temperature", "celsius").unwrap();
        assert_eq!(json(&changed).unwrap()["units"]["temperature"], "celsius");
        let error = set("units.temperature", "kelvin").unwrap_err();
        assert!(error.contains("fahrenheit"), "{error}");
        assert!(set("slow-when-busy", "on").unwrap().slow_when_busy);
        assert!(set("pictures_per_second", "17").is_err());
        assert_eq!(set("busy_limit", "70").unwrap().busy_limit, 70);
        assert!(set("busy_limit", "5").is_err());
        assert!(set("busy_limit", "x").is_err());
        assert_eq!(set("slow-rate", "10").unwrap().slow_rate, 10);
        assert!(set("slow_rate", "0").is_err());
        let changed = set("time_signal", "quarter").unwrap();
        assert_eq!(changed.time_signal.minutes(), Some(15));
        let changed = set("time-signal-before", "20").unwrap();
        assert_eq!(changed.time_signal_before, 20);
        assert!(set("time_signal_after", "0").is_err());
        assert!(set("time_signal_after", "61").is_err());
        let changed = set("dial-effect", "glow").unwrap();
        assert_eq!(changed.dial_effect, Effect::Glow);
        assert!(set("effect_color", "red").is_err());
        let error = set("time-signal", "often").unwrap_err();
        assert!(error.contains("half-hour"), "{error}");
        let decks = set("decks.AB1.font", "Inter").unwrap().decks;
        assert_eq!(decks["AB1"].font.as_deref(), Some("Inter"));
        let closed = set("decks.AB1.closed.Shows", "black").unwrap();
        let own = closed.decks["AB1"].closed.as_ref().unwrap();
        assert_eq!(own.shows, ClosedShows::Black);
        assert_eq!(closed.closed.shows, ClosedShows::Logo);
        let closed = set("closed.brightness", "20").unwrap().closed;
        assert_eq!(closed.brightness, Some(20));
        assert!(set("closed.brightness", "101").is_err());
        let error = set("closed.shows", "video").unwrap_err();
        assert!(error.contains("picture"), "{error}");
        assert!(set("standby.on", "on").unwrap().standby.on);
        assert!(set("standby.minutes", "1441").is_err());
        assert_eq!(
            set("standby.minutes", "never").unwrap().standby.minutes,
            NEVER
        );
        assert!(set("standby.brightness", "101").is_err());
        assert!(known("nothing").is_err());
        assert!(known("decks.AB1.standby.nothing").is_err());
        assert_eq!(known("Units.Data").unwrap(), "units.data");
    }
}
