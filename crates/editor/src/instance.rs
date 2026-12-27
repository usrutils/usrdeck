// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! One editor is enough. A second one asks the first to come forward and ends, or two windows
//! would overwrite the changes of each other.

use std::fs::{self, File, TryLockError};
use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

/// The first one may have started only just now.
const PATIENCE: Duration = Duration::from_secs(2);
const RETRY: Duration = Duration::from_millis(50);
const RAISE: &str = "raise";
/// Tokens of compositors are much shorter.
const LONGEST_TOKEN: usize = 256;
const YES: &[u8] = b"yes";

pub enum Start {
    /// Keep it until the program ends. None: nobody can find this window, but it works.
    First(Option<First>),
    /// The other one shows its window now.
    HandedOver,
}

pub struct First {
    asks: async_channel::Receiver<Ask>,
    is_open: Arc<AtomicBool>,
    /// The system lets go of it however the program ends.
    _lock: File,
}

/// Somebody wants to see the window.
pub struct Ask {
    pub token: Option<String>,
    seen: SyncSender<()>,
}

impl Ask {
    pub fn done(self) {
        self.seen.send(()).ok();
    }
}

fn socket() -> PathBuf {
    usrdeck_core::paths::socket().with_file_name("usrdeck.sock")
}

pub fn start() -> Start {
    // gpui takes it out of the environment, when this one stays.
    let token = std::env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default();
    start_at(&socket(), &token, PATIENCE)
}

/// The compositor gives it to a program that the user just used.
fn is_token(text: &str) -> bool {
    (1..=LONGEST_TOKEN).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_graphic())
}

fn start_at(socket: &Path, token: &str, patience: Duration) -> Start {
    let first = socket.parent().map_or(Ok(()), fs::create_dir_all);
    let first = first.and_then(|()| File::create(socket.with_extension("lock")));
    let lock = match first {
        Ok(lock) => lock,
        Err(error) => {
            eprintln!("usrdeck: cannot look for another window: {error}");
            return Start::First(None);
        }
    };
    let until = Instant::now() + patience;
    loop {
        match lock.try_lock() {
            Ok(()) => return Start::First(listen(socket, lock)),
            Err(TryLockError::Error(error)) => {
                eprintln!("usrdeck: cannot look for another window: {error}");
                return Start::First(None);
            }
            Err(TryLockError::WouldBlock) => {}
        }
        if ask(socket, token).unwrap_or(false) {
            return Start::HandedOver;
        }
        if Instant::now() > until {
            // It hangs. A window that works is better than none.
            return Start::First(None);
        }
        thread::sleep(RETRY);
    }
}

fn listen(socket: &Path, lock: File) -> Option<First> {
    // Whoever has the lock is alone, so this can only be a leftover.
    fs::remove_file(socket).ok();
    let listener = match UnixListener::bind(socket) {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("usrdeck: cannot listen for other windows: {error}");
            return None;
        }
    };
    let (sender, asks) = async_channel::unbounded();
    let is_open = Arc::new(AtomicBool::new(false));
    let first = First {
        asks,
        is_open: Arc::clone(&is_open),
        _lock: lock,
    };
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            if let Err(error) = answer(stream, &sender, &is_open) {
                eprintln!("usrdeck: another window cannot ask for this one: {error}");
            }
        }
    });
    Some(first)
}

fn answer(
    mut stream: UnixStream,
    asks: &async_channel::Sender<Ask>,
    is_open: &AtomicBool,
) -> io::Result<()> {
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    let mut text = String::new();
    let longest = (RAISE.len() + 1 + LONGEST_TOKEN) as u64;
    (&stream).take(longest).read_to_string(&mut text)?;
    let Some(token) = text.strip_prefix(RAISE).map(str::trim) else {
        return Ok(());
    };
    let (seen, was_seen) = sync_channel(1);
    let token = is_token(token).then(|| token.into());
    asks.send_blocking(Ask { token, seen }).ok();
    // A window that is still on its way comes for sure. One that hangs is no help to anybody.
    if !is_open.load(Ordering::Relaxed) || was_seen.recv_timeout(PATIENCE / 2).is_ok() {
        stream.write_all(YES)?;
    }
    Ok(())
}

fn ask(socket: &Path, token: &str) -> io::Result<bool> {
    let mut stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    stream.write_all(format!("{RAISE} {token}").as_bytes())?;
    stream.shutdown(std::net::Shutdown::Write)?;
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer)?;
    Ok(answer == YES)
}

impl First {
    /// The window is there, and answers what comes in here.
    pub fn opened(&self) -> async_channel::Receiver<Ask> {
        self.is_open.store(true, Ordering::Relaxed);
        self.asks.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_one_asks_the_first() {
        let dir = std::env::temp_dir().join(format!("usrdeck-first-{}", crate::spot::new_id()));
        let socket = dir.join("test.sock");
        let short = Duration::from_millis(100);
        let Start::First(Some(first)) = start_at(&socket, "", short) else {
            panic!("nobody else is there");
        };
        // It is still starting.
        let second = || start_at(&socket, "a-token_1", short);
        assert!(matches!(second(), Start::HandedOver));
        let asks = first.opened();
        // It hangs.
        assert!(matches!(second(), Start::First(None)));
        while asks.try_recv().is_ok() {}
        thread::spawn(move || {
            let ask = asks.recv_blocking().unwrap();
            assert_eq!(ask.token.as_deref(), Some("a-token_1"));
            ask.done();
        });
        assert!(matches!(second(), Start::HandedOver));
        drop(first);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn tokens_are_short_and_plain() {
        assert!(is_token("kwin-42_a:b"));
        for bad in ["", "a b", "a\nb", "\u{fc}", &"x".repeat(LONGEST_TOKEN + 1)] {
            assert!(!is_token(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_leftover_is_nobody() {
        let dir = std::env::temp_dir().join(format!("usrdeck-first-{}", crate::spot::new_id()));
        fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("test.sock");
        drop(UnixListener::bind(&socket).unwrap());
        fs::write(socket.with_extension("lock"), "").unwrap();
        let start = start_at(&socket, "", Duration::ZERO);
        assert!(matches!(start, Start::First(Some(_))));
        fs::remove_dir_all(dir).ok();
    }
}
