// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! All kinds of files, and how to get from an old format to the next. To change what is in a
//! file: raise its number, add a step at the end of its list, and put a file of the old format
//! into `crates/core/tests/files`.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::Kind;
use crate::{model, stats};

/// Of the list of pictures, which is in SQLite and has it as `user_version`.
pub const PICTURES: u32 = 1;

pub const PROFILE: Kind =
    Kind::new(model::FORMAT, &[same, same, same, same, same]).with_own_format();
/// `.usrdeckprofile`, a profile to pass on.
pub const EXPORT: Kind = Kind::new(1, &[same]);
/// `.usrdeckitem`, a part of a page to pass on. It has had a format from the beginning.
pub const ITEM: Kind = Kind::new(1, &[|_| Err("it has no format".into())]);
/// One year.
pub const STATISTICS: Kind = Kind::new(stats::FORMAT, &[same])
    .with_own_format()
    .private()
    .compact();
/// `daemon.json` in the config folder.
pub const SETTINGS: Kind = Kind::new(3, &[same, same, same]);
/// `editor.toml`
pub const EDITOR: Kind = Kind::new(1, &[same]);
/// `daemon.json` in the state folder.
pub const STATE: Kind = Kind::new(1, &[several_decks]);
/// `grants.json`. It always had a format, so without one it says nothing.
pub const GRANTS: Kind = Kind::new(1, &[|_| Err("it has no format".into())]).private();
/// `routine-grants.json`. A file of its own, so that an older usrdeck can still read the others.
pub const ROUTINE_GRANTS: Kind = Kind::new(1, &[|_| Err("it has no format".into())]).private();
/// `routines.json`. The steps can have addresses and passwords in them.
pub const ROUTINES: Kind = Kind::new(1, &[same]).private();
/// `plugins.json`, about the plugins that come with usrdeck.
pub const BUNDLED: Kind = Kind::new(1, &[same]);
/// `plugin-browser.json` in the config folder: whether it is on, and its source.
pub const BROWSER: Kind = Kind::new(1, &[|_| Err("it has no format".into())]);
/// `plugin-list.json`, the last list of the plugin browser.
pub const PLUGIN_LIST: Kind = Kind::new(1, &[|_| Err("it has no format".into())]).compact();
/// `plugin-origins.json`: where the plugins came from that somebody installed with the browser.
pub const ORIGINS: Kind = Kind::new(1, &[|_| Err("it has no format".into())]);
/// `plugin-folders.json`: what is in the folders that usrdeck wrote for them.
pub const FOLDERS: Kind = Kind::new(1, &[same]);
/// What a plugin for Stream Deck keeps for itself, see `Values`. It can have passwords in it.
pub const PLUGIN: Kind = Kind::new(1, &[into_values]).with_free_names().private();
/// What the page of a widget keeps for itself, see `Values`.
pub const PAGE: Kind = Kind::new(1, &[into_values]).with_free_names().compact();
/// The sign-in of Discord.
pub const SIGN_IN: Kind = Kind::new(2, &[same, same]).private();
/// Names for the choices in the settings, see `List`.
pub const NAMES: Kind = Kind::new(1, &[into_list]);
/// The same with names of people.
pub const PRIVATE_NAMES: Kind = Kind::new(1, &[into_list]).private();
/// The last weather of a few places, for a start without a network. It says where they are.
pub const WEATHER: Kind = Kind::new(1, &[same]).private().compact();
/// `pack.json` of an icon pack.
pub const PACK: Kind = Kind::new(1, &[same]);

/// Values and labels.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    pub list: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Values {
    pub values: Map<String, Value>,
}

/// Only the format was missing.
fn same(content: Value) -> Result<Value, String> {
    Ok(content)
}

fn into_list(list: Value) -> Result<Value, String> {
    Ok(json!({"list": list}))
}

fn into_values(values: Value) -> Result<Value, String> {
    Ok(json!({"values": values}))
}

/// Before there could be several decks, the file was about one, without its name.
fn several_decks(content: Value) -> Result<Value, String> {
    if content.get("profile").is_some() {
        return Ok(json!({"decks": {"": content}}));
    }
    Ok(content)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::closed::Closed;
    use crate::effect::Effect;
    use crate::ipc::Settings;
    use crate::signal::TimeSignal;
    use serde::de::DeserializeOwned;

    fn old<T: DeserializeOwned>(kind: &Kind, name: &str) -> T {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/files/");
        kind.load(&std::path::Path::new(path).join(name)).unwrap()
    }

    #[test]
    fn profiles() {
        let profile: model::Profile = old(&PROFILE, "profile-0.json");
        assert_eq!((profile.format, profile.name.as_str()), (5, "Games"));
        assert_eq!(profile, old(&PROFILE, "profile-1.json"));
        let linked: model::Profile = old(&PROFILE, "profile-2.json");
        assert_eq!(linked.pages[0].keys[&0].links, [model::Link::Dial(2)]);
        assert_eq!(linked.pages[0].shows[0].time_of(1), Some(20));
        let blocks: model::Profile = old(&PROFILE, "profile-3.json");
        let block = &blocks.pages[0].blocks[0];
        assert_eq!(block.choose(|test| Some(test.id == "t2")), Some(0));
        assert_eq!(block.otherwise(), Some(1));
        let mut held = blocks.pages[0].dials[&0].extras_for(model::Gesture::TurnPressed);
        assert_eq!(held.next().unwrap().id, "d2");
        let newest: model::Profile = old(&PROFILE, "profile-4.json");
        assert_eq!(newest.pages[0].keys[&0].look.effect, Some(Effect::Sparks));
        let newest: model::Profile = old(&PROFILE, "profile-5.json");
        let mut twice = newest.pages[0].keys[&0].extras_for(model::Gesture::PressTwice);
        assert_eq!(twice.next().unwrap().id, "k2");
        let text = PROFILE.to_text(&profile).unwrap();
        assert_eq!(text.matches("\"format\"").count(), 1);
        assert_eq!(PROFILE.parse(text.as_bytes()), Ok(profile));
    }

    #[test]
    fn exports() {
        let export: Value = old(&EXPORT, "export-0.usrdeckprofile");
        let profile: model::Profile = PROFILE.open(export["profile"].clone()).unwrap();
        assert_eq!(
            profile.pages[0].keys[&0].look.title.as_deref(),
            Some("Hello")
        );
    }

    #[test]
    fn items() {
        let shared: Value = old(&ITEM, "item-1.usrdeckitem");
        let profile: model::Profile = PROFILE.open(shared["profile"].clone()).unwrap();
        assert_eq!(profile.pages[0].shows[0].slides.len(), 2);
        assert!(ITEM.parse::<Value>(br#"{"kind":"usrdeck-item"}"#).is_err());
    }

    #[test]
    fn statistics() {
        let year: stats::Year = old(&STATISTICS, "statistics-0.json");
        assert_eq!((year.format, year.year), (1, 2026));
        assert_eq!(year.days["03-31"].key_presses(), 5);
        assert_eq!(year, old(&STATISTICS, "statistics-1.json"));
        let text = STATISTICS.to_text(&year).unwrap();
        assert_eq!(STATISTICS.parse(text.as_bytes()), Ok(year));
    }

    #[test]
    fn settings() {
        let settings: Settings = old(&SETTINGS, "settings-0.json");
        assert_eq!(settings.accent.as_deref(), Some("#ff8800"));
        assert!(!settings.tray);
        assert_eq!(settings.time_signal, TimeSignal::Off);
        assert_eq!(settings, old(&SETTINGS, "settings-1.json"));
        let newest: Settings = old(&SETTINGS, "settings-2.json");
        assert_eq!(newest.time_signal, TimeSignal::HalfHour);
        assert_eq!(newest.dial_effect, Effect::Glow);
        assert!(!newest.standby.on);
        let newest: Settings = old(&SETTINGS, "settings-3.json");
        assert!(newest.standby.on && newest.standby.minutes == 5);
        assert_eq!(newest.decks["A1"].standby.as_ref().unwrap().brightness, 5);
        assert!(!settings.standby.on);
        assert_eq!(settings.closed, Closed::default());
        let text = SETTINGS.to_text(&settings).unwrap();
        assert_eq!(SETTINGS.parse(text.as_bytes()), Ok(settings));
    }

    #[test]
    fn state() {
        let one: Value = old(&STATE, "state-0-one-deck.json");
        assert_eq!(one["decks"][""]["profile"], "games");
        assert_eq!(one["decks"][""]["brightness"], 55);
        let several: Value = old(&STATE, "state-0.json");
        assert_eq!(several["decks"]["A1"]["pages"]["games"], "two");
    }

    #[test]
    fn grants() {
        let grants: Value = old(&GRANTS, "grants-1.json");
        assert!(grants["items"]["a"]["hash"].is_string());
        assert!(GRANTS.parse::<Value>(br#"{"items":{}}"#).is_err());
    }

    #[test]
    fn plugin_browser() {
        let browser: Value = old(&BROWSER, "plugin-browser-1.json");
        assert_eq!(browser["enabled"], true);
        let list: Value = old(&PLUGIN_LIST, "plugin-list-1.json");
        assert_eq!(list["index"]["format"], 1);
        let origins: Value = old(&ORIGINS, "plugin-origins-1.json");
        assert_eq!(origins["origins"]["moon"]["version"], "1.0");
    }

    #[test]
    fn bundled_plugins() {
        let kept: Value = old(&BUNDLED, "plugins-0.json");
        assert_eq!(kept["removed"][0], "spotify");
    }

    #[test]
    fn folders_of_plugins() {
        let folders: Value = old(&FOLDERS, "plugin-folders-1.json");
        assert_eq!(folders["written"]["spotify"], "0011");
    }

    #[test]
    fn values_of_others() {
        let plugin: Values = old(&PLUGIN, "plugin-0.json");
        assert_eq!(plugin.values["address"], "http://192.0.2.1");
        // The page used the name `format` for itself.
        let page: Values = old(&PAGE, "page-0.json");
        assert_eq!(page.values["format"], 24);
    }

    #[test]
    fn routines() {
        let all: crate::routine::Routines = old(&ROUTINES, "routines-1.json");
        assert_eq!(all.routines[0].name, "Evening");
        assert_eq!(all.routines[0].check(), Ok(()));
    }

    #[test]
    fn sign_in() {
        let token: Value = old(&SIGN_IN, "sign-in-0.json");
        assert_eq!(token["application"], "123");
        assert_eq!(token, old::<Value>(&SIGN_IN, "sign-in-1.json"));
    }

    #[test]
    fn names() {
        let list: List = old(&NAMES, "names-0.json");
        let expected = ("firefox".to_string(), "Firefox".to_string());
        assert_eq!(list.list[0], expected);
        assert_eq!(list, old(&PRIVATE_NAMES, "names-0.json"));
        let text = NAMES.to_text(&list).unwrap();
        assert_eq!(NAMES.parse(text.as_bytes()), Ok(list));
    }

    #[test]
    fn weather() {
        let kept: Value = old(&WEATHER, "weather-1.json");
        assert_eq!(kept["places"]["0.00 0.00"]["zone"], "Etc/UTC");
    }

    #[test]
    fn packs() {
        let pack: Value = old(&PACK, "pack-0.json");
        assert_eq!(pack["name"], "Mine");
    }
}
