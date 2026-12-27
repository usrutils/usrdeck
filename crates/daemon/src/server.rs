// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The socket for the editor and `usrdeckctl`. Each connection has a thread that reads and one
//! that writes, so a program that stops reading only holds up itself.

use std::collections::VecDeque;
use std::fs::{self, DirBuilder, Permissions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;
use usrdeck_core::ipc::{Event as Told, Message, Outcome, Part, Request};

use crate::daemon::Event;

/// Profiles can carry pictures, so a line may be long.
const LONGEST_LINE: u64 = 64 * 1024 * 1024;
/// Somebody who is this far behind does not read any more.
const LONGEST_QUEUE: usize = 4096;
const MOST_CONNECTIONS: usize = 64;

/// Creates the folder of the socket. Nobody else may look into it.
pub fn private_folder(folder: &Path) -> Result<(), String> {
    let words = |error: io::Error| format!("cannot use {}: {error}", folder.display());
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)
        .map_err(words)?;
    let info = fs::symlink_metadata(folder).map_err(words)?;
    if !info.is_dir() || info.uid() != rustix::process::geteuid().as_raw() {
        return Err(format!("{} belongs to somebody else", folder.display()));
    }
    fs::set_permissions(folder, Permissions::from_mode(0o700)).map_err(words)
}

/// Only call this with the lock, because it removes a socket that is already there.
pub fn start(path: &Path, events: SyncSender<Event>) -> Result<(), String> {
    let words = |error: io::Error| format!("cannot open {}: {error}", path.display());
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(words(error)),
        _ => {}
    }
    let listener = UnixListener::bind(path).map_err(words)?;
    fs::set_permissions(path, Permissions::from_mode(0o600)).map_err(words)?;
    thread::Builder::new()
        .name("socket".into())
        .spawn(move || accept(&listener, &events))
        .map_err(words)?;
    Ok(())
}

fn accept(listener: &UnixListener, events: &SyncSender<Event>) {
    let open = Arc::new(());
    for number in 0..=u64::MAX {
        let stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(error) => {
                // Such as too many open files. Without a break this would spin.
                eprintln!("usrdeckd: cannot accept a connection: {error}");
                thread::sleep(Duration::from_secs(1));
                continue;
            }
        };
        if Arc::strong_count(&open) > MOST_CONNECTIONS {
            continue;
        }
        if let Err(error) = serve(number, stream, events.clone(), open.clone()) {
            eprintln!("usrdeckd: cannot serve a connection: {error}");
        }
    }
}

fn serve(
    number: u64,
    stream: UnixStream,
    events: SyncSender<Event>,
    open: Arc<()>,
) -> io::Result<()> {
    let output = Output::new(stream.try_clone()?);
    let writer = output.clone();
    thread::Builder::new()
        .name("socket-write".into())
        .spawn(move || writer.write())?;
    thread::Builder::new()
        .name("socket-read".into())
        .spawn(move || {
            let _open = open;
            if events.send(Event::Opened(number, output.clone())).is_ok() {
                read(number, stream, &events, &output);
                let _ = events.send(Event::Closed(number));
            }
            output.close();
        })?;
    Ok(())
}

fn read(number: u64, stream: UnixStream, events: &SyncSender<Event>, output: &Output) {
    let mut reader = BufReader::new(stream);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader
            .by_ref()
            .take(LONGEST_LINE)
            .read_until(b'\n', &mut line)
        {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        if line.len() as u64 == LONGEST_LINE && line.last() != Some(&b'\n') {
            eprintln!("usrdeckd: closed a connection, because its message is too long");
            return;
        }
        if line.trim_ascii().is_empty() {
            continue;
        }
        match serde_json::from_slice::<Request>(&line) {
            Ok(request) => {
                if events.send(Event::Request(number, request)).is_err() {
                    return;
                }
            }
            Err(error) => {
                let value: Value = serde_json::from_slice(&line).unwrap_or_default();
                output.send(&Message::Reply {
                    id: value["id"].as_u64().unwrap_or_default(),
                    result: Outcome::Error(format!("cannot understand this: {error}")),
                });
            }
        }
    }
}

#[derive(Default)]
struct Queue {
    messages: VecDeque<String>,
    /// Only the newest picture of each part. The others would be outdated on arrival.
    pictures: Vec<(Part, Arc<str>)>,
    /// Ends after what is left.
    is_ending: bool,
    is_closed: bool,
}

struct Shared {
    stream: UnixStream,
    queue: Mutex<Queue>,
    wake: Condvar,
}

/// The writing side of a connection. Sending never blocks.
#[derive(Clone)]
pub struct Output(Arc<Shared>);

impl Output {
    fn new(stream: UnixStream) -> Self {
        Self(Arc::new(Shared {
            stream,
            queue: Mutex::default(),
            wake: Condvar::new(),
        }))
    }

    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.0.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn send(&self, message: &Message) {
        match serde_json::to_string(message) {
            Ok(text) => self.send_text(text),
            Err(error) => eprintln!("usrdeckd: cannot write a message: {error}"),
        }
    }

    fn send_text(&self, text: String) {
        let mut queue = self.queue();
        if queue.messages.len() >= LONGEST_QUEUE {
            let is_new = !queue.is_closed;
            drop(queue);
            if is_new {
                eprintln!("usrdeckd: closed a connection, because the program does not read");
            }
            return self.close();
        }
        queue.messages.push_back(text);
        self.0.wake.notify_one();
    }

    /// `line` is the finished message, because all connections get the same.
    pub fn send_picture(&self, part: Part, line: Arc<str>) {
        let mut queue = self.queue();
        match queue.pictures.iter_mut().find(|(other, _)| *other == part) {
            Some((_, old)) => *old = line,
            None => queue.pictures.push((part, line)),
        }
        self.0.wake.notify_one();
    }

    fn close(&self) {
        self.queue().is_closed = true;
        self.0.wake.notify_one();
        let _ = self.0.stream.shutdown(std::net::Shutdown::Both);
    }

    /// Closes the connection when all is sent, or at the latest then.
    pub fn finish(&self, until: Instant) {
        self.queue().is_ending = true;
        self.0.wake.notify_one();
        while !self.queue().is_closed && Instant::now() < until {
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn write(&self) {
        loop {
            let is_idle = |queue: &mut Queue| {
                queue.messages.is_empty()
                    && queue.pictures.is_empty()
                    && !queue.is_ending
                    && !queue.is_closed
            };
            let queue = self.0.wake.wait_while(self.queue(), is_idle);
            let mut queue = queue.unwrap_or_else(PoisonError::into_inner);
            if queue.is_closed {
                return;
            }
            let messages = std::mem::take(&mut queue.messages);
            let pictures = std::mem::take(&mut queue.pictures);
            if messages.is_empty() && pictures.is_empty() {
                drop(queue);
                return self.close();
            }
            drop(queue);
            let lines = messages
                .iter()
                .map(String::as_str)
                .chain(pictures.iter().map(|(_, line)| line.as_ref()));
            for line in lines {
                let mut stream = &self.0.stream;
                let result = stream
                    .write_all(line.as_bytes())
                    .and_then(|()| stream.write_all(b"\n"));
                if result.is_err() {
                    return self.close();
                }
            }
        }
    }
}

/// The line for a picture.
pub fn picture_line(part: Part, png: String) -> Arc<str> {
    let message = Message::Event(Told::Picture { part, png });
    serde_json::to_string(&message).unwrap_or_default().into()
}
