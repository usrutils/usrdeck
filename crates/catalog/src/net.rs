// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Loads files. Only over https, without redirects, and with a limit for everything.

use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use ureq::Agent;
use ureq::config::Config;
use ureq::http::Uri;
use ureq::tls::TlsConfig;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

/// For one file.
const PATIENCE: Duration = Duration::from_secs(60);
const CONNECTING: Duration = Duration::from_secs(15);
const PIECE: usize = 32 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// There is no connection, or the server does not work now.
    Offline(String),
    /// The server is there, but what it has cannot be used.
    Refused(String),
    /// Nobody wants it any more.
    Stopped,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, to: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Offline(text) | Self::Refused(text) => to.write_str(text),
            Self::Stopped => to.write_str("it was cancelled"),
        }
    }
}

/// `example.org` or `example.org:8443` of an address that can be used. None: it cannot.
pub fn host(address: &str) -> Option<&str> {
    let rest = address.strip_prefix("https://");
    #[cfg(test)]
    let rest = rest.or_else(|| {
        let rest = address.strip_prefix("http://");
        rest.filter(|rest| rest.starts_with("127.0.0.1:"))
    });
    let host = rest?.split('/').next()?;
    let is_plain = address.bytes().all(|byte| byte.is_ascii_graphic());
    let is_wrong = address.contains(['@', '#', '?', '\\', '"', '<', '>']);
    (is_plain && !is_wrong && !host.is_empty() && address.len() <= 2000).then_some(host)
}

/// Whether this address belongs to one computer or one network and not to the internet.
fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_private_v4(ip),
        IpAddr::V6(ip) => ip
            .to_ipv4()
            .map_or_else(|| is_private_v6(ip), is_private_v4),
    }
}

fn is_private_v4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_documentation()
        || a == 0
        || a >= 240
        || (a == 100 && (64..128).contains(&b))
        || (a == 198 && (18..20).contains(&b))
}

fn is_private_v6(ip: Ipv6Addr) -> bool {
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_unique_local()
        || ip.is_unicast_link_local()
        || ip.is_multicast()
}

/// Leaves out private addresses, which the usual server never has.
#[derive(Debug, Default)]
struct Public(DefaultResolver);

impl Resolver for Public {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let all = self.0.resolve(uri, config, timeout)?;
        // A proxy of the user can be on this computer. It asks for the server itself.
        if config.proxy().is_some() {
            return Ok(all);
        }
        let mut public = self.empty();
        let is_public = |address: &&SocketAddr| !is_private(address.ip());
        for address in all.iter().filter(is_public) {
            public.push(*address);
        }
        if public.is_empty() {
            return Err(ureq::Error::HostNotFound);
        }
        Ok(public)
    }
}

pub struct Net {
    public: Agent,
    any: Agent,
}

impl Default for Net {
    fn default() -> Self {
        Self {
            public: Agent::with_parts(config(), DefaultConnector::default(), Public::default()),
            any: config().into(),
        }
    }
}

fn config() -> Config {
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
        .https_only(!cfg!(test))
        .max_redirects(0)
        .http_status_as_error(false)
        .user_agent(format!("usrdeck/{version}"))
        .timeout_connect(Some(CONNECTING))
        .timeout_global(Some(PATIENCE))
        .build()
}

impl Net {
    /// `goes_on` hears how much came, and says whether somebody still wants it.
    pub fn get(
        &self,
        address: &str,
        may_be_private: bool,
        most: u64,
        goes_on: &dyn Fn(u64) -> bool,
    ) -> Result<Vec<u8>, Problem> {
        let name = host(address).ok_or_else(|| {
            Problem::Refused("the address has to start with https:// and be a plain one".into())
        })?;
        if !goes_on(0) {
            return Err(Problem::Stopped);
        }
        let agent = if may_be_private {
            &self.any
        } else {
            &self.public
        };
        let reply = agent.get(address).call().map_err(|error| match error {
            ureq::Error::BadUri(_) | ureq::Error::Http(_) => {
                Problem::Refused(format!("{name} is not an address that works"))
            }
            _ => Problem::Offline(format!("{name} cannot be reached")),
        })?;
        match reply.status().as_u16() {
            200 => {}
            300..=399 => {
                return Err(Problem::Refused(format!(
                    "{name} sends usrdeck to another address, which it does not follow"
                )));
            }
            404 | 410 => return Err(Problem::Refused(format!("{name} does not have the file"))),
            429 => {
                return Err(Problem::Offline(format!(
                    "{name} has had too many requests. Try again later"
                )));
            }
            status => {
                return Err(Problem::Offline(format!(
                    "{name} does not work now, it says {status}"
                )));
            }
        }
        let too_large = || Problem::Refused(format!("a file on {name} is larger than it may be"));
        let mut body = reply.into_body();
        if body.content_length().is_some_and(|length| length > most) {
            return Err(too_large());
        }
        let mut reader = body.as_reader().take(most + 1);
        let mut bytes = Vec::new();
        let mut piece = vec![0; PIECE];
        loop {
            let count = reader
                .read(&mut piece)
                .map_err(|_| Problem::Offline(format!("the connection to {name} broke")))?;
            if count == 0 {
                return Ok(bytes);
            }
            bytes.extend_from_slice(&piece[..count]);
            if bytes.len() as u64 > most {
                return Err(too_large());
            }
            if !goes_on(bytes.len() as u64) {
                return Err(Problem::Stopped);
            }
        }
    }
}

/// Puts a checked path behind an address.
pub fn join(start: &str, path: &str) -> String {
    let mut address = start.to_owned();
    for byte in path.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                address.push(char::from(byte));
            }
            _ => address += &format!("%{byte:02X}"),
        }
    }
    address
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_https_addresses() {
        assert_eq!(host("https://a.example/b"), Some("a.example"));
        for wrong in [
            "http://a.example/b",
            "https://",
            "https:///b",
            "https://user@a.example/",
            "https://a.example/?b",
            "https://a.example/#b",
            "https://a.example/ b",
            "https://a.example\\b",
            "file:///etc/passwd",
            "http://localhost/",
        ] {
            assert_eq!(host(wrong), None, "{wrong}");
        }
        assert_eq!(join("https://a/", "b c/d+ä"), "https://a/b%20c/d%2B%C3%A4");
    }

    #[test]
    fn private_addresses_are_known() {
        for private in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.1.1",
            "172.16.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "fe80::1",
            "fd00::1",
            "::ffff:127.0.0.1",
        ] {
            assert!(is_private(private.parse().unwrap()), "{private}");
        }
        for public in ["8.8.8.8", "2606:4700::1111", "172.32.0.1"] {
            assert!(!is_private(public.parse().unwrap()), "{public}");
        }
    }

    #[test]
    fn the_usual_source_is_never_on_this_computer() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        server.set_nonblocking(true).unwrap();
        let address = format!("http://{}/a", server.local_addr().unwrap());
        let result = Net::default().get(&address, false, 10, &|_| true);
        assert!(matches!(result, Err(Problem::Offline(_))));
        assert!(server.accept().is_err());
    }
}
