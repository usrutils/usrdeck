// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::io::{self, ErrorKind};
use std::os::fd::{AsFd, OwnedFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rustix::event::{EventfdFlags, PollFd, PollFlags, Timespec, eventfd, poll};

use super::{For, Wake};

pub struct Flag {
    counter: OwnedFd,
    is_over: AtomicBool,
}

impl Flag {
    pub fn new() -> io::Result<Self> {
        Ok(Self {
            counter: eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)?,
            is_over: AtomicBool::new(false),
        })
    }

    pub fn set(&self) {
        // It only fails when it is full, and then it is set.
        let _ = rustix::io::write(&self.counter, &1_u64.to_ne_bytes());
    }

    pub fn close(&self) {
        self.is_over.store(true, Ordering::Release);
        self.set();
    }

    pub fn take(&self) -> Wake {
        let was_set = rustix::io::read(&self.counter, &mut [0; 8]).is_ok();
        if self.is_over.load(Ordering::Acquire) {
            Wake::Over
        } else if was_set {
            Wake::Yes
        } else {
            Wake::No
        }
    }
}

pub fn wait(all: &[For], time: Option<Duration>) -> io::Result<()> {
    let mut all: Vec<_> = all
        .iter()
        .map(|one| {
            let (fd, room) = match one {
                For::Stream(stream) => (stream.as_fd(), PollFlags::empty()),
                For::Tcp { socket, is_full } => {
                    let room = if *is_full {
                        PollFlags::OUT
                    } else {
                        PollFlags::empty()
                    };
                    (socket.as_fd(), room)
                }
                For::Woken(woken) => (woken.0.counter.as_fd(), PollFlags::empty()),
            };
            PollFd::from_borrowed_fd(fd, PollFlags::IN | room)
        })
        .collect();
    // Longer than it can be is forever.
    let time = time.and_then(|time| Timespec::try_from(time).ok());
    match poll(&mut all, time.as_ref()).map_err(io::Error::from) {
        Err(error) if error.kind() != ErrorKind::Interrupted => Err(error),
        _ => Ok(()),
    }
}
