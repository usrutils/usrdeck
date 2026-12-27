// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The connection to the Discord app on this computer, over its local socket. One thread looks
//! for the socket and reads from it, the thread of the provider writes.

use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use usrdeck_builtin::worker::spawn;

const HANDSHAKE: u32 = 0;
const FRAME: u32 = 1;
const CLOSE: u32 = 2;
const PING: u32 = 3;
const PONG: u32 = 4;
/// Lists of channels are the longest messages.
const LARGEST: u32 = 16 * 1024 * 1024;
const PATIENCE: Duration = Duration::from_secs(5);

/// With the number of the link, because an older one may still have something to say.
pub enum News {
    Open(UnixStream),
    Message(Value),
    Ping(Vec<u8>),
    Closed(Closed),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Closed {
    /// There is no socket that answers.
    Away,
    /// It ended.
    Ended,
    /// Discord does not know the Application ID.
    Unknown,
    /// Any other code.
    Refused(i64),
}

/// Where Discord may have its socket, best first: the packages of distributions, Flatpak, Snap.
pub fn folders() -> Vec<PathBuf> {
    let place = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let mut all = Vec::new();
    if let Some(run) = place("XDG_RUNTIME_DIR").map(PathBuf::from) {
        all.push(run.clone());
        for name in ["Discord", "DiscordCanary", "DiscordPTB"] {
            all.push(run.join(format!("app/com.discordapp.{name}")));
            all.push(run.join(format!(".flatpak/com.discordapp.{name}/xdg-run")));
        }
        for name in ["discord", "discord-canary", "discord-ptb"] {
            all.push(run.join(format!("snap.{name}")));
        }
    }
    all.extend(
        ["TMPDIR", "TMP", "TEMP"]
            .into_iter()
            .filter_map(place)
            .map(PathBuf::from),
    );
    all.push("/tmp".into());
    all
}

/// Only a socket of the same user. Anybody can put one into `/tmp`, and it would get the token.
fn connect(path: &Path) -> Option<UnixStream> {
    let stream = UnixStream::connect(path).ok()?;
    let peer = rustix::net::sockopt::socket_peercred(&stream).ok()?;
    (peer.uid == rustix::process::getuid()).then_some(stream)
}

fn read(stream: &mut impl Read) -> io::Result<(u32, Vec<u8>)> {
    let mut head = [0; 8];
    stream.read_exact(&mut head)?;
    let [a, b, c, d, e, f, g, h] = head;
    let length = u32::from_le_bytes([e, f, g, h]);
    if length > LARGEST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut body = Vec::new();
    stream.take(length.into()).read_to_end(&mut body)?;
    if body.len() < length as usize {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok((u32::from_le_bytes([a, b, c, d]), body))
}

fn write(stream: &mut impl Write, code: u32, body: &[u8]) -> io::Result<()> {
    let length = u32::try_from(body.len()).map_err(|_| io::ErrorKind::InvalidData)?;
    let mut bytes = Vec::with_capacity(body.len() + 8);
    bytes.extend(code.to_le_bytes());
    bytes.extend(length.to_le_bytes());
    bytes.extend(body);
    stream.write_all(&bytes)
}

fn closed(body: &[u8]) -> Closed {
    let body: Value = serde_json::from_slice(body).unwrap_or_default();
    match body["code"].as_i64() {
        Some(4000) => Closed::Unknown,
        Some(code) => Closed::Refused(code),
        None => Closed::Ended,
    }
}

/// Says hello and waits for the first answer.
fn greet(mut stream: UnixStream, application: &str) -> Result<UnixStream, Closed> {
    let hello = json!({"v": 1, "client_id": application}).to_string();
    let mut answer = || -> io::Result<_> {
        stream.set_write_timeout(Some(PATIENCE))?;
        stream.set_read_timeout(Some(PATIENCE))?;
        write(&mut stream, HANDSHAKE, hello.as_bytes())?;
        let answer = read(&mut stream)?;
        stream.set_read_timeout(None)?;
        Ok(answer)
    };
    match answer() {
        Ok((FRAME, body)) => {
            let body: Value = serde_json::from_slice(&body).unwrap_or_default();
            match body["evt"].as_str() {
                Some("READY") => Ok(stream),
                _ => Err(Closed::Away),
            }
        }
        Ok((CLOSE, body)) => Err(closed(&body)),
        _ => Err(Closed::Away),
    }
}

fn find(folders: &[PathBuf], application: &str) -> Result<UnixStream, Closed> {
    let mut problem = Closed::Away;
    for folder in folders {
        for number in 0..10 {
            let path = folder.join(format!("discord-ipc-{number}"));
            let Some(stream) = connect(&path) else {
                continue;
            };
            match greet(stream, application) {
                Ok(stream) => return Ok(stream),
                Err(Closed::Away) => {}
                Err(refused) => problem = refused,
            }
        }
    }
    Err(problem)
}

/// `news` says false when nobody listens any more.
pub fn start(
    folders: Vec<PathBuf>,
    application: String,
    news: impl Fn(News) -> bool + Send + 'static,
) {
    spawn("discord-link", move || {
        let opened = find(&folders, &application)
            .and_then(|stream| Ok((stream.try_clone().map_err(|_| Closed::Away)?, stream)));
        let mut stream = match opened {
            Ok((copy, stream)) => {
                if !news(News::Open(copy)) {
                    return;
                }
                stream
            }
            Err(problem) => {
                news(News::Closed(problem));
                return;
            }
        };
        loop {
            let message = match read(&mut stream) {
                Ok((FRAME, body)) => match serde_json::from_slice(&body) {
                    Ok(message) => News::Message(message),
                    Err(_) => News::Closed(Closed::Ended),
                },
                Ok((PING, body)) => News::Ping(body),
                Ok((CLOSE, body)) => News::Closed(closed(&body)),
                Ok(_) => continue,
                Err(_) => News::Closed(Closed::Ended),
            };
            let is_last = matches!(message, News::Closed(_));
            if !news(message) || is_last {
                return;
            }
        }
    });
}

/// The end that writes. Dropping it closes the connection.
pub struct Link(UnixStream);

impl Link {
    pub fn new(stream: UnixStream) -> Self {
        Self(stream)
    }

    /// After an error a message may be half written, so the link is of no use any more.
    pub fn send(&mut self, message: &Value) -> io::Result<()> {
        write(&mut self.0, FRAME, message.to_string().as_bytes())
    }

    pub fn pong(&mut self, body: &[u8]) -> io::Result<()> {
        write(&mut self.0, PONG, body)
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        // The other thread has the same socket, and wakes up from this.
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn hear(stream: &mut UnixStream) -> Option<(u32, Value)> {
        let (code, body) = read(stream).ok()?;
        Some((code, serde_json::from_slice(&body).unwrap()))
    }

    pub fn say(stream: &mut UnixStream, code: u32, body: &Value) {
        // The other end may be gone already.
        let _ = write(stream, code, body.to_string().as_bytes());
    }

    #[test]
    fn frames() {
        let mut bytes = Vec::new();
        write(&mut bytes, FRAME, b"{}").unwrap();
        assert_eq!(bytes, [1, 0, 0, 0, 2, 0, 0, 0, b'{', b'}']);
        assert_eq!(read(&mut bytes.as_slice()).unwrap(), (1, b"{}".to_vec()));
        assert!(read(&mut &bytes[..9]).is_err());
        let huge = [1, 0, 0, 0, 0xff, 0xff, 0xff, 0xff];
        assert!(read(&mut huge.as_slice()).is_err());
    }

    #[test]
    fn codes_of_an_end() {
        assert_eq!(closed(br#"{"code":4000,"message":"x"}"#), Closed::Unknown);
        assert_eq!(closed(br#"{"code":4005}"#), Closed::Refused(4005));
        assert_eq!(closed(b"?"), Closed::Ended);
    }
}
