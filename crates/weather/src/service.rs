// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Asks Open-Meteo, or a server that works like it. See https://open-meteo.com/en/docs.

use std::net::IpAddr;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use serde_json::Value;
use ureq::Agent;
use ureq::tls::TlsConfig;
use usrdeck_core::action::{Choice, Found};

use crate::place::{Place, line};
use crate::report::Report;

pub const FORECAST: &str = "https://api.open-meteo.com";
pub const SEARCH: &str = "https://geocoding-api.open-meteo.com";
const PATIENCE: Duration = Duration::from_secs(15);
const LARGEST: u64 = 256 * 1024;

const WANTED: &str = "current=temperature_2m,apparent_temperature,weather_code,wind_speed_10m,is_day\
    &hourly=temperature_2m,precipitation_probability,precipitation,weather_code,is_day\
    &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_sum,\
    precipitation_probability_max\
    &timeformat=unixtime&timezone=auto&forecast_hours=48&forecast_days=8";

/// Without what the server said, because it may repeat the place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Offline,
    /// Too many requests.
    Busy,
    /// Any other answer.
    Odd,
    /// The address in the settings cannot be used.
    Address,
}

impl Problem {
    pub fn text(self) -> &'static str {
        match self {
            Self::Offline => "The weather server cannot be reached",
            Self::Busy => "The weather server has had too many requests",
            Self::Odd => "The weather server does not answer as expected",
            Self::Address => "The address of the server has to start with https://",
        }
    }
}

/// Of a server of the user, or the usual one.
#[derive(Clone, PartialEq, Eq)]
pub struct Server {
    start: String,
    /// What the user has after the question mark, such as a key.
    query: String,
}

/// Without encryption only on this computer and in the own network.
fn is_near(host: &str) -> bool {
    let name = match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or_default(),
        None => host.split(':').next().unwrap_or_default(),
    };
    match name.parse() {
        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private(),
        Ok(IpAddr::V6(ip)) => ip.is_loopback() || ip.is_unique_local(),
        Err(_) => name == "localhost" || name.ends_with(".local"),
    }
}

impl Server {
    pub fn read(setting: &str, usual: &str) -> Result<Self, Problem> {
        let setting = setting.trim();
        let address = if setting.is_empty() { usual } else { setting };
        let (start, query) = address.split_once('?').unwrap_or((address, ""));
        let host = |rest: &str| rest.split('/').next().unwrap_or_default().to_string();
        let is_plain = address.bytes().all(|byte| byte.is_ascii_graphic());
        let is_good = match (
            start.strip_prefix("https://"),
            start.strip_prefix("http://"),
        ) {
            (Some(rest), _) => !host(rest).is_empty(),
            (_, Some(rest)) => is_near(&host(rest)),
            _ => false,
        };
        if !is_good || !is_plain || address.contains(['#', '@']) {
            return Err(Problem::Address);
        }
        Ok(Self {
            start: start.trim_end_matches('/').into(),
            query: query.into(),
        })
    }

    fn address(&self, path: &str, query: &str) -> String {
        let mut address = format!("{}{path}?{query}", self.start);
        if !self.query.is_empty() {
            address += "&";
            address += &self.query;
        }
        address
    }
}

static AGENT: LazyLock<Agent> = LazyLock::new(|| {
    #[expect(
        deprecated,
        reason = "the other one needs a C compiler and more than doubles the build"
    )]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let tls = TlsConfig::builder()
        .unversioned_rustls_crypto_provider(provider)
        .build();
    let version = usrdeck_core::version::version(env!("CARGO_PKG_VERSION"));
    Agent::config_builder()
        .tls_config(tls)
        // A place is not sent on to other addresses.
        .max_redirects(0)
        .http_status_as_error(false)
        .user_agent(format!("usrdeck/{version}"))
        .timeout_global(Some(PATIENCE))
        .build()
        .into()
});

fn get(address: &str) -> Result<Value, Problem> {
    let mut reply = AGENT.get(address).call().map_err(|error| match error {
        ureq::Error::BadUri(_) | ureq::Error::Http(_) => Problem::Address,
        _ => Problem::Offline,
    })?;
    match reply.status().as_u16() {
        200 => {}
        429 => return Err(Problem::Busy),
        500.. => return Err(Problem::Offline),
        _ => return Err(Problem::Odd),
    }
    let body = reply.body_mut().with_config().limit(LARGEST).read_to_vec();
    let body = body.map_err(|_| Problem::Offline)?;
    serde_json::from_slice(&body).map_err(|_| Problem::Odd)
}

pub fn forecast(server: &Server, place: &Place, at: i64) -> Result<Report, Problem> {
    let query = format!("{}&{WANTED}", place.query());
    let answer = get(&server.address("/v1/forecast", &query))?;
    Report::read(&answer, at).ok_or(Problem::Odd)
}

fn encoded(text: &str) -> String {
    let letter = |byte: u8| match byte {
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => char::from(byte).into(),
        _ => format!("%{byte:02X}"),
    };
    text.bytes().map(letter).collect()
}

const NOTHING: &str =
    "No place found. Try a larger town nearby, or coordinates such as 52.52, 13.41";
/// So many times the people of all others with its name, and everybody means this one.
const LEAD: f64 = 10.0;

/// What somebody typed: a name, and after a comma the region or country.
pub fn search(server: &Server, text: &str) -> Result<Found, Problem> {
    let (name, rest) = text.split_once(',').unwrap_or((text, ""));
    let (name, rest) = (name.trim(), rest.trim());
    let query = format!("name={}&count=20&format=json", encoded(name));
    let answer = get(&server.address("/v1/search", &query))?;
    if !answer.is_object() {
        return Err(Problem::Odd);
    }
    Ok(found(&answer, name, rest))
}

struct Town {
    choice: Choice,
    people: f64,
    is_named_so: bool,
    is_there: bool,
}

fn town(one: &Value, wanted: &str, rest: &str) -> Option<Town> {
    let text = |key: &str| line(one[key].as_str().unwrap_or_default());
    let (name, region, country) = (text("name"), text("admin1"), text("country"));
    let mut note = vec![region, country];
    note.retain(|part| !part.is_empty() && *part != name);
    note.dedup();
    let note = note.join(", ");
    let whole = match &*note {
        "" => name.clone(),
        note => format!("{name}, {note}"),
    };
    let place = Place::new(
        one["latitude"].as_f64()?,
        one["longitude"].as_f64()?,
        &whole,
    )?;
    let rest = rest.to_lowercase();
    let mut areas = ["admin1", "admin2", "admin3", "country"].into_iter();
    let is_there = rest.is_empty()
        || text("country_code").to_lowercase() == rest
        || areas.any(|key| text(key).to_lowercase().contains(&rest));
    Some(Town {
        is_named_so: name.to_lowercase() == wanted.to_lowercase(),
        people: one["population"].as_f64().unwrap_or_default(),
        is_there,
        choice: Choice {
            value: place.setting().into(),
            label: name,
            note,
        },
    })
}

fn found(answer: &Value, name: &str, rest: &str) -> Found {
    let all = answer["results"].as_array().into_iter().flatten();
    let mut towns: Vec<Town> = all.filter_map(|one| town(one, name, rest)).collect();
    // The country can be typed in another language.
    if towns.iter().any(|town| town.is_there) {
        towns.retain(|town| town.is_there);
    }
    let is_clear = towns.split_first().is_some_and(|(first, others)| {
        let mut same = others.iter().filter(|town| town.is_named_so);
        first.is_named_so && same.all(|town| town.people * LEAD < first.people)
    });
    let mut options: Vec<Choice> = Vec::new();
    for Town { mut choice, .. } in towns {
        if options.iter().any(|other| other.value == choice.value) {
            continue;
        }
        let is_twin = |other: &Choice| (&other.label, &other.note) == (&choice.label, &choice.note);
        if options.iter().any(is_twin) {
            let place = choice.value.as_str().and_then(Place::read);
            let key = place.map(|place| place.key()).unwrap_or_default();
            choice.note = format!("{} ({key})", choice.note);
        }
        options.push(choice);
    }
    let note = if options.is_empty() { NOTHING } else { "" };
    Found {
        options,
        note: note.into(),
        problem: None,
        is_clear,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn addresses_of_servers() {
        let address = |setting: &str| {
            let server = Server::read(setting, FORECAST).ok()?;
            Some(server.address("/v1/forecast", "a=1"))
        };
        for (setting, start, end) in [
            (" ", "https://api.open-meteo.com", ""),
            (
                "https://customer-api.open-meteo.com/?apikey=k",
                "https://customer-api.open-meteo.com",
                "&apikey=k",
            ),
            ("http://192.168.1.5:8080", "http://192.168.1.5:8080", ""),
            ("http://[::1]:80/x", "http://[::1]:80/x", ""),
        ] {
            let expected = format!("{start}/v1/forecast?a=1{end}");
            assert_eq!(address(setting), Some(expected));
        }
        for wrong in [
            "example.org",
            "http://example.org",
            "http://127.0.0.1.example.org",
            "https://",
            "file:///etc/passwd",
            "https://a b",
            "http://localhost@example.org",
        ] {
            assert_eq!(address(wrong), None);
        }
    }

    #[test]
    fn results_can_be_told_apart() {
        let place = |latitude: f64, region: &str| {
            json!({"name": "Springfield", "latitude": latitude, "longitude": -90.0,
                "admin1": region, "country": "United States"})
        };
        let answer = json!({"results": [
            place(39.8, "Illinois"), place(39.8, "Illinois"), place(40.8, "Illinois"),
            place(1000.0, "Nowhere"), {"name": "x"},
            {"name": "Singapore", "latitude": 1.29, "longitude": 103.85, "country": "Singapore"},
        ]});
        let all = found(&answer, "springfield", "");
        assert!(!all.is_clear && all.note.is_empty());
        assert_eq!(
            all.options[0].value,
            "39.80 -90.00 Springfield, Illinois, United States"
        );
        assert_eq!(all.options[2].value, "1.29 103.85 Singapore");
        let labels: Vec<String> = all.options.iter().map(Choice::full_name).collect();
        let first = "Springfield, Illinois, United States";
        assert_eq!(
            labels,
            [first, &format!("{first} (40.80 -90.00)"), "Singapore"]
        );
        let none = found(&json!({"generationtime_ms": 1}), "x", "");
        assert!(none.options.is_empty() && none.note == NOTHING && !none.is_clear);
        assert_eq!(encoded("São Paulo&x=1"), "S%C3%A3o%20Paulo%26x%3D1");
    }

    #[test]
    fn a_large_town_is_meant_and_a_country_chooses() {
        let town = |name: &str, people: u32, country: &str, code: &str| {
            json!({"name": name, "latitude": 1.0, "longitude": f64::from(people % 90),
                "population": people, "country": country, "country_code": code})
        };
        let answer = json!({"results": [
            town("Berlin", 3_426_354, "Germany", "DE"),
            town("Berlin Treptow", 1_000_000, "Germany", "DE"),
            town("Berlin", 20_001, "United States", "US"),
        ]});
        let clear = |name: &str, rest: &str| {
            let all = found(&answer, name, rest);
            (all.options.len(), all.is_clear)
        };
        assert_eq!(clear("berlin", ""), (3, true));
        assert_eq!(clear("berl", ""), (3, false));
        assert_eq!(clear("Berlin", "germany"), (2, true));
        assert_eq!(clear("Berlin", "us"), (1, true));
        // A country in another language does not hide everything.
        assert_eq!(clear("Berlin", "Deutschland"), (3, true));
    }
}
