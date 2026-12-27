// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The WebSocket that plugins and their settings pages connect to. Only this computer reaches
//! it, and only somebody with an id that was given to a program just now gets in.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::http::StatusCode;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Error, Message, WebSocket, accept_hdr_with_config};

use crate::limits::{MESSAGE, Pace};

/// How long somebody may take to say who it is.
const HELLO: Duration = Duration::from_secs(5);
/// Connections that did not say yet who they are.
const MAX_STRANGERS: usize = 32;
const WAITING: usize = 4000;

pub enum Told {
    Open(Link),
    Text(Value),
    Closed,
}

type Tell = Box<dyn Fn(Told) + Send>;

#[derive(Default)]
struct State {
    /// Who may come, by id. Each id works once.
    expected: Mutex<HashMap<String, (&'static str, Tell)>>,
    strangers: AtomicUsize,
    is_over: AtomicBool,
}

pub struct Server {
    pub port: u16,
    state: Arc<State>,
}

/// Sends to one connection. It closes when all links to it are gone.
#[derive(Clone)]
pub struct Link {
    messages: SyncSender<String>,
    wake: Arc<UnixStream>,
}

impl Link {
    /// False: the other side does not read, or is gone.
    pub fn send(&self, message: &Value) -> bool {
        let is_sent = self.messages.try_send(message.to_string()).is_ok();
        // A full pipe wakes the thread as well.
        let _ = (&*self.wake).write(&[0]);
        is_sent
    }
}

/// 128 random bits.
pub fn new_id() -> io::Result<String> {
    let mut bytes = [0; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

impl Server {
    pub fn start() -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        let state = Arc::new(State::default());
        let shared = state.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                if shared.is_over.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(stream) = stream else {
                    // Such as too many open files.
                    thread::sleep(Duration::from_millis(100));
                    continue;
                };
                if shared.strangers.fetch_add(1, Ordering::Relaxed) >= MAX_STRANGERS {
                    shared.strangers.fetch_sub(1, Ordering::Relaxed);
                    continue;
                }
                let state = shared.clone();
                thread::spawn(move || {
                    let known = meet(stream, &state);
                    state.strangers.fetch_sub(1, Ordering::Relaxed);
                    if let Some((socket, tell)) = known {
                        let _ = talk(socket, &tell);
                        tell(Told::Closed);
                    }
                });
            }
        });
        Ok(Self { port, state })
    }

    /// Lets one connection in that registers with this event and id.
    pub fn expect(&self, id: &str, event: &'static str, tell: impl Fn(Told) + Send + 'static) {
        self.expected().insert(id.into(), (event, Box::new(tell)));
    }

    pub fn forget(&self, id: &str) {
        self.expected().remove(id);
    }

    fn expected(&self) -> std::sync::MutexGuard<'_, HashMap<String, (&'static str, Tell)>> {
        let expected = self.state.expected.lock();
        expected.unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.state.is_over.store(true, Ordering::Relaxed);
        // Wakes the thread, which then sees that it is over.
        let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
    }
}

/// Settings pages come from files. A page from the internet has no business here.
fn check_origin(request: &Request, response: Response) -> Result<Response, ErrorResponse> {
    let origin = request.headers().get("origin");
    let is_web = origin
        .and_then(|origin| origin.to_str().ok())
        .is_some_and(|origin| origin.to_ascii_lowercase().starts_with("http"));
    if !is_web {
        return Ok(response);
    }
    let mut refused = ErrorResponse::new(None);
    *refused.status_mut() = StatusCode::FORBIDDEN;
    Err(refused)
}

/// The first message has to name an id that is expected.
fn meet(stream: TcpStream, state: &State) -> Option<(WebSocket<TcpStream>, Tell)> {
    let until = Instant::now() + HELLO;
    stream.set_read_timeout(Some(HELLO)).ok()?;
    stream.set_write_timeout(Some(HELLO)).ok()?;
    stream.set_nodelay(true).ok()?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(MESSAGE))
        .max_frame_size(Some(MESSAGE))
        .max_write_buffer_size(4 * MESSAGE);
    let mut socket = accept_hdr_with_config(stream, check_origin, Some(config)).ok()?;
    let message: Value = loop {
        if Instant::now() > until {
            return None;
        }
        if let Message::Text(text) = socket.read().ok()? {
            break serde_json::from_str(&text).ok()?;
        }
    };
    let mut expected = state
        .expected
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let id = message["uuid"].as_str()?;
    if expected.get(id)?.0 != message["event"].as_str()? {
        return None;
    }
    let (_, tell) = expected.remove(id)?;
    drop(expected);
    socket.get_ref().set_nonblocking(true).ok()?;
    Some((socket, tell))
}

fn is_waiting(error: &Error) -> bool {
    matches!(error, Error::Io(error) if error.kind() == io::ErrorKind::WouldBlock)
}

/// Reads and writes until one side closes.
fn talk(mut socket: WebSocket<TcpStream>, tell: &Tell) -> Result<(), Error> {
    let (messages, outgoing) = sync_channel(WAITING);
    let (wake, mut woken) = UnixStream::pair()?;
    wake.set_nonblocking(true)?;
    woken.set_nonblocking(true)?;
    tell(Told::Open(Link {
        messages,
        wake: Arc::new(wake),
    }));
    let mut pace = Pace::new();
    let mut is_full = false;
    loop {
        // Messages may be here already, read together with the first one.
        loop {
            match socket.read() {
                Ok(Message::Text(text)) => {
                    pace.wait(text.len());
                    if let Ok(value) = serde_json::from_str(&text) {
                        tell(Told::Text(value));
                    }
                }
                Ok(_) => {}
                Err(error) if is_waiting(&error) => break,
                Err(error) => return Err(error),
            }
        }
        if !is_full {
            is_full = send_all(&mut socket, &outgoing)?;
        } else {
            is_full = match socket.flush() {
                Ok(()) => send_all(&mut socket, &outgoing)?,
                Err(error) if is_waiting(&error) => true,
                Err(error) => return Err(error),
            };
        }
        wait(socket.get_ref(), &woken, is_full)?;
        let mut bytes = [0; 256];
        loop {
            match woken.read(&mut bytes) {
                Ok(0) => {
                    // All links are gone.
                    let _ = send_all(&mut socket, &outgoing);
                    let _ = socket.close(None);
                    let _ = socket.flush();
                    return Ok(());
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
    }
}

/// True: the connection takes no more for now.
fn send_all(socket: &mut WebSocket<TcpStream>, outgoing: &Receiver<String>) -> Result<bool, Error> {
    for message in outgoing.try_iter() {
        match socket.send(Message::text(message)) {
            Ok(()) => {}
            // It is kept and goes out with the next flush.
            Err(error) if is_waiting(&error) => return Ok(true),
            Err(error) => return Err(error),
        }
    }
    Ok(false)
}

fn wait(socket: &TcpStream, woken: &UnixStream, is_full: bool) -> io::Result<()> {
    let writable = if is_full { libc::POLLOUT } else { 0 };
    let watch = |fd: i32, events| libc::pollfd {
        fd,
        events,
        revents: 0,
    };
    let mut watched = [
        watch(socket.as_raw_fd(), libc::POLLIN | writable),
        watch(woken.as_raw_fd(), libc::POLLIN),
    ];
    // SAFETY: the array lives longer than the call, and the length is right.
    let result = unsafe { libc::poll(watched.as_mut_ptr(), watched.len() as libc::nfds_t, -1) };
    if result < 0 {
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use serde_json::json;
    use tungstenite::client::IntoClientRequest;

    use super::*;

    const SOON: Duration = Duration::from_secs(5);

    #[test]
    fn only_expected_ids_get_in_and_only_once() {
        let server = Server::start().unwrap();
        let (sender, told) = channel();
        server.expect("secret", "registerPlugin", move |what| {
            let _ = sender.send(what);
        });
        let hello = |event: &str, id: &str| {
            let address = format!("ws://127.0.0.1:{}", server.port);
            let (mut socket, _) = tungstenite::connect(address).unwrap();
            let hello = json!({"event": event, "uuid": id}).to_string();
            socket.send(Message::text(hello)).unwrap();
            socket
        };
        assert!(hello("registerPlugin", "wrong").read().is_err());
        assert!(hello("registerPropertyInspector", "secret").read().is_err());

        let mut good = hello("registerPlugin", "secret");
        let Told::Open(link) = told.recv_timeout(SOON).unwrap() else {
            panic!("not open");
        };
        assert!(link.send(&json!({"event": "hi"})));
        assert_eq!(good.read().unwrap(), Message::text(r#"{"event":"hi"}"#));
        good.send(Message::text(r#"{"a":1}"#)).unwrap();
        let Told::Text(value) = told.recv_timeout(SOON).unwrap() else {
            panic!("no text");
        };
        assert_eq!(value, json!({"a": 1}));
        assert!(hello("registerPlugin", "secret").read().is_err());

        drop(link);
        assert!(matches!(told.recv_timeout(SOON).unwrap(), Told::Closed));
    }

    #[test]
    fn web_pages_are_refused() {
        let server = Server::start().unwrap();
        let address = format!("ws://127.0.0.1:{}", server.port);
        let mut request = address.into_client_request().unwrap();
        let origin = "https://example.org".parse().unwrap();
        request.headers_mut().insert("origin", origin);
        assert!(tungstenite::connect(request).is_err());
    }

    #[test]
    fn a_big_message_arrives_whole() {
        let server = Server::start().unwrap();
        let (sender, told) = channel();
        server.expect("a", "registerPlugin", move |what| {
            let _ = sender.send(what);
        });
        let address = format!("ws://127.0.0.1:{}", server.port);
        let (mut socket, _) = tungstenite::connect(address).unwrap();
        let hello = r#"{"event":"registerPlugin","uuid":"a"}"#;
        socket.send(Message::text(hello)).unwrap();
        let Told::Open(link) = told.recv_timeout(SOON).unwrap() else {
            panic!("not open");
        };
        let big = json!({ "text": "x".repeat(6_000_000) });
        assert!(link.send(&big));
        assert!(link.send(&json!(1)));
        thread::sleep(Duration::from_millis(100));
        let first: Value =
            serde_json::from_str(&socket.read().unwrap().into_text().unwrap()).unwrap();
        assert_eq!(first, big);
        assert_eq!(socket.read().unwrap(), Message::text("1"));
        socket.send(Message::text(big.to_string())).unwrap();
        assert!(matches!(told.recv_timeout(SOON).unwrap(), Told::Text(value) if value == big));
    }
}
