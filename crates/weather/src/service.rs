// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Asks Open-Meteo, or a server that works like it. See https://open-meteo.com/en/docs.

use std::net::IpAddr;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use serde_json::Value;
use ureq::Agent;
use ureq::tls::TlsConfig;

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

/// Places with this name, and how to tell them apart.
pub type Found = Vec<(Place, String)>;

pub fn search(server: &Server, name: &str) -> Result<Found, Problem> {
    let query = format!("name={}&count=10&format=json", encoded(name));
    let answer = get(&server.address("/v1/search", &query))?;
    if !answer.is_object() {
        return Err(Problem::Odd);
    }
    Ok(found(&answer))
}

/// The places with one of these names. Coordinates are places without a search.
pub fn search_all(server: Result<Server, Problem>, names: &[String]) -> Result<Found, Problem> {
    let mut all = Found::new();
    let mut last = None;
    for name in names {
        let result = match Place::typed(name) {
            Some(place) => Ok(vec![(place.clone(), place.name())]),
            None => server.clone().and_then(|server| search(&server, name)),
        };
        match result {
            Ok(found) => {
                for one in found {
                    if !all.contains(&one) {
                        all.push(one);
                    }
                }
            }
            Err(problem) => last = Some(problem),
        }
    }
    match last {
        Some(problem) if all.is_empty() => Err(problem),
        _ => Ok(all),
    }
}

fn found(answer: &Value) -> Found {
    let mut all = Found::new();
    for one in answer["results"].as_array().into_iter().flatten() {
        let text = |key: &str| line(one[key].as_str().unwrap_or_default());
        let degrees = one["latitude"].as_f64().zip(one["longitude"].as_f64());
        let name = text("name");
        let Some(place) = degrees.and_then(|(a, b)| Place::new(a, b, &name)) else {
            continue;
        };
        let mut parts = vec![name];
        for part in [text("admin1"), text("country")] {
            if !part.is_empty() && !parts.contains(&part) {
                parts.push(part);
            }
        }
        let mut label = parts.join(", ");
        if all.iter().any(|(other, _)| *other == place) {
            continue;
        }
        if all.iter().any(|(_, other)| *other == label) {
            label = format!("{label} ({})", place.key());
        }
        all.push((place, label));
    }
    all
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
        let labels = found(&answer).into_iter().map(|(_, label)| label);
        let labels: Vec<String> = labels.collect();
        let first = "Springfield, Illinois, United States";
        assert_eq!(
            labels,
            [first, &format!("{first} (40.80 -90.00)"), "Singapore"]
        );
        assert!(found(&json!({"generationtime_ms": 1})).is_empty());
        assert_eq!(encoded("São Paulo&x=1"), "S%C3%A3o%20Paulo%26x%3D1");
    }
}
