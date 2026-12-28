// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! `usrdeck.fetch`: talks to servers that the user allowed. Unlike `fetch` of the browser engine,
//! the server does not have to know about pages of usrdeck (CORS). No cookies are kept.
//!
//! WinHTTP knows the certificates and the proxy of this computer.

use std::ffi::c_void;

use ::windows::Win32::Networking::WinHttp::*;
use ::windows::core::{Error, HSTRING, PCWSTR, w};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Map, Value, json};
use url::Url;

use crate::allowed::{MOST, PATIENCE, REDIRECTS, is_header, is_server};

/// Closes itself.
struct Handle(*mut c_void);

impl Handle {
    fn new(handle: *mut c_void) -> Result<Self, String> {
        if handle.is_null() {
            return Err(words(Error::from_thread()));
        }
        Ok(Self(handle))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: it is open, and nobody uses it any more.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn words(error: Error) -> String {
    let code = error.code().0 as u32 & 0xffff;
    // Windows has no texts for the errors of WinHTTP here.
    let known = match code {
        12002 => "The server did not answer in time",
        12007 => "There is no server with this name",
        12029 => "There is no connection to the server",
        12030 => "The server closed the connection",
        12175 => "The certificate of the server is not valid",
        12000..=12999 => return format!("WinHTTP has the error {code}"),
        _ => return error.to_string(),
    };
    known.into()
}

struct Answer {
    status: u32,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Answer {
    fn header(&self, name: &str) -> Option<&str> {
        let mut all = self.headers.iter();
        let found = all.find(|(own, _)| own.eq_ignore_ascii_case(name));
        found.map(|(_, value)| value.as_str())
    }
}

/// One request of a page, with all its redirects. This blocks.
pub fn answer(message: &Map<String, Value>, servers: &[String]) -> Result<Value, String> {
    let text = |key: &str| message.get(key).and_then(Value::as_str).unwrap_or_default();
    let mut method = text("method").to_owned();
    let mut body = STANDARD.decode(text("body")).unwrap_or_default();
    let mut address = Url::parse(text("address")).map_err(|error| error.to_string())?;
    let mut headers = String::new();
    let wanted = message.get("headers").and_then(Value::as_array);
    for header in wanted.into_iter().flatten() {
        let part = |ix: usize| header.get(ix).and_then(Value::as_str);
        if let (Some(name), Some(value)) = (part(0), part(1))
            && is_header(name, value)
        {
            headers += &format!("{name}: {value}\r\n");
        }
    }
    for _ in 0..=REDIRECTS {
        let host = address.host_str().unwrap_or_default();
        if !is_server(address.scheme(), host, address.port(), servers) {
            return Err(format!("not allowed: network:{host}"));
        }
        let answer = ask(&method, &address, &headers, &body)?;
        // Every new address has to be checked here.
        let next = answer
            .header("location")
            .filter(|_| matches!(answer.status, 301 | 302 | 303 | 307 | 308));
        if let Some(next) = next {
            address = address.join(next).map_err(|error| error.to_string())?;
            if answer.status < 307 && method != "GET" && method != "HEAD" {
                method = "GET".into();
                body.clear();
            }
            continue;
        }
        return Ok(json!({
            "status": answer.status,
            "headers": answer.headers,
            "body": STANDARD.encode(answer.body),
        }));
    }
    Err("There are too many redirects".into())
}

fn ask(method: &str, address: &Url, headers: &str, body: &[u8]) -> Result<Answer, String> {
    let version = usrdeck_core::version::version(env!("CARGO_PKG_VERSION"));
    let agent = HSTRING::from(format!("usrdeck/{version}"));
    let host = HSTRING::from(address.host_str().unwrap_or_default());
    let port = address.port_or_known_default().unwrap_or_default();
    let mut path = address.path().to_owned();
    if let Some(query) = address.query() {
        path += "?";
        path += query;
    }
    let (method, path) = (HSTRING::from(method), HSTRING::from(path));
    let patience = PATIENCE.as_millis() as i32;
    let is_secure = address.scheme() == "https";
    let flags = if is_secure {
        WINHTTP_FLAG_SECURE
    } else {
        WINHTTP_OPEN_REQUEST_FLAGS(0)
    };
    // Nobody signs in with the account of this computer, or gets a cookie of another page.
    let off = WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
    let length = u32::try_from(body.len()).map_err(|_| "The request is too large")?;
    // SAFETY: all texts and bytes live longer than the calls, and the handles longer than the ones
    // that come from them.
    unsafe {
        let none = PCWSTR::null();
        let kind = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
        let session = Handle::new(WinHttpOpen(&agent, kind, none, none, 0))?;
        WinHttpSetTimeouts(session.0, patience, patience, patience, patience).map_err(words)?;
        let connection = Handle::new(WinHttpConnect(session.0, &host, port, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            &method,
            &path,
            none,
            none,
            std::ptr::null(),
            flags,
        ))?;
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_DISABLE_FEATURE,
            Some(&off.to_ne_bytes()),
        )
        .map_err(words)?;
        if !headers.is_empty() {
            let headers: Vec<u16> = headers.encode_utf16().collect();
            let how = WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE;
            WinHttpAddRequestHeaders(request.0, &headers, how).map_err(words)?;
        }
        let bytes = (length > 0).then_some(body.as_ptr().cast());
        WinHttpSendRequest(request.0, None, bytes, length, length, 0).map_err(words)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(words)?;

        let mut status = 0_u32;
        let mut size = size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            w!(""),
            Some((&raw mut status).cast()),
            &mut size,
            std::ptr::null_mut(),
        )
        .map_err(words)?;
        Ok(Answer {
            status,
            headers: headers_of(&request)?,
            body: body_of(&request)?,
        })
    }
}

fn headers_of(request: &Handle) -> Result<Vec<(String, String)>, String> {
    let raw = WINHTTP_QUERY_RAW_HEADERS_CRLF;
    let mut size = 0;
    // SAFETY: the first call only asks for the size in bytes, and the second gets that much.
    let text = unsafe {
        let none = std::ptr::null_mut();
        let _ = WinHttpQueryHeaders(request.0, raw, w!(""), None, &mut size, none);
        let mut text = vec![0_u16; size as usize / 2 + 1];
        let place = Some(text.as_mut_ptr().cast());
        WinHttpQueryHeaders(request.0, raw, w!(""), place, &mut size, none).map_err(words)?;
        text.truncate(size as usize / 2);
        String::from_utf16_lossy(&text)
    };
    // The first line is the status.
    let lines = text.split("\r\n").skip(1);
    let headers = lines.filter_map(|line| line.split_once(':'));
    Ok(headers
        .map(|(name, value)| (name.trim().into(), value.trim().into()))
        .collect())
}

fn body_of(request: &Handle) -> Result<Vec<u8>, String> {
    let mut all = Vec::new();
    let mut part = vec![0_u8; 64 * 1024];
    loop {
        let mut read = 0;
        // SAFETY: the length is the one of the buffer.
        unsafe {
            let place = part.as_mut_ptr().cast();
            WinHttpReadData(request.0, place, part.len() as u32, &mut read).map_err(words)?;
        }
        if read == 0 {
            return Ok(all);
        }
        all.extend_from_slice(&part[..read as usize]);
        if all.len() > MOST {
            return Err("The answer is larger than 4 MiB".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::*;

    /// Answers one request after the other, and returns what it got.
    fn serve(answers: Vec<String>) -> (u16, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let work = move || {
            let mut asked = Vec::new();
            for answer in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut text = Vec::new();
                let mut byte = [0];
                while !text.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap() > 0 {
                    text.push(byte[0]);
                }
                let mut text = String::from_utf8(text).unwrap();
                if text.starts_with("POST") {
                    let mut body = [0; 5];
                    stream.read_exact(&mut body).unwrap();
                    text += std::str::from_utf8(&body).unwrap();
                }
                asked.push(text);
                stream.write_all(answer.as_bytes()).unwrap();
            }
            asked
        };
        (port, std::thread::spawn(work))
    }

    fn ask(address: &str, more: Value, servers: &[String]) -> Result<Value, String> {
        let mut message = json!({"address": address, "method": "GET"});
        let Value::Object(more) = more else { panic!() };
        message.as_object_mut().unwrap().extend(more);
        answer(message.as_object().unwrap(), servers)
    }

    #[test]
    fn requests_and_redirects_reach_only_allowed_servers() {
        let end = "Connection: close\r\nContent-Length: 2\r\n\r\nok";
        let (port, server) = serve(vec![
            format!("HTTP/1.1 303 See Other\r\nLocation: /b?c=1\r\n{end}"),
            format!("HTTP/1.1 201 Created\r\nX-Own: a: b\r\n{end}"),
            format!("HTTP/1.1 302 Found\r\nLocation: http://localhost:1/\r\n{end}"),
        ]);
        let allowed = [format!("127.0.0.1:{port}")];
        let address = format!("http://127.0.0.1:{port}/a");
        let more = json!({
            "method": "POST",
            "headers": [["X-Mine", "1"]],
            "body": STANDARD.encode("hello"),
        });
        let answer = ask(&address, more, &allowed).unwrap();
        assert_eq!(answer["status"], 201);
        assert_eq!(answer["body"], STANDARD.encode("ok"));
        let headers = answer["headers"].as_array().unwrap();
        assert!(headers.contains(&json!(["X-Own", "a: b"])), "{headers:?}");
        let error = ask(&address, json!({}), &allowed).unwrap_err();
        assert_eq!(error, "not allowed: network:localhost");

        let asked = server.join().unwrap();
        assert!(asked[0].starts_with("POST /a ") && asked[0].ends_with("\r\n\r\nhello"));
        assert!(asked[0].contains("X-Mine: 1\r\n"));
        assert!(asked[1].starts_with("GET /b?c=1 "), "{}", asked[1]);
        assert!(ask(&address, json!({}), &[]).is_err());
        // Nobody listens there any more.
        assert!(ask(&address, json!({}), &allowed).is_err());
    }
}
