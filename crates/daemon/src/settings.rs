// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The file with the settings of the daemon.

use std::path::Path;

use usrdeck_core::closed::Closed;
use usrdeck_core::file::Problem;
use usrdeck_core::file::kinds::SETTINGS;
use usrdeck_core::ipc::{RATES, SLOW_RATES, Settings};
use usrdeck_core::notice::{self, Notices};
use usrdeck_core::paths;
use usrdeck_core::signal::SECONDS;
use usrdeck_core::standby::{LONGEST, NEVER, Standby};

use crate::store::keep_aside;

const LIMITS: std::ops::RangeInclusive<u8> = 20..=100;
const LONGEST_FONT: usize = 200;

pub fn load(path: &Path) -> Settings {
    match SETTINGS.load::<Settings>(path) {
        Ok(mut settings) => {
            if let Err(problem) = check(&settings) {
                eprintln!("usrdeckd: {}: {problem}", path.display());
                repair(&mut settings);
            }
            settings
        }
        Err(problem) => {
            report(path, &problem);
            Settings::default()
        }
    }
}

/// Says why a file cannot be used, and puts it aside if it is broken.
pub fn report(path: &Path, problem: &Problem) {
    if *problem != Problem::Missing {
        eprintln!("usrdeckd: {}: {problem}", path.display());
    }
    if matches!(problem, Problem::Broken(_)) {
        keep_aside(path);
    }
}

pub fn save(path: &Path, settings: &Settings) -> Result<(), String> {
    SETTINGS
        .save(path, settings)
        .map_err(|error| format!("cannot save {}: {error}", path.display()))
}

pub fn check(settings: &Settings) -> Result<(), String> {
    if let Some(color) = settings.accent.as_ref().filter(|color| !is_color(color)) {
        return Err(format!(
            "{color} is not a color such as #4a9c6d for the accent"
        ));
    }
    let effect = settings.effect_color.as_ref();
    if let Some(color) = effect.filter(|color| !is_color(color)) {
        return Err(format!(
            "{color} is not a color such as #4a9c6d for the effects"
        ));
    }
    let rate = settings.pictures_per_second;
    if !RATES.contains(&rate) {
        let rates = RATES.map(|rate| rate.to_string()).join(", ");
        return Err(format!("{rate} pictures per second is not one of {rates}"));
    }
    let slow = settings.slow_rate;
    if !SLOW_RATES.contains(&slow) {
        let rates = SLOW_RATES.map(|rate| rate.to_string()).join(", ");
        return Err(format!(
            "{slow} pictures per second when busy is not one of {rates}"
        ));
    }
    for seconds in [settings.time_signal_before, settings.time_signal_after] {
        if !SECONDS.contains(&seconds) {
            return Err(format!(
                "{seconds} seconds for the time is not from {} to {}",
                SECONDS.start(),
                SECONDS.end()
            ));
        }
    }
    if !LIMITS.contains(&settings.busy_limit) {
        return Err(format!(
            "{} % is not a limit from {} to {} %",
            settings.busy_limit,
            LIMITS.start(),
            LIMITS.end()
        ));
    }
    let own = settings.decks.values();
    let own = own.filter_map(|deck| deck.standby.as_ref());
    for standby in own.chain([&settings.standby]) {
        check_standby(standby)?;
    }
    let own = settings.decks.values();
    let own = own.filter_map(|deck| deck.closed.as_ref());
    for closed in own.chain([&settings.closed]) {
        check_closed(closed)?;
    }
    check_notices(&settings.notices)?;
    let own = settings.decks.values().map(|deck| &deck.font);
    let mut fonts = own.chain([&settings.font]).flatten();
    if fonts.any(|font| font.trim().is_empty() || font.len() > LONGEST_FONT) {
        return Err("the name of a font is empty or too long".into());
    }
    Ok(())
}

fn check_standby(standby: &Standby) -> Result<(), String> {
    if !(NEVER..=LONGEST).contains(&standby.minutes) {
        let minutes = standby.minutes;
        return Err(format!(
            "standby after {minutes} minutes is not from {NEVER} to {LONGEST}"
        ));
    }
    if standby.brightness > 100 {
        return Err(format!(
            "a brightness of {} % in standby is not from 0 to 100 %",
            standby.brightness
        ));
    }
    Ok(())
}

pub fn check_closed(closed: &Closed) -> Result<(), String> {
    if let Some(brightness) = closed.brightness.filter(|percent| *percent > 100) {
        return Err(format!(
            "a brightness of {brightness} % while closed is not from 0 to 100 %"
        ));
    }
    let picture = closed.picture.as_ref();
    if let Some(name) = picture.filter(|name| paths::picture(name).is_none()) {
        return Err(format!("{name} is not a picture that usrdeck keeps"));
    }
    Ok(())
}

fn check_notices(notices: &Notices) -> Result<(), String> {
    let seconds = notices.seconds;
    if !notice::SECONDS.contains(&seconds) {
        return Err(format!("a notification cannot stay for {seconds} seconds"));
    }
    let is_long = |name: &String| name.chars().count() > notice::LONGEST_APP;
    if notices.without.len() > notice::MOST_APPS || notices.without.iter().any(is_long) {
        return Err("the list of apps without notifications is too long".into());
    }
    Ok(())
}

/// Keeps what is fine of a file that somebody changed by hand.
fn repair(settings: &mut Settings) {
    let good = Settings::default();
    for color in [&mut settings.accent, &mut settings.effect_color] {
        color.take_if(|color| !is_color(color));
    }
    if !RATES.contains(&settings.pictures_per_second) {
        settings.pictures_per_second = good.pictures_per_second;
    }
    if !LIMITS.contains(&settings.busy_limit) {
        settings.busy_limit = good.busy_limit;
    }
    if !SLOW_RATES.contains(&settings.slow_rate) {
        settings.slow_rate = good.slow_rate;
    }
    for seconds in [
        &mut settings.time_signal_before,
        &mut settings.time_signal_after,
    ] {
        *seconds = (*seconds).clamp(*SECONDS.start(), *SECONDS.end());
    }
    let own = settings.decks.values_mut();
    let own = own.filter_map(|deck| deck.standby.as_mut());
    for standby in own.chain([&mut settings.standby]) {
        standby.minutes = standby.minutes.min(LONGEST);
        standby.brightness = standby.brightness.min(100);
    }
    let own = settings.decks.values_mut();
    let own = own.filter_map(|deck| deck.closed.as_mut());
    for closed in own.chain([&mut settings.closed]) {
        closed.brightness = closed.brightness.map(|percent| percent.min(100));
        closed
            .picture
            .take_if(|name| paths::picture(name).is_none());
    }
    if check_notices(&settings.notices).is_err() {
        let (first, last) = (notice::SECONDS.start(), notice::SECONDS.end());
        settings.notices.seconds = settings.notices.seconds.clamp(*first, *last);
        settings.notices.without.truncate(notice::MOST_APPS);
        let is_short = |name: &String| name.chars().count() <= notice::LONGEST_APP;
        settings.notices.without.retain(is_short);
    }
    if check(settings).is_err() {
        settings.font = None;
        settings.decks.clear();
    }
}

fn is_color(text: &str) -> bool {
    text.strip_prefix('#').is_some_and(|digits| {
        digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;
    use std::fs;
    use usrdeck_core::closed::ClosedShows;

    #[test]
    fn a_broken_file_is_kept_aside() {
        let folder = Folder::new();
        let path = folder.0.join("daemon.json");
        assert_eq!(load(&path), Settings::default());
        let settings = Settings {
            accent: Some("#Ff8800".into()),
            tray: false,
            ..Settings::default()
        };
        save(&path, &settings).unwrap();
        assert_eq!(load(&path), settings);

        fs::write(&path, "nothing").unwrap();
        assert_eq!(load(&path), Settings::default());
        assert!(!path.exists());
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
    }

    #[test]
    fn a_newer_file_is_not_replaced() {
        let folder = Folder::new();
        let path = folder.0.join("daemon.json");
        let newer = r#"{"format":99,"app":"99-rwx","accent":["red"]}"#;
        fs::write(&path, newer).unwrap();
        assert_eq!(load(&path), Settings::default());
        let error = save(&path, &Settings::default()).unwrap_err();
        assert!(error.contains("newer version of usrdeck, 99-rwx"));
        assert_eq!(fs::read_to_string(&path).unwrap(), newer);
    }

    #[test]
    fn a_wrong_value_does_not_cost_the_others() {
        let folder = Folder::new();
        let path = folder.0.join("daemon.json");
        let text = r#"{"tray":false,"pictures_per_second":25,"busy_limit":5,"slow_rate":0,"time_signal_before":90,"font":"Hack",
            "closed":{"shows":"last","brightness":200,"picture":"/etc/passwd"}}"#;
        fs::write(&path, text).unwrap();
        let expected = Settings {
            tray: false,
            font: Some("Hack".into()),
            time_signal_before: 60,
            closed: Closed {
                shows: ClosedShows::Last,
                picture: None,
                brightness: Some(100),
            },
            ..Settings::default()
        };
        assert_eq!(load(&path), expected);
        let wrong = |change: fn(&mut Settings)| {
            let mut settings = Settings::default();
            change(&mut settings);
            check(&settings).is_err()
        };
        assert!(wrong(|settings| settings.pictures_per_second = 0));
        assert!(wrong(|settings| settings.busy_limit = 101));
        assert!(wrong(|settings| settings.slow_rate = 0));
        assert!(wrong(|settings| settings.time_signal_after = 0));
        assert!(!wrong(|settings| settings.slow_rate = 20));
        assert!(wrong(|settings| settings.font = Some(" ".into())));
        assert!(!wrong(|settings| settings.busy_limit = 20));
        assert!(wrong(|settings| settings.closed.brightness = Some(101)));
        assert!(wrong(
            |settings| settings.closed.picture = Some("cat.png".into())
        ));
        assert!(wrong(|settings| settings.standby.minutes = LONGEST + 1));
        assert!(!wrong(|settings| settings.standby.minutes = NEVER));
        assert!(wrong(|settings| settings.standby.brightness = 101));
    }

    #[test]
    fn an_accent_is_a_color() {
        for (text, is_good) in [
            ("#4a9c6d", true),
            ("red", false),
            ("#fff", false),
            ("", false),
        ] {
            let settings = Settings {
                accent: Some(text.into()),
                ..Settings::default()
            };
            assert_eq!(check(&settings).is_ok(), is_good, "{text}");
            let settings = Settings {
                effect_color: Some(text.into()),
                ..Settings::default()
            };
            assert_eq!(check(&settings).is_ok(), is_good, "{text}");
        }
    }
}
