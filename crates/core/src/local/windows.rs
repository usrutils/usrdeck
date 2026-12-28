// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Named pipes. Everything goes through overlapped I/O: this is how a timeout, a second thread and
//! the end of a connection can interrupt a wait.

use std::cell::UnsafeCell;
use std::io::{self, ErrorKind};
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_HANDLE_EOF, ERROR_IO_INCOMPLETE,
    ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_OPERATION_ABORTED, ERROR_PIPE_BUSY,
    ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED, ERROR_SEM_TIMEOUT, GENERIC_READ, GENERIC_WRITE,
    HANDLE,
};
use windows_sys::Win32::Security::Authorization::SE_KERNEL_OBJECT;
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, OPEN_EXISTING,
    PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, WriteFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    WaitNamedPipeW,
};
use windows_sys::Win32::System::Threading::INFINITE;

use crate::windows::{Rights, Signal, is_trusted, milliseconds, own, owner_of, wait, wide};

const SIZE: usize = 64 * 1024;
/// So long a program waits for its turn while others connect in the same moment.
const PATIENCE: Duration = Duration::from_secs(5);

pub struct Listener {
    name: Vec<u16>,
    /// The next one to connect gets it. As long as there is one, nobody else can take the name.
    next: Mutex<Option<OwnedHandle>>,
}

#[derive(Clone)]
pub struct Stream(Arc<Shared>);

struct Shared {
    /// None after the end. Whoever uses the pipe reads this lock, so it cannot close meanwhile.
    pipe: RwLock<Option<OwnedHandle>>,
    is_over: Signal,
    input: Mutex<Input>,
    output: Mutex<Signal>,
    read_time: AtomicU32,
    write_time: AtomicU32,
}

/// Always reads ahead: a wait that ends early loses nothing, and `wait` can see that there is
/// something.
struct Input {
    io: Box<Io>,
    is_reading: bool,
    is_over: bool,
    /// What is in the buffer and was not taken yet.
    from: usize,
    to: usize,
    signal: Signal,
}

/// Windows writes here while a read is on its way.
struct Io {
    overlapped: UnsafeCell<OVERLAPPED>,
    buffer: UnsafeCell<[u8; SIZE]>,
}

// SAFETY: both are only used with the lock of `Input`, or by Windows while a read is on its way.
unsafe impl Send for Io {}

/// Raw, because a pipe can only be in one place at a time.
fn raw(pipe: &OwnedHandle) -> HANDLE {
    pipe.as_raw_handle() as HANDLE
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn last() -> u32 {
    io::Error::last_os_error()
        .raw_os_error()
        .unwrap_or_default() as u32
}

/// The other side is gone, or this one has closed it.
fn is_end(code: u32) -> bool {
    matches!(
        code,
        ERROR_BROKEN_PIPE
            | ERROR_PIPE_NOT_CONNECTED
            | ERROR_NO_DATA
            | ERROR_HANDLE_EOF
            | ERROR_OPERATION_ABORTED
    )
}

fn error(code: u32) -> io::Error {
    if is_end(code) {
        ErrorKind::BrokenPipe.into()
    } else {
        io::Error::from_raw_os_error(code as i32)
    }
}

fn overlapped(signal: &Signal) -> OVERLAPPED {
    OVERLAPPED {
        hEvent: signal.raw(),
        ..OVERLAPPED::default()
    }
}

/// How much it was, when it has ended.
///
/// # Safety
/// It has to belong to something that was started on this pipe.
unsafe fn result(pipe: HANDLE, overlapped: *const OVERLAPPED, waits: bool) -> Result<usize, u32> {
    let mut length = 0;
    // SAFETY: the caller says so.
    if unsafe { GetOverlappedResult(pipe, overlapped, &mut length, i32::from(waits)) } == 0 {
        Err(last())
    } else {
        Ok(length as usize)
    }
}

/// Anything else would open a normal file.
fn name_of(address: &Path) -> io::Result<Vec<u16>> {
    let text = address.to_str().unwrap_or_default();
    if [r"\\.\pipe\", r"\\?\pipe\"]
        .iter()
        .any(|start| text.starts_with(start))
    {
        Ok(wide(address))
    } else {
        let problem = "this is not the name of a pipe";
        Err(io::Error::new(ErrorKind::InvalidInput, problem))
    }
}

fn create(name: &[u16], is_first: bool) -> io::Result<OwnedHandle> {
    let rights = Rights::own_pipe()?;
    let first = if is_first {
        FILE_FLAG_FIRST_PIPE_INSTANCE
    } else {
        0
    };
    // SAFETY: the name ends with a zero, and the rights live longer than the call.
    unsafe {
        own(CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | first,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            SIZE as u32,
            SIZE as u32,
            0,
            &rights.attributes(),
        ))
    }
}

/// A pipe is gone when nobody has it open.
pub fn remove(_: &Path) {}

impl Listener {
    pub fn bind(address: &Path) -> io::Result<Self> {
        let name = name_of(address)?;
        let first = create(&name, true).map_err(|error| {
            if error.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) {
                let problem = "another program has taken the name of the pipe";
                io::Error::new(ErrorKind::AddrInUse, problem)
            } else {
                error
            }
        })?;
        Ok(Self {
            name,
            next: Mutex::new(Some(first)),
        })
    }

    pub fn accept(&self) -> io::Result<Stream> {
        let mut next = lock(&self.next);
        let pipe = match next.take() {
            Some(pipe) => pipe,
            None => create(&self.name, false)?,
        };
        let signal = Signal::new()?;
        connected(&pipe, &signal)?;
        // Without one it is made at the next call.
        *next = create(&self.name, false).ok();
        Stream::new(pipe)
    }
}

/// Waits until somebody is at the other end.
fn connected(pipe: &OwnedHandle, signal: &Signal) -> io::Result<()> {
    loop {
        let mut overlapped = overlapped(signal);
        // SAFETY: it does not return before the call has ended, so `overlapped` lives long enough.
        let code = unsafe {
            if ConnectNamedPipe(raw(pipe), &mut overlapped) != 0 {
                return Ok(());
            }
            match last() {
                ERROR_IO_PENDING => match result(raw(pipe), &overlapped, true) {
                    Ok(_) => return Ok(()),
                    Err(code) => code,
                },
                code => code,
            }
        };
        match code {
            ERROR_PIPE_CONNECTED => return Ok(()),
            // Somebody came and went again.
            // SAFETY: the pipe is open.
            ERROR_NO_DATA | ERROR_BROKEN_PIPE => unsafe {
                DisconnectNamedPipe(raw(pipe));
            },
            code => return Err(io::Error::from_raw_os_error(code as i32)),
        }
    }
}

impl Stream {
    fn new(pipe: OwnedHandle) -> io::Result<Self> {
        Ok(Self(Arc::new(Shared {
            pipe: RwLock::new(Some(pipe)),
            is_over: Signal::new()?,
            input: Mutex::new(Input {
                io: Box::new(Io {
                    overlapped: UnsafeCell::default(),
                    buffer: UnsafeCell::new([0; SIZE]),
                }),
                is_reading: false,
                is_over: false,
                from: 0,
                to: 0,
                signal: Signal::new()?,
            }),
            output: Mutex::new(Signal::new()?),
            read_time: AtomicU32::new(INFINITE),
            write_time: AtomicU32::new(INFINITE),
        })))
    }

    pub fn connect(address: &Path) -> io::Result<Self> {
        let name = name_of(address)?;
        let until = Instant::now() + PATIENCE;
        loop {
            // The other side may see who this is, but not act in our name.
            let flags = FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION;
            // SAFETY: the name ends with a zero.
            let pipe = unsafe {
                own(CreateFileW(
                    name.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    null(),
                    OPEN_EXISTING,
                    flags,
                    null_mut(),
                ))
            };
            let is_busy = |error: &io::Error| error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32);
            match pipe {
                Ok(pipe) => return Self::new(pipe),
                Err(error) if is_busy(&error) => {}
                Err(error) => return Err(error),
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(ErrorKind::TimedOut.into());
            }
            // SAFETY: the name ends with a zero. 0 would not mean no wait, but the usual one.
            let result = unsafe { WaitNamedPipeW(name.as_ptr(), milliseconds(Some(left)).max(1)) };
            if result == 0 && last() == ERROR_SEM_TIMEOUT {
                return Err(ErrorKind::TimedOut.into());
            }
        }
    }

    /// Another user could have made a pipe with this name first. Who owns it cannot be faked.
    pub fn is_ours(&self) -> io::Result<bool> {
        let pipe = self.0.pipe.read().unwrap_or_else(PoisonError::into_inner);
        let pipe = pipe.as_ref().ok_or(ErrorKind::BrokenPipe)?;
        Ok(is_trusted(&owner_of(raw(pipe), SE_KERNEL_OBJECT)?.owner))
    }

    pub fn pair() -> io::Result<(Self, Self)> {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!(
            r"\\.\pipe\usrutils.usrdeck.pair.{}.{count}",
            std::process::id()
        );
        let listener = Listener::bind(Path::new(&name))?;
        let one = Self::connect(Path::new(&name))?;
        Ok((one, listener.accept()?))
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(self.clone())
    }

    pub fn set_read_timeout(&self, time: Option<Duration>) -> io::Result<()> {
        self.0
            .read_time
            .store(milliseconds(time), Ordering::Relaxed);
        Ok(())
    }

    pub fn set_write_timeout(&self, time: Option<Duration>) -> io::Result<()> {
        self.0
            .write_time
            .store(milliseconds(time), Ordering::Relaxed);
        Ok(())
    }

    pub fn shutdown(&self) -> io::Result<()> {
        self.0.close();
        Ok(())
    }

    pub fn read(&self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let mut input = lock(&self.0.input);
        loop {
            if self.0.is_over.is_set() {
                return Ok(0);
            }
            if input.from < input.to {
                let length = buffer.len().min(input.to - input.from);
                // SAFETY: no read is on its way as long as something is left in the buffer.
                let all = unsafe { &*input.io.buffer.get() };
                buffer[..length].copy_from_slice(&all[input.from..input.from + length]);
                input.from += length;
                return Ok(length);
            }
            if input.is_over {
                return Ok(0);
            }
            let pipe = self.0.pipe.read().unwrap_or_else(PoisonError::into_inner);
            let Some(pipe) = pipe.as_ref().map(raw) else {
                return Ok(0);
            };
            input.start(pipe)?;
            let time = self.0.read_time.load(Ordering::Relaxed);
            match wait(&[self.0.is_over.raw(), input.signal.raw()], time)? {
                None => return Err(ErrorKind::TimedOut.into()),
                Some(0) => return Ok(0),
                Some(_) => input.take(pipe)?,
            }
        }
    }

    pub fn write(&self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        // In parts, so that a slow reader is seen as one that reads.
        let bytes = &bytes[..bytes.len().min(SIZE / 2)];
        let signal = lock(&self.0.output);
        if self.0.is_over.is_set() {
            return Err(ErrorKind::BrokenPipe.into());
        }
        let pipe = self.0.pipe.read().unwrap_or_else(PoisonError::into_inner);
        let pipe = pipe.as_ref().map(raw).ok_or(ErrorKind::BrokenPipe)?;
        let mut overlapped = overlapped(&signal);
        // SAFETY: it does not return before the write has ended, so all of this lives long enough.
        unsafe {
            let length = bytes.len() as u32;
            let result_now = WriteFile(pipe, bytes.as_ptr(), length, null_mut(), &mut overlapped);
            if result_now == 0 && last() != ERROR_IO_PENDING {
                return Err(error(last()));
            }
            let time = self.0.write_time.load(Ordering::Relaxed);
            // The write first: it can have ended in the same moment.
            let end = wait(&[signal.raw(), self.0.is_over.raw()], time);
            if !matches!(end, Ok(Some(0))) {
                CancelIoEx(pipe, &overlapped);
            }
            match result(pipe, &overlapped, true) {
                Ok(length) if length > 0 => Ok(length),
                Ok(_) | Err(ERROR_OPERATION_ABORTED) if matches!(end, Ok(None)) => {
                    Err(ErrorKind::TimedOut.into())
                }
                Ok(_) => Err(ErrorKind::BrokenPipe.into()),
                Err(code) => Err(error(code)),
            }
        }
    }

    /// Calls back with what gets a signal when there is something to read. None: there is already.
    pub fn when_ready(&self) -> io::Result<Option<[HANDLE; 2]>> {
        let mut input = lock(&self.0.input);
        if input.from < input.to || input.is_over || self.0.is_over.is_set() {
            return Ok(None);
        }
        let pipe = self.0.pipe.read().unwrap_or_else(PoisonError::into_inner);
        let Some(pipe) = pipe.as_ref().map(raw) else {
            return Ok(None);
        };
        input.start(pipe)?;
        // The connection is borrowed as long as somebody waits, so both stay open.
        Ok(Some([input.signal.raw(), self.0.is_over.raw()]))
    }
}

impl Input {
    /// Asks for more, unless that was done already.
    fn start(&mut self, pipe: HANDLE) -> io::Result<()> {
        if self.is_reading || self.is_over {
            return Ok(());
        }
        // SAFETY: no read is on its way, so nobody uses these. They live in a box, and it is not
        // freed before the read has ended, see `stop`.
        unsafe {
            *self.io.overlapped.get() = overlapped(&self.signal);
            let buffer = self.io.buffer.get().cast();
            let overlapped = self.io.overlapped.get();
            if ReadFile(pipe, buffer, SIZE as u32, null_mut(), overlapped) != 0 {
                self.is_reading = true;
                return Ok(());
            }
        }
        match last() {
            ERROR_IO_PENDING => self.is_reading = true,
            code if is_end(code) => {
                self.is_over = true;
                self.signal.set();
            }
            code => return Err(error(code)),
        }
        Ok(())
    }

    /// Takes what has come, if anything has.
    fn take(&mut self, pipe: HANDLE) -> io::Result<()> {
        if !self.is_reading {
            return Ok(());
        }
        // SAFETY: this read was started on this pipe.
        match unsafe { result(pipe, self.io.overlapped.get(), false) } {
            Ok(length) => (self.from, self.to) = (0, length),
            Err(ERROR_IO_INCOMPLETE) => return Ok(()),
            Err(code) if is_end(code) => self.is_over = true,
            Err(code) => {
                self.is_reading = false;
                return Err(error(code));
            }
        }
        self.is_reading = false;
        Ok(())
    }

    /// Afterwards Windows does not write into the buffer any more.
    fn stop(&mut self, pipe: HANDLE) {
        if self.is_reading {
            // SAFETY: this read was started on this pipe.
            unsafe {
                CancelIoEx(pipe, self.io.overlapped.get());
                let _ = result(pipe, self.io.overlapped.get(), true);
            }
            self.is_reading = false;
        }
        self.is_over = true;
    }
}

impl Shared {
    /// Closes the pipe itself and does not only disconnect it: this way the other side still gets
    /// what is on its way.
    fn close(&self) {
        // Everybody who waits gives back the locks now.
        self.is_over.set();
        let mut input = lock(&self.input);
        let pipe = self.pipe.read().unwrap_or_else(PoisonError::into_inner);
        if let Some(pipe) = pipe.as_ref() {
            input.stop(raw(pipe));
        }
        drop(pipe);
        drop(input);
        let mut pipe = self.pipe.write().unwrap_or_else(PoisonError::into_inner);
        *pipe = None;
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_belongs_to_one_listener() {
        assert!(Stream::connect(Path::new(r"C:\Windows\win.ini")).is_err());
        // Wine does not know the flag for this.
        if std::env::var_os("WINEPREFIX").is_some() {
            return;
        }
        let name = format!(r"\\.\pipe\usrdeck-one-{}", std::process::id());
        let name = Path::new(&name);
        let listener = Listener::bind(name).unwrap();
        let error = Listener::bind(name).err().unwrap();
        assert_eq!(error.kind(), ErrorKind::AddrInUse);
        // Also while nobody waits for the next one.
        let _client = Stream::connect(name).unwrap();
        let _server = listener.accept().unwrap();
        assert!(Listener::bind(name).is_err());
    }
}
