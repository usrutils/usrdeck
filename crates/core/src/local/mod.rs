// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Connections between programs of the same user on this computer: a socket on Linux, a named pipe
//! on Windows. Both block, and other threads can use a copy of the same connection.
//!
//! There is no way to close only one direction, because pipes do not have it.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

use std::io;
use std::path::Path;
use std::time::Duration;

#[cfg(target_os = "linux")]
use linux as system;
#[cfg(windows)]
use windows as system;

/// Waits for programs that connect. Only those of the same user get in.
pub struct Listener(system::Listener);

/// One connection. After a timeout, reading and writing end with `WouldBlock` or `TimedOut`. For
/// reading nothing is lost then. After one in writing nobody knows how much has arrived.
pub struct Stream(pub(crate) system::Stream);

/// Clears up at the end. Without it the next listener does it.
pub fn remove(address: &Path) {
    system::remove(address);
}

impl Listener {
    /// `address` comes from `paths`. It takes the place of a listener that has crashed, so call it
    /// only while a lock says that no other one can be there.
    pub fn bind(address: &Path) -> io::Result<Self> {
        system::Listener::bind(address).map(Self)
    }

    pub fn accept(&self) -> io::Result<Stream> {
        self.0.accept().map(Stream)
    }
}

impl Stream {
    /// `NotFound` or `ConnectionRefused`: nobody listens. `PermissionDenied`: somebody else does.
    pub fn connect(address: &Path) -> io::Result<Self> {
        let stream = system::Stream::connect(address)?;
        if stream.is_ours()? {
            Ok(Self(stream))
        } else {
            let problem = "it belongs to another user";
            Err(io::Error::new(io::ErrorKind::PermissionDenied, problem))
        }
    }

    /// Two ends that belong together.
    pub fn pair() -> io::Result<(Self, Self)> {
        let (one, other) = system::Stream::pair()?;
        Ok((Self(one), Self(other)))
    }

    /// The same connection once more. The timeouts are for all copies.
    pub fn try_clone(&self) -> io::Result<Self> {
        self.0.try_clone().map(Self)
    }

    /// None: it waits as long as it takes.
    pub fn set_read_timeout(&self, time: Option<Duration>) -> io::Result<()> {
        self.0.set_read_timeout(time)
    }

    pub fn set_write_timeout(&self, time: Option<Duration>) -> io::Result<()> {
        self.0.set_write_timeout(time)
    }

    /// Ends the connection, also for all copies and for threads that wait in them. The other side
    /// still gets what was written before.
    pub fn shutdown(&self) -> io::Result<()> {
        self.0.shutdown()
    }
}

impl io::Read for &Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer)
    }
}

impl io::Write for &Stream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl io::Read for Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer)
    }
}

impl io::Write for Stream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
    use std::path::PathBuf;
    use std::thread;
    use std::time::Instant;

    use super::*;

    const SOON: Duration = Duration::from_millis(100);

    /// An address of this test alone.
    fn address(name: &str) -> PathBuf {
        let name = format!("usrdeck-local-{name}-{}", std::process::id());
        if cfg!(windows) {
            PathBuf::from(format!(r"\\.\pipe\{name}"))
        } else {
            std::env::temp_dir().join(name)
        }
    }

    fn is_late(error: &io::Error) -> bool {
        matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
    }

    #[test]
    fn many_talk_to_one() {
        let address = address("many");
        assert_eq!(
            Stream::connect(&address).err().map(|error| error.kind()),
            Some(ErrorKind::NotFound)
        );
        let listener = Listener::bind(&address).unwrap();
        let server = thread::spawn(move || {
            let open: Vec<_> = (0..5).map(|_| listener.accept().unwrap()).collect();
            for stream in open {
                let mut line = String::new();
                BufReader::new(&stream).read_line(&mut line).unwrap();
                (&stream).write_all(line.to_uppercase().as_bytes()).unwrap();
            }
        });
        let clients = (0..5).map(|number| {
            let address = address.clone();
            thread::spawn(move || {
                let mut stream = Stream::connect(&address).unwrap();
                stream
                    .write_all(format!("client {number}\n").as_bytes())
                    .unwrap();
                let mut answer = String::new();
                stream.read_to_string(&mut answer).unwrap();
                assert_eq!(answer, format!("CLIENT {number}\n"));
            })
        });
        for client in clients.collect::<Vec<_>>() {
            client.join().unwrap();
        }
        server.join().unwrap();
        let _ = std::fs::remove_file(address);
    }

    #[test]
    fn a_listener_takes_the_place_of_one_that_is_gone() {
        let address = address("again");
        for _ in 0..2 {
            let listener = Listener::bind(&address).unwrap();
            let client = Stream::connect(&address).unwrap();
            drop((listener.accept().unwrap(), client));
        }
        let error = Stream::connect(&address).err().unwrap().kind();
        assert!(matches!(
            error,
            ErrorKind::NotFound | ErrorKind::ConnectionRefused
        ));
        let _ = std::fs::remove_file(address);
    }

    #[test]
    fn a_timeout_loses_nothing() {
        let (mut one, mut other) = Stream::pair().unwrap();
        one.set_read_timeout(Some(SOON)).unwrap();
        let mut buffer = [0; 3];
        for text in [b"abc", b"def"] {
            let start = Instant::now();
            assert!(is_late(&one.read(&mut buffer).unwrap_err()));
            assert!(start.elapsed() >= SOON / 2);
            other.write_all(text).unwrap();
            one.read_exact(&mut buffer).unwrap();
            assert_eq!(&buffer, text);
        }
        // Nobody reads, so at some point there is no more room.
        one.set_write_timeout(Some(SOON)).unwrap();
        let error = loop {
            if let Err(error) = one.write(&[7; 100_000]) {
                break error;
            }
        };
        assert!(is_late(&error));
        assert_eq!(other.read(&mut buffer).unwrap(), 3);
    }

    #[test]
    fn large_messages_go_both_ways_at_once() {
        let (one, other) = Stream::pair().unwrap();
        let bytes: Vec<u8> = (0..3_000_000_u32).map(|n| (n % 251) as u8).collect();
        let send = |stream: &Stream| {
            let (mut stream, bytes) = (stream.try_clone().unwrap(), bytes.clone());
            thread::spawn(move || stream.write_all(&bytes).unwrap())
        };
        let writers = [send(&one), send(&other)];
        let get = |mut stream: Stream, bytes: Vec<u8>| {
            thread::spawn(move || {
                let mut got = vec![0; bytes.len()];
                stream.read_exact(&mut got).unwrap();
                assert!(got == bytes);
            })
        };
        let readers = [get(one, bytes.clone()), get(other, bytes.clone())];
        for thread in writers.into_iter().chain(readers) {
            thread.join().unwrap();
        }
    }

    #[test]
    fn a_shutdown_ends_waiting_threads_but_not_what_was_written() {
        let (one, mut other) = Stream::pair().unwrap();
        let mut copy = one.try_clone().unwrap();
        let waits = thread::spawn(move || copy.read(&mut [0; 8]).unwrap_or(0));
        thread::sleep(SOON);
        (&one).write_all(b"last words").unwrap();
        one.shutdown().unwrap();
        assert_eq!(waits.join().unwrap(), 0);
        let mut text = String::new();
        other.read_to_string(&mut text).unwrap();
        assert_eq!(text, "last words");
        assert!(other.write(b"x").is_err());
        assert!((&one).write(b"x").is_err());
    }
}
