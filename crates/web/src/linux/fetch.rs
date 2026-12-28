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

use crate::allowed::{MOST, PATIENCE, REDIRECTS, is_header, is_server};

fn parse(address: &str) -> Result<Uri, String> {
    Uri::parse(address, UriFlags::ENCODED).map_err(|error| error.to_string())
}

/// One request of a page, with all its redirects.
pub async fn answer(message: Map<String, Value>, servers: Vec<String>) -> Result<Value, String> {
    let words = |error: glib::Error| error.to_string();
    let text = |key: &str| message.get(key).and_then(Value::as_str).unwrap_or_default();
    let session = Session::builder()
        .timeout(PATIENCE.as_secs() as u32)
        .build();
    let mut method = text("method").to_owned();
    let mut body = STANDARD.decode(text("body")).unwrap_or_default();
    let mut address = parse(text("address"))?;
    for _ in 0..=REDIRECTS {
        let host = address.host().unwrap_or_default();
        let port = u16::try_from(address.port()).ok();
        if !is_server(&address.scheme(), &host, port, &servers) {
            return Err(format!("not allowed: network:{host}"));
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
