// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! `usrdeck.fetch`: talks to servers that the user allowed. Unlike `fetch` of the browser engine,
//! the server does not have to know about pages of usrdeck (CORS). No cookies are kept.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Map, Value, json};
use webkit6::glib::{self, Bytes, Priority, Uri, UriFlags};
use webkit6::prelude::*;
use webkit6::soup::{Message, MessageFlags, Session};

/// Bytes of an answer.
const MOST: usize = 4 * 1024 * 1024;
const REDIRECTS: usize = 5;
/// Seconds.
const PATIENCE: u32 = 10;

/// Whether the address is on one of these servers, written as in `network:<server>`.
pub fn is_allowed(address: &Uri, servers: &[String]) -> bool {
    let scheme = address.scheme();
    let usual = match scheme.as_str() {
        "https" => 443,
        "http" => 80,
        _ => return false,
    };
    let port = match address.port() {
        -1 => usual,
        port => port,
    };
    let host = address.host().unwrap_or_default().to_lowercase();
    servers.iter().any(|server| {
        let (name, own) = server.split_once(':').unwrap_or((server, ""));
        let is_port = match own {
            "" => port == usual,
            own => own.parse() == Ok(port),
        };
        let name = name.to_lowercase();
        let is_host = match name.strip_prefix("*.") {
            Some(end) => host
                .strip_suffix(end)
                .is_some_and(|front| front.ends_with('.') && front.len() > 1),
            None => host == name,
        };
        is_port && is_host
    })
}

fn parse(address: &str) -> Result<Uri, String> {
    Uri::parse(address, UriFlags::ENCODED).map_err(|error| error.to_string())
}

/// One request of a page, with all its redirects.
pub async fn answer(message: Map<String, Value>, servers: Vec<String>) -> Result<Value, String> {
    let words = |error: glib::Error| error.to_string();
    let text = |key: &str| message.get(key).and_then(Value::as_str).unwrap_or_default();
    let session = Session::builder().timeout(PATIENCE).build();
    let mut method = text("method").to_owned();
    let mut body = STANDARD.decode(text("body")).unwrap_or_default();
    let mut address = parse(text("address"))?;
    for _ in 0..=REDIRECTS {
        if !is_allowed(&address, &servers) {
            let host = address.host().unwrap_or_default();
            return Err(format!("This needs the permission network:{host}"));
        }
        let request = Message::from_uri(&method, &address);
        // Every new address has to be checked here.
        request.add_flags(MessageFlags::NO_REDIRECT);
        if let Some(headers) = request.request_headers() {
            for header in message
                .get("headers")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let part = |ix: usize| header.get(ix).and_then(Value::as_str);
                if let (Some(name), Some(value)) = (part(0), part(1))
                    && is_header(name, value)
                {
                    headers.replace(name, value);
                }
            }
        }
        if !body.is_empty() {
            request.set_request_body_from_bytes(None, Some(&Bytes::from(&body)));
        }
        let stream = session
            .send_future(&request, Priority::DEFAULT)
            .await
            .map_err(words)?;
        let headers = request.response_headers();
        let status = request.status_code();
        let next = headers
            .as_ref()
            .and_then(|headers| headers.one("Location"))
            .filter(|_| matches!(status, 301 | 302 | 303 | 307 | 308));
        if let Some(next) = next {
            address = address
                .parse_relative(&next, UriFlags::ENCODED)
                .map_err(words)?;
            if status < 307 && method != "GET" && method != "HEAD" {
                method = "GET".into();
                body.clear();
            }
            continue;
        }
        let mut all = Vec::new();
        loop {
            let part = stream
                .read_bytes_future(64 * 1024, Priority::DEFAULT)
                .await
                .map_err(words)?;
            if part.is_empty() {
                break;
            }
            all.extend_from_slice(&part);
            if all.len() > MOST {
                return Err("The answer is larger than 4 MiB".into());
            }
        }
        let mut names = Vec::new();
        if let Some(headers) = headers {
            headers.foreach(|name, value| names.push(json!([name, value])));
        }
        return Ok(json!({"status": status, "headers": names, "body": STANDARD.encode(all)}));
    }
    Err("There are too many redirects".into())
}

/// Lines and the name of the server cannot be changed this way.
fn is_header(name: &str, value: &str) -> bool {
    let is_letter = |letter: char| letter.is_ascii_alphanumeric() || "-_".contains(letter);
    let is_taken = |taken: &&str| name.eq_ignore_ascii_case(taken);
    !name.is_empty()
        && name.chars().all(is_letter)
        && !value.contains(['\r', '\n', '\0'])
        && !["host", "content-length", "transfer-encoding", "connection"]
            .iter()
            .any(is_taken)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_named_servers_are_allowed() {
        let servers = ["example.org", "*.example.com", "localhost:8080"].map(String::from);
        let is_allowed = |address: &str| is_allowed(&parse(address).unwrap(), &servers);
        for good in [
            "https://example.org/a?b",
            "http://EXAMPLE.org",
            "https://a.example.com:443/",
            "http://localhost:8080/",
        ] {
            assert!(is_allowed(good), "{good}");
        }
        for bad in [
            "https://example.org.evil.net/",
            "https://evil.net/?example.org",
            "https://example.org@evil.net/",
            "https://a.example.org/",
            "https://example.com/",
            "https://evilexample.com/",
            "https://example.org:8443/",
            "http://localhost/",
            "file:///etc/passwd",
            "ftp://example.org/",
        ] {
            assert!(!is_allowed(bad), "{bad}");
        }
    }

    #[test]
    fn headers_stay_one_line() {
        assert!(is_header("Authorization", "Bearer a"));
        assert!(!is_header("Host", "a"));
        assert!(!is_header("a", "b\r\nHost: c"));
        assert!(!is_header("a:", "b"));
    }
}
