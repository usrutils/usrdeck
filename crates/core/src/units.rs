// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! In which units people read temperatures, distances, sizes, wind and rain, and how they write
//! the time.
//! Without a choice it follows the locale of the system: `LC_…` on Linux, and the regional format in
//! the settings of Windows.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Temperature {
    /// Like the locale. `Units::resolve` replaces it.
    #[default]
    System,
    Celsius,
    Fahrenheit,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Distance {
    #[default]
    System,
    Km,
    Miles,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Data {
    /// GiB, as the size of memory is counted. No locale says anything about it.
    #[default]
    System,
    /// Steps of 1000: kB, MB, GB.
    Gb,
    /// Steps of 1024: KiB, MiB, GiB.
    Gib,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Wind {
    /// Kilometers or miles per hour, like the distance.
    #[default]
    System,
    Kmh,
    Mph,
    /// Meters per second.
    Ms,
    Knots,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Rain {
    #[default]
    System,
    Mm,
    Inch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Units {
    pub temperature: Temperature,
    pub distance: Distance,
    pub data: Data,
    pub wind: Wind,
    pub rain: Rain,
}

/// How the time is written where the user lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeStyle {
    /// 1 to 12 with AM and PM.
    pub twelve: bool,
    /// Counted from Monday, which is 0.
    pub first_day: u8,
}

/// Countries by their code, as in the Unicode CLDR.
const FAHRENHEIT: &str = "US PR GU VI AS MP UM BS BZ KY LR PW FM MH";
const MILES: &str = "US PR GU VI AS MP UM GB IM JE GG LR MM";
const INCHES: &str = "US PR GU VI AS MP UM";
const TWELVE_HOURS: &str = "US PR GU VI AS MP UM AU NZ IN PK BD PH MY SG HK TW KR EG SA AE JO IQ \
    KW QA BH OM YE SY LY SD GR CY AL CO DO PA JM TT BS BZ KY";
const SUNDAY: &str = "US PR GU VI AS UM CA MX BR JP KR TW HK MO IN BD PK NP BT TH KH LA MM PH ID \
    SG IL SA YE ZA ZW BW KE ET MZ CO PE VE PY GT HN SV NI PA DO JM TT AG BS BZ DM PT MT";
const SATURDAY: &str = "EG DZ LY SD DJ SY JO IQ KW BH QA OM IR AF";

impl Units {
    /// Without `System`: what to show on this computer.
    pub fn resolve(self) -> Self {
        self.resolve_with(system::read)
    }

    fn resolve_with(self, read: impl Fn(&str) -> Option<String>) -> Self {
        let locale = locale("LC_MEASUREMENT", read);
        let is_in = |countries| is_in(&locale, countries);
        let distance = match self.distance {
            Distance::System if is_in(MILES) => Distance::Miles,
            Distance::System => Distance::Km,
            chosen => chosen,
        };
        Self {
            temperature: match self.temperature {
                Temperature::System if is_in(FAHRENHEIT) => Temperature::Fahrenheit,
                Temperature::System => Temperature::Celsius,
                chosen => chosen,
            },
            distance,
            data: match self.data {
                Data::System => Data::Gib,
                chosen => chosen,
            },
            wind: match self.wind {
                Wind::System if distance == Distance::Miles => Wind::Mph,
                Wind::System => Wind::Kmh,
                chosen => chosen,
            },
            rain: match self.rain {
                Rain::System if is_in(INCHES) => Rain::Inch,
                Rain::System => Rain::Mm,
                chosen => chosen,
            },
        }
    }
}

impl TimeStyle {
    pub fn system() -> Self {
        system::adjust(Self::with(system::read))
    }

    fn with(read: impl Fn(&str) -> Option<String>) -> Self {
        let locale = locale("LC_TIME", read);
        // Canada writes the time in the way of the language.
        let is_canada = is_in(&locale, "CA") && locale.starts_with("en");
        let first_day = if is_in(&locale, SUNDAY) {
            6
        } else if is_in(&locale, SATURDAY) {
            5
        } else {
            0
        };
        Self {
            twelve: is_canada || is_in(&locale, TWELVE_HOURS),
            first_day,
        }
    }
}

/// The language and country for numbers and dates, such as `de-DE`. `en` when nothing is set.
pub fn language() -> String {
    let locale = locale("LC_TIME", system::read);
    language_of(&locale)
}

fn language_of(locale: &str) -> String {
    let name = locale.split(['.', '@']).next().unwrap_or_default();
    let is_plain = |letter: char| letter.is_ascii_alphanumeric() || letter == '_' || letter == '-';
    match name {
        "" | "C" | "POSIX" => "en".into(),
        name if name.chars().all(is_plain) => name.replace('_', "-"),
        _ => "en".into(),
    }
}

#[cfg(not(windows))]
mod system {
    use super::TimeStyle;

    pub fn read(name: &str) -> Option<String> {
        std::env::var(name).ok()
    }

    pub fn adjust(style: TimeStyle) -> TimeStyle {
        style
    }
}

/// Programs on Windows do not look at `LC_TIME`. One regional format is for everything.
#[cfg(windows)]
mod system {
    use std::ptr::null;

    use windows_sys::Win32::Globalization::{
        GetLocaleInfoEx, GetUserDefaultLocaleName, LOCALE_IFIRSTDAYOFWEEK, LOCALE_STIMEFORMAT,
    };

    use super::TimeStyle;

    fn text(fill: impl Fn(*mut u16, i32) -> i32) -> Option<String> {
        let mut letters = [0_u16; 128];
        let length = fill(letters.as_mut_ptr(), letters.len() as i32);
        // The 0 at the end counts too.
        let length = usize::try_from(length - 1).ok()?;
        String::from_utf16(letters.get(..length)?).ok()
    }

    pub fn read(_: &str) -> Option<String> {
        // SAFETY: the length is the one of the buffer.
        text(|letters, length| unsafe { GetUserDefaultLocaleName(letters, length) })
    }

    /// People can change both without another region.
    pub fn adjust(style: TimeStyle) -> TimeStyle {
        // SAFETY: the length is the one of the buffer. No name stands for this user.
        let get = |what| {
            text(|letters, length| unsafe { GetLocaleInfoEx(null(), what, letters, length) })
        };
        with(style, get(LOCALE_STIMEFORMAT), get(LOCALE_IFIRSTDAYOFWEEK))
    }

    /// A format is like `HH:mm:ss` or `h:mm:ss tt`, with other text between `'`. 0 is Monday.
    fn with(style: TimeStyle, format: Option<String>, first_day: Option<String>) -> TimeStyle {
        let hour = format.and_then(|format| {
            let parts = format.split('\'').step_by(2);
            parts
                .flat_map(str::chars)
                .find(|letter| matches!(letter, 'h' | 'H'))
        });
        let first_day = first_day
            .and_then(|day| day.parse().ok())
            .filter(|day| *day < 7);
        TimeStyle {
            twelve: hour.map_or(style.twelve, |hour| hour == 'h'),
            first_day: first_day.unwrap_or(style.first_day),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_settings_of_windows_count() {
            assert!(read("").is_some_and(|name| name.contains('-')));
            let style = TimeStyle {
                twelve: false,
                first_day: 0,
            };
            let some = |text: &str| Some(text.to_owned());
            let new = with(style, some("'Hour' h:mm:ss tt"), some("6"));
            assert!(new.twelve && new.first_day == 6);
            assert!(!with(new, some("HH:mm:ss"), None).twelve);
            assert_eq!(with(new, None, some("9")).first_day, 6);
        }
    }
}

/// The locale for one purpose. An empty variable counts as none.
fn locale(name: &str, read: impl Fn(&str) -> Option<String>) -> String {
    let mut found = ["LC_ALL", name, "LANG"].into_iter().filter_map(read);
    found.find(|locale| !locale.is_empty()).unwrap_or_default()
}

/// `en_US.UTF-8` is in `US`. `C` is nowhere.
fn is_in(locale: &str, countries: &str) -> bool {
    let name = locale.split(['.', '@']).next().unwrap_or_default();
    let country = name.split(['_', '-']).nth(1);
    country.is_some_and(|country| {
        countries
            .split_whitespace()
            .any(|one| one.eq_ignore_ascii_case(country))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(set: &'static [(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        move |name| {
            let found = set.iter().find(|(key, _)| *key == name);
            found.map(|(_, value)| value.to_string())
        }
    }

    #[test]
    fn languages_are_written_as_in_the_web() {
        for (locale, language) in [
            ("de_DE.UTF-8", "de-DE"),
            ("ca_ES@valencia", "ca-ES"),
            ("C.UTF-8", "en"),
            ("", "en"),
        ] {
            assert_eq!(language_of(locale), language);
        }
    }

    #[test]
    fn units_of_several_places() {
        use {Distance::*, Rain::*, Temperature::*};
        for (locale, temperature, distance, rain) in [
            ("en_US.UTF-8", Fahrenheit, Miles, Inch),
            ("es_PR", Fahrenheit, Miles, Inch),
            ("en_GB.UTF-8", Celsius, Miles, Mm),
            ("en_BS", Fahrenheit, Km, Mm),
            ("de_DE@euro", Celsius, Km, Mm),
            ("en_CA.UTF-8", Celsius, Km, Mm),
            ("C.UTF-8", Celsius, Km, Mm),
            ("POSIX", Celsius, Km, Mm),
            ("en", Celsius, Km, Mm),
            ("", Celsius, Km, Mm),
        ] {
            let units = Units::default()
                .resolve_with(|name| (name == "LC_MEASUREMENT").then(|| locale.to_string()));
            let expected = Units {
                temperature,
                distance,
                data: Data::Gib,
                wind: match distance {
                    Miles => Wind::Mph,
                    _ => Wind::Kmh,
                },
                rain,
            };
            assert_eq!(units, expected, "{locale}");
        }
    }

    #[test]
    fn the_order_of_the_variables() {
        let miles = |set| {
            let units = Units::default().resolve_with(read(set));
            units.distance == Distance::Miles
        };
        assert!(!miles(&[("LANG", "en_US"), ("LC_MEASUREMENT", "de_DE")]));
        assert!(miles(&[("LANG", "en_US"), ("LC_MEASUREMENT", "")]));
        assert!(miles(&[("LC_ALL", "en_US"), ("LC_MEASUREMENT", "de_DE")]));
        assert!(!miles(&[("LC_ALL", "C"), ("LANG", "en_US")]));
        assert!(!miles(&[("LC_TIME", "en_US")]));
        assert!(!miles(&[]));
    }

    #[test]
    fn a_choice_wins() {
        let chosen = Units {
            temperature: Temperature::Celsius,
            distance: Distance::Km,
            data: Data::Gb,
            wind: Wind::Knots,
            rain: Rain::Mm,
        };
        assert_eq!(chosen.resolve_with(read(&[("LANG", "en_US")])), chosen);
        let text = serde_json::to_string(&chosen).unwrap();
        assert_eq!(
            text,
            r#"{"temperature":"celsius","distance":"km","data":"gb","wind":"knots","rain":"mm"}"#
        );
        assert_eq!(
            serde_json::from_str::<Units>("{}").unwrap(),
            Units::default()
        );
    }

    #[test]
    fn times_of_several_places() {
        for (locale, twelve, first_day) in [
            ("en_US.UTF-8", true, 6),
            ("de_DE.UTF-8", false, 0),
            ("en_GB.UTF-8", false, 0),
            ("ja_JP.UTF-8", false, 6),
            ("ar_EG.UTF-8", true, 5),
            ("en_CA", true, 6),
            ("fr_CA", false, 6),
            ("C", false, 0),
            ("", false, 0),
        ] {
            let style = TimeStyle::with(|name| (name == "LC_TIME").then(|| locale.to_string()));
            assert_eq!(
                (style.twelve, style.first_day),
                (twelve, first_day),
                "{locale}"
            );
        }
    }
}
