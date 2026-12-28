// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::io;
use std::net::TcpStream;
use std::os::windows::io::AsRawSocket;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows_sys::Win32::Networking::WinSock::{
    FD_CLOSE, FD_READ, FD_WRITE, SOCKET, WSAEventSelect,
};

use super::{For, Wake};
use crate::windows::{self, Signal, milliseconds};

pub struct Flag {
    signal: Signal,
    is_over: AtomicBool,
}

impl Flag {
    pub fn new() -> io::Result<Self> {
        Ok(Self {
            signal: Signal::new()?,
            is_over: AtomicBool::new(false),
        })
    }

    pub fn set(&self) {
        self.signal.set();
    }

    pub fn close(&self) {
        self.is_over.store(true, Ordering::Release);
        self.set();
    }

    pub fn take(&self) -> Wake {
        if self.is_over.load(Ordering::Acquire) {
            return Wake::Over;
        }
        if !self.signal.is_set() {
            return Wake::No;
        }
        self.signal.reset();
        // It can have ended just before the reset. Then the end must not get lost.
        if self.is_over.load(Ordering::Acquire) {
            self.signal.set();
            return Wake::Over;
        }
        Wake::Yes
    }
}

/// A socket that tells a signal, until this is gone.
struct Told<'a>(&'a TcpStream, Signal);

impl<'a> Told<'a> {
    fn new(socket: &'a TcpStream, is_full: bool) -> io::Result<Self> {
        let told = Self(socket, Signal::new()?);
        let room = if is_full { FD_WRITE } else { 0 };
        let events = FD_READ | FD_CLOSE | room;
        // Windows looks at once, so it also tells what has come before.
        // SAFETY: socket and signal are open.
        let result = unsafe { WSAEventSelect(told.raw(), told.1.raw(), events as i32) };
        if result == 0 {
            Ok(told)
        } else {
            Err(io::Error::last_os_error())
        }
    }

    fn raw(&self) -> SOCKET {
        self.0.as_raw_socket() as SOCKET
    }
}

impl Drop for Told<'_> {
    fn drop(&mut self) {
        // SAFETY: the socket is open.
        unsafe { WSAEventSelect(self.raw(), null_mut(), 0) };
    }
}

pub fn wait(all: &[For], time: Option<Duration>) -> io::Result<()> {
    let (mut handles, mut sockets) = (Vec::new(), Vec::new());
    for one in all {
        match one {
            For::Stream(stream) => match stream.0.when_ready()? {
                Some(both) => handles.extend(both),
                None => return Ok(()),
            },
            For::Tcp { socket, is_full } => {
                let told = Told::new(socket, *is_full)?;
                handles.push(told.1.raw());
                sockets.push(told);
            }
            For::Woken(woken) => handles.push(woken.0.signal.raw()),
        }
    }
    windows::wait(&handles, milliseconds(time)).map(drop)
}
