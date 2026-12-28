// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! One editor is enough. A second one asks the first to come forward and ends, or two windows
//! would overwrite the changes of each other.

use std::fs::{self, File, TryLockError};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use usrdeck_core::local::{Listener, Stream};
use usrdeck_core::paths;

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
    /// What allows the window to come to the front, if the system wants to see something.
    pub permit: Option<String>,
    seen: SyncSender<()>,
}

impl Ask {
    pub fn done(self) {
        self.seen.send(()).ok();
    }
}

pub fn start() -> Start {
    let lock = paths::run().join("usrdeck.lock");
    start_at(&paths::window(), &lock, &crate::system::permit(), PATIENCE)
}

/// The compositor gives it to a program that the user just used.
fn is_token(text: &str) -> bool {
    (1..=LONGEST_TOKEN).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_graphic())
}

fn start_at(address: &Path, lock: &Path, token: &str, patience: Duration) -> Start {
    let first = lock.parent().map_or(Ok(()), fs::create_dir_all);
    let mut options = File::options();
    // Nothing is in it, so there is nothing to cut off, which somebody with the lock could forbid.
    options.create(true).write(true).truncate(false);
    let first = first.and_then(|()| options.open(lock));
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
            Ok(()) => return Start::First(listen(address, lock)),
            Err(TryLockError::Error(error)) => {
                eprintln!("usrdeck: cannot look for another window: {error}");
                return Start::First(None);
            }
            Err(TryLockError::WouldBlock) => {}
        }
        if ask(address, token).unwrap_or(false) {
            return Start::HandedOver;
        }
        if Instant::now() > until {
            // It hangs. A window that works is better than none.
            return Start::First(None);
        }
        thread::sleep(RETRY);
    }
}

fn listen(address: &Path, lock: File) -> Option<First> {
    let listener = match Listener::bind(address) {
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
        loop {
            let answered = listener.accept();
            let answered = answered.and_then(|stream| answer(stream, &sender, &is_open));
            if let Err(error) = answered {
                eprintln!("usrdeck: another window cannot ask for this one: {error}");
                // If it stays like this, it must not take the whole processor.
                thread::sleep(RETRY);
            }
        }
    });
    Some(first)
}

fn answer(
    mut stream: Stream,
    asks: &async_channel::Sender<Ask>,
    is_open: &AtomicBool,
) -> io::Result<()> {
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    let mut text = String::new();
    let longest = (RAISE.len() + LONGEST_TOKEN + 2) as u64;
    BufReader::new((&stream).take(longest)).read_line(&mut text)?;
    let Some(token) = text.strip_prefix(RAISE).map(str::trim) else {
        return Ok(());
    };
    let (seen, was_seen) = sync_channel(1);
    let permit = is_token(token).then(|| token.into());
    asks.send_blocking(Ask { permit, seen }).ok();
    // A window that is still on its way comes for sure. One that hangs is no help to anybody.
    if !is_open.load(Ordering::Relaxed) || was_seen.recv_timeout(PATIENCE / 2).is_ok() {
        stream.write_all(YES)?;
    }
    Ok(())
}

fn ask(address: &Path, token: &str) -> io::Result<bool> {
    let mut stream = Stream::connect(address)?;
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    stream.write_all(format!("{RAISE} {token}\n").as_bytes())?;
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
    use std::path::PathBuf;

    use super::*;

    /// A folder for the lock, and an address of its own.
    fn place() -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("usrdeck-first-{}", crate::spot::new_id()));
        let address = paths::socket_in(&dir);
        (dir, address)
    }

    #[test]
    fn the_second_one_asks_the_first() {
        let (dir, address) = place();
        let lock = dir.join("run/test.lock");
        let short = Duration::from_millis(100);
        let Start::First(Some(first)) = start_at(&address, &lock, "", short) else {
            panic!("nobody else is there");
        };
        // It is still starting.
        let second = || start_at(&address, &lock, "a-token_1", short);
        assert!(matches!(second(), Start::HandedOver));
        let asks = first.opened();
        // It hangs.
        assert!(matches!(second(), Start::First(None)));
        while asks.try_recv().is_ok() {}
        thread::spawn(move || {
            let ask = asks.recv_blocking().unwrap();
            assert_eq!(ask.permit.as_deref(), Some("a-token_1"));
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
        let (dir, address) = place();
        let lock = dir.join("run/test.lock");
        fs::create_dir_all(dir.join("run")).unwrap();
        drop(Listener::bind(&address).unwrap());
        fs::write(&lock, "").unwrap();
        let start = start_at(&address, &lock, "", Duration::ZERO);
        assert!(matches!(start, Start::First(Some(_))));
        fs::remove_dir_all(dir).ok();
    }
}
