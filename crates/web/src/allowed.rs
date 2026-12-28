// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Which requests of a page are allowed, and how much it may take.

use std::time::Duration;

/// Bytes of an answer.
pub const MOST: usize = 4 * 1024 * 1024;
/// MiB that a page may take, with everything that belongs to it.
pub const MEMORY: usize = 512;
pub const REDIRECTS: usize = 5;
pub const PATIENCE: Duration = Duration::from_secs(10);

/// Whether the parts of an address are on one of these servers, written as in `network:<server>`.
pub fn is_server(scheme: &str, host: &str, port: Option<u16>, servers: &[String]) -> bool {
    let usual = match scheme {
        "https" => 443,
        "http" => 80,
        _ => return false,
    };
    let port = port.unwrap_or(usual);
    let host = host.to_lowercase();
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

/// Lines and the name of the server cannot be changed this way.
pub fn is_header(name: &str, value: &str) -> bool {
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
    use url::Url;

    use super::*;

    #[test]
    fn only_the_named_servers_are_allowed() {
        let servers = ["example.org", "*.example.com", "localhost:8080"].map(String::from);
        let is_allowed = |address: &str| {
            let address = Url::parse(address).unwrap();
            let host = address.host_str().unwrap_or_default();
            is_server(address.scheme(), host, address.port(), &servers)
        };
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
