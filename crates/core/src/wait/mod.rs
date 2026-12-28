// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Waits for one of several things at once.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

use std::io;
use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;

use crate::local::Stream;

#[cfg(target_os = "linux")]
use linux as system;
#[cfg(windows)]
use windows as system;

/// Wakes somebody who waits. When all copies are gone, that wakes too.
#[derive(Clone)]
pub struct Waker(Arc<Bell>);

struct Bell(Arc<system::Flag>);

/// The other side of a `Waker`.
pub struct Woken(Arc<system::Flag>);

/// What can be waited for.
#[derive(Clone, Copy)]
pub enum For<'a> {
    /// There is something to read, or the end.
    Stream(&'a Stream),
    /// The same for a connection that does not block. `is_full` also waits for room to write.
    Tcp {
        socket: &'a TcpStream,
        is_full: bool,
    },
    Woken(&'a Woken),
}

/// What somebody who waited finds out about a `Woken`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wake {
    No,
    Yes,
    /// All wakers are gone.
    Over,
}

pub fn waker() -> io::Result<(Waker, Woken)> {
    let flag = Arc::new(system::Flag::new()?);
    let bell = Bell(flag.clone());
    Ok((Waker(Arc::new(bell)), Woken(flag)))
}

/// Returns when one of them has something, when the time is over, and sometimes too early. So look
/// at all of them afterwards.
pub fn wait(all: &[For], time: Option<Duration>) -> io::Result<()> {
    system::wait(all, time)
}

impl Waker {
    pub fn wake(&self) {
        self.0.0.set();
    }
}

impl Drop for Bell {
    fn drop(&mut self) {
        self.0.close();
    }
}

impl Woken {
    /// Whether somebody woke it since the last time.
    pub fn take(&self) -> Wake {
        self.0.take()
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;
    use std::time::Instant;

    use super::*;

    const SOON: Duration = Duration::from_millis(100);
    const LATE: Duration = Duration::from_secs(20);

    #[test]
    fn a_waker_wakes_and_says_when_it_is_over() {
        let (waker, woken) = waker().unwrap();
        assert_eq!(woken.take(), Wake::No);
        waker.wake();
        waker.wake();
        wait(&[For::Woken(&woken)], None).unwrap();
        assert_eq!((woken.take(), woken.take()), (Wake::Yes, Wake::No));
        let copy = waker.clone();
        drop(waker);
        let start = Instant::now();
        wait(&[For::Woken(&woken)], Some(SOON)).unwrap();
        assert_eq!(woken.take(), Wake::No);
        assert!(start.elapsed() >= SOON / 2);
        let last = thread::spawn(move || {
            thread::sleep(SOON);
            drop(copy);
        });
        wait(&[For::Woken(&woken)], None).unwrap();
        assert_eq!((woken.take(), woken.take()), (Wake::Over, Wake::Over));
        last.join().unwrap();
    }

    #[test]
    fn whatever_comes_first_ends_the_wait() {
        let (_waker, woken) = waker().unwrap();
        let (mut one, mut other) = Stream::pair().unwrap();
        let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let mut far = TcpStream::connect(server.local_addr().unwrap()).unwrap();
        let (mut near, _) = server.accept().unwrap();
        near.set_nonblocking(true).unwrap();
        let mut byte = [0; 1];
        for round in 0..3 {
            let all = |is_full| {
                [
                    For::Woken(&woken),
                    For::Stream(&one),
                    For::Tcp {
                        socket: &near,
                        is_full,
                    },
                ]
            };
            let start = Instant::now();
            wait(&all(false), Some(SOON)).unwrap();
            assert!(start.elapsed() >= SOON / 2, "round {round}");
            // There is room at once.
            wait(&all(true), Some(LATE)).unwrap();
            other.write_all(b"a").unwrap();
            wait(&all(false), Some(LATE)).unwrap();
            far.write_all(b"b").unwrap();
            wait(&[all(false)[2]], Some(LATE)).unwrap();
            assert!(start.elapsed() < LATE / 2);
            one.read_exact(&mut byte).unwrap();
            assert_eq!(&byte, b"a");
            assert_eq!(near.read(&mut byte).unwrap(), 1);
        }
        drop(far);
        let tcp = For::Tcp {
            socket: &near,
            is_full: false,
        };
        wait(&[tcp], Some(LATE)).unwrap();
        assert_eq!(near.read(&mut byte).unwrap(), 0);
        drop(other);
        wait(&[For::Stream(&one)], Some(LATE)).unwrap();
        assert_eq!(one.read(&mut byte).unwrap(), 0);
    }
}
