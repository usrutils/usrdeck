// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Which program the window in front belongs to. Desktops tell this in different ways:
//!
//! - KWin has no way for other programs that gives away only this, so it gets a small script.
//! - Sway, Hyprland and others have the protocol `wlr-foreign-toplevel-management`.
//! - X11 has properties on the root window.
//!
//! Titles are never asked for or looked at, and nothing of this is written down anywhere.

pub mod kwin;
mod wlr;
mod x11;

use std::io::Write;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::Duration;

use super::programs::{Wanted, base};
use crate::worker::spawn;
use rustix::event::{PollFd, PollFlags, Timespec, poll};

/// Until it looks again whether there is a desktop that tells.
const AGAIN: Duration = Duration::from_secs(10);
const SILENT: &str = "this desktop does not tell which window is in front";

/// The names of the program, or none without a window in front. Err: why nobody knows.
pub type Front = Result<Vec<String>, String>;
type Tell<'a> = &'a dyn Fn(Front) -> bool;

/// Looks as long as this is there.
pub struct Eye {
    stop: UnixStream,
    thread: Option<JoinHandle<()>>,
}

impl Eye {
    /// `tell` returns false when nobody listens any more.
    pub fn open(tell: impl Fn(Front) -> bool + Send + 'static) -> Option<Self> {
        let (stop, stopped) = UnixStream::pair().ok()?;
        let thread = spawn("window", move || {
            loop {
                let end = look(&stopped, &|front| tell(front));
                if matches!(end, End::Stopped) || wait(None, &stopped, Some(AGAIN)).is_none() {
                    return;
                }
            }
        });
        Some(Self { stop, thread })
    }
}

impl Drop for Eye {
    fn drop(&mut self) {
        let _ = self.stop.write(&[0]);
        if let Some(thread) = self.thread.take() {
            // KWin has to be without the script afterwards.
            let _ = thread.join();
        }
    }
}

pub(super) enum End {
    Stopped,
    /// The desktop went away, or there is none that tells.
    Lost,
}

fn look(stopped: &UnixStream, tell: Tell) -> End {
    let is_set = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    let end = match kwin::look(stopped, tell) {
        Some(end) => end,
        // With X11 programs inside of Wayland, X11 only knows about those.
        None if is_set("WAYLAND_DISPLAY") => wlr::look(stopped, tell),
        None if is_set("DISPLAY") => x11::look(stopped, tell),
        None => End::Lost,
    };
    if matches!(end, End::Lost) && !tell(Err(SILENT.into())) {
        return End::Stopped;
    }
    end
}

/// Waits for something to read. None: it is time to stop.
fn wait(fd: Option<BorrowedFd>, stopped: &UnixStream, time: Option<Duration>) -> Option<()> {
    let mut all = vec![PollFd::from_borrowed_fd(stopped.as_fd(), PollFlags::IN)];
    all.extend(fd.map(|fd| PollFd::from_borrowed_fd(fd, PollFlags::IN)));
    let time = time.and_then(|time| Timespec::try_from(time).ok());
    // An interrupted wait only means one more look.
    let _ = poll(&mut all, time.as_ref());
    all[0].revents().is_empty().then_some(())
}

/// All names that somebody could mean, for the name that a window gives its program: this name,
/// its last part, and the program that its desktop file starts.
fn names_of(app: &str) -> Vec<String> {
    let app = app.trim();
    if app.is_empty() {
        return Vec::new();
    }
    // It is a path when the file is in an unusual place.
    let name = base(app.strip_suffix(".desktop").unwrap_or(app));
    let mut names = vec![name.clone()];
    if let Some((_, last)) = name.rsplit_once('.') {
        names.push(last.into());
    }
    let own = [app.to_owned(), name].into_iter();
    let found = own.filter_map(|name| command_of(&name)).next();
    names.extend(found.and_then(|line| Some(Wanted::new(&line)?.name().to_owned())));
    names.dedup();
    names
}

/// The first `Exec` of an installed desktop file.
fn command_of(name: &str) -> Option<String> {
    if name.contains('/') {
        return None;
    }
    let home = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let home = home.or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")));
    let all = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    let all = if all.is_empty() {
        "/usr/local/share:/usr/share".into()
    } else {
        all
    };
    let folders = home
        .into_iter()
        .chain(std::env::split_paths(&all).collect::<Vec<_>>());
    let mut files = folders.map(|folder| folder.join(format!("applications/{name}.desktop")));
    let text = files.find_map(|file| std::fs::read_to_string(file).ok())?;
    let line = text.lines().find_map(|line| line.strip_prefix("Exec="))?;
    Some(line.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_has_all_names_of_its_program() {
        assert_eq!(
            names_of("org.example.Unknown"),
            ["org.example.unknown", "unknown"]
        );
        assert_eq!(names_of("/opt/x/Thing.desktop"), ["thing"]);
        assert_eq!(names_of(" "), Vec::<String>::new());
    }

    #[test]
    fn it_ends_when_nobody_needs_it() {
        // Without a desktop there is nothing to find.
        let (stop, stopped) = UnixStream::pair().unwrap();
        (&stop).write_all(&[0]).unwrap();
        assert!(wait(None, &stopped, Some(AGAIN)).is_none());
    }

    /// Starts windows, so it needs a desktop without a person in front of it.
    #[test]
    #[ignore = "needs a KWin of its own, with kcalc and kwrite"]
    fn it_follows_the_window_in_front() {
        use std::process::{Child, Command};
        use std::sync::mpsc;
        use zbus::Connection;

        const TIME: Duration = Duration::from_secs(20);
        struct Program(Child);
        impl Drop for Program {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let start = |name: &str, platform: &str| {
            let mut command = Command::new(name);
            Program(command.env("QT_QPA_PLATFORM", platform).spawn().unwrap())
        };
        let open = |x11_only: bool| {
            let (sender, fronts) = mpsc::channel();
            if !x11_only {
                let eye = Eye::open(move |front| sender.send(front).is_ok());
                return (eye, None, fronts);
            }
            let (stop, stopped) = UnixStream::pair().unwrap();
            spawn("x11", move || {
                x11::look(&stopped, &|front| sender.send(front).is_ok());
            });
            (None, Some(stop), fronts)
        };
        let waits_for = |fronts: &mpsc::Receiver<Front>, name: &str| {
            let is_it = |front: Front| front.unwrap().iter().any(|one| one == name);
            while !is_it(fronts.recv_timeout(TIME).expect(name)) {}
        };
        let bus = zbus::block_on(Connection::session()).unwrap();
        let script = format!("usrdeck-window-{}", std::process::id());
        let scripting = Some("org.kde.kwin.Scripting");
        let is_loaded = |name: &str| -> bool {
            let reply = zbus::block_on(bus.call_method(
                Some("org.kde.KWin"),
                "/Scripting",
                scripting,
                "isScriptLoaded",
                &name,
            ))
            .unwrap();
            reply.body().deserialize().unwrap()
        };

        // The daemon makes it.
        std::fs::create_dir_all(kwin::folder()).unwrap();
        let (eye, _, fronts) = open(false);
        assert_eq!(fronts.recv_timeout(TIME).unwrap(), Ok(vec![]));
        assert!(is_loaded(&script));
        let calculator = start("kcalc", "wayland");
        waits_for(&fronts, "kcalc");
        let editor = start("kwrite", "wayland");
        waits_for(&fronts, "kwrite");
        drop(editor);
        waits_for(&fronts, "kcalc");
        // Only changes are told.
        std::thread::sleep(Duration::from_secs(1));
        while fronts.try_recv().is_ok() {}
        std::thread::sleep(Duration::from_secs(1));
        assert!(fronts.try_recv().is_err());
        drop(eye);
        assert!(!is_loaded(&script));

        // What a crash has left goes away at the next start.
        let old = "usrdeck-window-1";
        let file = kwin::folder().join(format!("{old}.js"));
        std::fs::write(&file, "").unwrap();
        let path = file.to_str().unwrap();
        zbus::block_on(bus.call_method(
            Some("org.kde.KWin"),
            "/Scripting",
            scripting,
            "loadScript",
            &(path, old),
        ))
        .unwrap();
        assert!(is_loaded(old));
        kwin::clean();
        assert!(!is_loaded(old) && !file.exists());

        // The same with X11, if there is one.
        if std::env::var_os("DISPLAY").is_some() {
            let (_, stop, fronts) = open(true);
            let other = start("kwrite", "xcb");
            waits_for(&fronts, "kwrite");
            drop(other);
            fronts.recv_timeout(TIME).unwrap().unwrap();
            drop(stop);
            while fronts.recv_timeout(TIME).is_ok() {}
        }
        drop(calculator);
    }
}
