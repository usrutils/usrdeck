// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The weather of one place: in degrees Celsius, kilometers per hour and millimeters. Times are
//! seconds since 1970.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use usrdeck_core::file::kinds::WEATHER;
use usrdeck_core::sky::{Amount, Kind, Weather};

const HOUR: i64 = 60 * 60;
const DAY: i64 = 24 * HOUR;
/// After this time the values of the forecast are better than those from back then.
const FRESH: i64 = 90 * 60;
/// Older than this nobody should trust it.
const TOO_OLD: i64 = 7 * DAY;
const MOST_PLACES: usize = 20;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// When it came.
    pub at: i64,
    /// `Europe/Berlin`
    pub zone: String,
    /// Seconds from UTC, if this computer does not know the zone.
    pub offset: i32,
    now: Now,
    hours: Vec<Hour>,
    days: Vec<Day>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Now {
    pub heat: f32,
    pub feels: Option<f32>,
    pub wind: Option<f32>,
    /// Of the World Meteorological Organization.
    pub code: u8,
    pub is_day: bool,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Hour {
    pub time: i64,
    pub heat: f32,
    pub code: u8,
    pub is_day: bool,
    /// Of rain or snow, in percent.
    pub chance: Option<f32>,
    pub rain: Option<f32>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Day {
    /// Its start at the place.
    pub time: i64,
    pub high: f32,
    pub low: f32,
    pub code: u8,
    pub chance: Option<f32>,
    pub rain: Option<f32>,
}

fn number(value: &Value) -> Option<f32> {
    value.as_f64().map(|number| number as f32)
}

fn code(value: &Value) -> Option<u8> {
    u8::try_from(value.as_i64()?).ok()
}

/// The values of each hour or day, which the server sends as one list for each kind of value.
fn rows<'a>(table: &'a Value) -> impl Iterator<Item = impl Fn(&str) -> &'a Value> {
    let count = table["time"].as_array().map_or(0, Vec::len).min(100);
    (0..count).map(move |row| move |name: &str| &table[name][row])
}

/// By the codes of the World Meteorological Organization, in the words of Open-Meteo.
fn falls(code: u8) -> Option<(Kind, Amount)> {
    Some(match code {
        // Drizzle, light rain and light showers. 56, 57, 66 and 67 freeze on the ground.
        51..=57 | 61 | 66 | 80 => (Kind::Rain, Amount::Little),
        63 | 81 | 95 => (Kind::Rain, Amount::Medium),
        65 | 67 | 82 | 96 | 99 => (Kind::Rain, Amount::Much),
        71 | 77 | 85 => (Kind::Snow, Amount::Little),
        73 => (Kind::Snow, Amount::Medium),
        75 | 86 => (Kind::Snow, Amount::Much),
        _ => return None,
    })
}

impl Report {
    /// None when it is not what was asked for.
    pub fn read(data: &Value, at: i64) -> Option<Self> {
        let now = &data["current"];
        // An hour or a day without the main values is left out.
        let hours = rows(&data["hourly"]).filter_map(|get| {
            Some(Hour {
                time: get("time").as_i64()?,
                heat: number(get("temperature_2m"))?,
                code: code(get("weather_code"))?,
                is_day: get("is_day").as_i64()? == 1,
                chance: number(get("precipitation_probability")),
                rain: number(get("precipitation")),
            })
        });
        let days = rows(&data["daily"]).filter_map(|get| {
            Some(Day {
                time: get("time").as_i64()?,
                high: number(get("temperature_2m_max"))?,
                low: number(get("temperature_2m_min"))?,
                code: code(get("weather_code"))?,
                chance: number(get("precipitation_probability_max")),
                rain: number(get("precipitation_sum")),
            })
        });
        Some(Self {
            at,
            zone: data["timezone"].as_str().unwrap_or_default().into(),
            offset: data["utc_offset_seconds"].as_i64()?.try_into().ok()?,
            now: Now {
                heat: number(&now["temperature_2m"])?,
                feels: number(&now["apparent_temperature"]),
                wind: number(&now["wind_speed_10m"]),
                code: code(&now["weather_code"])?,
                is_day: now["is_day"].as_i64()? == 1,
            },
            hours: hours.collect(),
            days: days.collect(),
        })
    }

    /// None when the forecast does not reach this time.
    pub fn now(&self, time: i64) -> Option<Now> {
        if time - self.at < FRESH {
            return Some(self.now.clone());
        }
        let mut hours = self.hours.iter();
        let hour = hours.find(|hour| (hour.time..hour.time + HOUR).contains(&time))?;
        Some(Now {
            heat: hour.heat,
            feels: None,
            wind: None,
            code: hour.code,
            is_day: hour.is_day,
        })
    }

    /// What falls from the sky now. None also when the values are too old to say it.
    pub fn falls(&self, time: i64) -> Option<Weather> {
        if !(-HOUR..FRESH).contains(&(time - self.at)) {
            return None;
        }
        let (kind, amount) = falls(self.now.code)?;
        Some(Weather {
            kind,
            amount,
            until: self.at + FRESH,
        })
    }

    /// Those that have not begun yet.
    pub fn hours(&self, time: i64) -> impl Iterator<Item = &Hour> {
        self.hours.iter().filter(move |hour| hour.time > time)
    }

    /// From today on.
    pub fn days(&self, time: i64) -> impl Iterator<Item = &Day> {
        self.days.iter().filter(move |day| day.time + DAY > time)
    }

    pub fn today(&self, time: i64) -> Option<&Day> {
        self.days(time).next().filter(|day| day.time <= time)
    }

    /// How old it is, when that is worth telling.
    pub fn age(&self, time: i64) -> Option<String> {
        match time - self.at {
            age if age < FRESH => None,
            age => Some(format!("{} h ago", (age + HOUR / 2) / HOUR)),
        }
    }

    pub fn is_usable(&self, time: i64) -> bool {
        // A clock that was wrong may have written a time that has not come yet.
        time - self.at > -HOUR && self.now(time).is_some()
    }

    // For pages. The place is not in it, and neither is the zone, which would tell much about it.

    pub fn now_for_pages(&self, time: i64) -> Value {
        let Some(now) = self.now(time) else {
            return Value::Null;
        };
        let today = self.today(time);
        json!({
            "updated": self.at,
            "temperature": tidy(now.heat),
            "feels_like": now.feels.map(tidy),
            "high": today.map(|day| tidy(day.high)),
            "low": today.map(|day| tidy(day.low)),
            "rain_chance": today.and_then(|day| day.chance),
            "rain": today.and_then(|day| day.rain).map(tidy),
            "wind": now.wind.map(tidy),
            "code": now.code,
            "is_day": now.is_day,
        })
    }

    pub fn hours_for_pages(&self, time: i64) -> Value {
        let hours = self.hours(time).map(|hour| {
            json!({
                "time": hour.time,
                "temperature": tidy(hour.heat),
                "rain_chance": hour.chance,
                "rain": hour.rain.map(tidy),
                "code": hour.code,
                "is_day": hour.is_day,
            })
        });
        hours.collect()
    }

    pub fn days_for_pages(&self, time: i64) -> Value {
        let days = self.days(time).enumerate().map(|(number, day)| {
            json!({
                "in_days": number,
                "high": tidy(day.high),
                "low": tidy(day.low),
                "rain_chance": day.chance,
                "rain": day.rain.map(tidy),
                "code": day.code,
            })
        });
        days.collect()
    }
}

/// Numbers of f32 look like 10.89999962 in JSON.
fn tidy(value: f32) -> f64 {
    (f64::from(value) * 100.0).round() / 100.0
}

/// The last answers, by the key of the place. They are saved for a start without a network.
pub struct Reports {
    file: PathBuf,
    kept: Kept,
}

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    places: BTreeMap<String, Report>,
}

impl Reports {
    pub fn load(file: PathBuf) -> Self {
        let kept = WEATHER.load(&file).unwrap_or_default();
        Self { file, kept }
    }

    pub fn get(&self, key: &str) -> Option<&Report> {
        self.kept.places.get(key)
    }

    pub fn put(&mut self, key: String, report: Report) {
        let now = report.at;
        let places = &mut self.kept.places;
        places.insert(key, report);
        places.retain(|_, report| (now - report.at).abs() < TOO_OLD);
        while places.len() > MOST_PLACES {
            let oldest = places.iter().min_by_key(|(_, report)| report.at);
            let Some(key) = oldest.map(|(key, _)| key.clone()) else {
                break;
            };
            places.remove(&key);
        }
        // Without the file only the first picture after a start is missing.
        let _ = WEATHER.save(&self.file, &self.kept);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// 2026-06-15 10:20 UTC, a Monday.
    pub const TIME: i64 = 1_781_518_800;

    /// As the server writes it, for a place two hours east of UTC.
    #[test]
    fn what_falls_ends_with_old_values() {
        let time = 1_800_000_000;
        let report = |code: u8| {
            let mut data = answer(time);
            data["current"]["weather_code"] = json!(code);
            Report::read(&data, time).unwrap()
        };
        let rain = report(65).falls(time + 60).unwrap();
        assert_eq!((rain.kind, rain.amount), (Kind::Rain, Amount::Much));
        assert_eq!(rain.until, time + FRESH);
        assert!(report(65).falls(time + FRESH).is_none());
        assert_eq!(report(71).falls(time).unwrap().kind, Kind::Snow);
        for dry in [0, 3, 45, 48] {
            assert!(report(dry).falls(time).is_none());
        }
    }

    pub fn answer(time: i64) -> Value {
        let codes = [0, 1, 2, 3, 61, 80, 95, 71, 45, 51];
        let hour = time - time % HOUR;
        let midnight = (time + 2 * HOUR) - (time + 2 * HOUR) % DAY - 2 * HOUR;
        let column =
            |count: i64, value: &dyn Fn(i64) -> Value| -> Value { (0..count).map(value).collect() };
        let code = |n: i64| json!(codes[n as usize % codes.len()]);
        let is_day = |n: i64| json!(i32::from((5..20).contains(&((n + 10) % 24))));
        json!({
            "utc_offset_seconds": 7200,
            "timezone": "Europe/Berlin",
            "current": {
                "time": time, "temperature_2m": 21.4, "apparent_temperature": 19.6,
                "weather_code": 2, "wind_speed_10m": 14.3, "is_day": 1,
            },
            "hourly": {
                "time": column(48, &|n| json!(hour + n * HOUR)),
                "temperature_2m": column(48, &|n| json!(21.0 + (n % 12) as f64 / 2.0)),
                "precipitation_probability": column(48, &|n| json!((n * 13) % 100)),
                "precipitation": column(48, &|n| json!((n % 4) as f64 / 10.0)),
                "weather_code": column(48, &code),
                "is_day": column(48, &is_day),
            },
            "daily": {
                "time": column(8, &|n| json!(midnight + n * DAY)),
                "temperature_2m_max": column(8, &|n| json!(24.6 - n as f64)),
                "temperature_2m_min": column(8, &|n| json!(14.2 - 1.5 * n as f64)),
                "precipitation_sum": column(8, &|n| json!(1.2 * n as f64)),
                "precipitation_probability_max": column(8, &|n| json!((40 + n * 25) % 100)),
                "weather_code": column(8, &|n| code(n + 1)),
            },
        })
    }

    #[test]
    fn an_answer_is_read() {
        let report = Report::read(&answer(TIME), TIME).unwrap();
        assert_eq!(report.now(TIME).unwrap().heat, 21.4);
        let next = report.hours(TIME).next().unwrap();
        assert!(next.time > TIME && next.time - TIME <= HOUR);
        let today = report.today(TIME).unwrap();
        assert_eq!(
            (today.high, today.low, today.chance),
            (24.6, 14.2, Some(40.0))
        );
        assert_eq!(report.age(TIME + 1000), None);
        for broken in [
            json!({}),
            json!([]),
            json!({"current": {"temperature_2m": "x"}}),
        ] {
            assert!(Report::read(&broken, TIME).is_none());
        }
        let mut holes = answer(TIME);
        holes["hourly"]["temperature_2m"][1] = Value::Null;
        assert_eq!(Report::read(&holes, TIME).unwrap().hours.len(), 47);
    }

    #[test]
    fn an_old_one_goes_on_with_its_forecast() {
        let report = Report::read(&answer(TIME), TIME).unwrap();
        let later = TIME + 5 * HOUR;
        let now = report.now(later).unwrap();
        assert_eq!((now.heat, now.feels), (23.5, None));
        assert_eq!(report.age(later).unwrap(), "5 h ago");
        // Tomorrow the first day is over.
        assert_eq!(report.today(TIME + DAY).unwrap().high, 23.6);
        assert!(report.is_usable(later) && !report.is_usable(TIME + 3 * DAY));
        assert!(!report.is_usable(TIME - DAY));
    }

    #[test]
    fn pages_do_not_learn_the_place() {
        let report = Report::read(&answer(TIME), TIME).unwrap();
        let hours = report.hours_for_pages(TIME);
        assert_eq!(hours[0]["temperature"], 21.5);
        let all = [
            report.now_for_pages(TIME),
            hours,
            report.days_for_pages(TIME),
        ];
        for text in all.map(|value| value.to_string()) {
            assert!(!text.contains("Berlin") && !text.contains("zone") && !text.contains("offset"));
        }
    }

    #[test]
    fn the_file_keeps_only_some() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("weather.json");
        let mut reports = Reports::load(file.clone());
        for number in 0..30 {
            let time = TIME + number * 60;
            let report = Report::read(&answer(time), time).unwrap();
            reports.put(format!("{number}.00 0.00"), report);
        }
        let again = Reports::load(file);
        assert_eq!(again.kept.places.len(), MOST_PLACES);
        assert!(again.get("0.00 0.00").is_none());
        assert!(again.get("29.00 0.00") == reports.get("29.00 0.00"));
    }

    #[test]
    fn the_first_format_can_still_be_read() {
        let file = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../core/tests/files/weather-1.json"
        );
        let reports = Reports::load(file.into());
        assert_eq!(reports.get("0.00 0.00").unwrap().now.heat, 21.4);
    }
}
