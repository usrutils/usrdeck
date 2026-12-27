// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The connection to the daemon. Threads do all the waiting, the window only gets `News`.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use std::{env, io, thread};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use image::{ImageFormat, ImageReader, RgbaImage};
use serde::de::DeserializeOwned;
use serde_json::Value;
use usrdeck_core::action::ActionInfo;
use usrdeck_core::block::{BlockState, ConditionInfo};
use usrdeck_core::deck::{DeckDetails, DeckStatus};
use usrdeck_core::grant::CodeState;
use usrdeck_core::ipc::{
    Call, Event, Input, Message, Outcome, Part, PluginInfo, Request, Settings, Status,
};
use usrdeck_core::model::Profile;
use usrdeck_core::provider::Line;
use usrdeck_core::stats::Statistics;

const PROGRAM: &str = "usrdeckd";
/// Between two tries to connect.
const RETRY: Duration = Duration::from_millis(400);
/// How long a daemon that was started may take until the window says that it does not run.
const PATIENCE: Duration = Duration::from_secs(4);
/// A daemon that ends at once is not started over and over.
const START_AGAIN: Duration = Duration::from_secs(30);

pub enum News {
    Connected,
    /// Why there is no connection, in one sentence.
    Offline(String),
    Status(Status),
    Profiles(Vec<Profile>),
    Actions(Vec<ActionInfo>),
    /// What blocks can ask for.
    Conditions(Vec<ConditionInfo>),
    /// What a block of the open page shows now.
    Block(BlockState),
    Plugins(Vec<PluginInfo>),
    Code(Vec<CodeState>),
    /// The code of an item wrote this.
    Console(Line),
    /// Those of the daemon.
    Settings(Settings),
    Statistics(Box<Statistics>),
    Fonts(Vec<String>),
    Decks(Vec<DeckStatus>),
    /// None: there is no deck.
    Details(Option<Box<DeckDetails>>),
    /// A slideshow is at this slide now.
    Slide {
        show: String,
        index: u32,
    },
    /// The daemon has this version now.
    Profile(Box<Profile>),
    ProfileDeleted(String),
    Picture(Part, RgbaImage),
    Input(Input),
    /// The item whose panel lies over the whole strip.
    Panel(Option<String>),
    /// One of the sounds that were tried is over, or cannot be played.
    SoundOver(Option<String>),
    ActionFailed {
        item: String,
        message: String,
    },
    /// The daemon said no to something.
    Refused(String),
}

/// What was asked, to understand the reply.
#[derive(Clone)]
enum Asked {
    Status,
    Profiles,
    Actions,
    Conditions,
    /// Nobody waits for the answer.
    Hold,
    /// One of a list that somebody goes through.
    QuietSound,
    Plugins,
    Settings,
    Statistics,
    Fonts,
    Code,
    Details,
    Sound,
    Save(Box<Profile>),
    Delete(String),
    Other,
}

enum Task {
    Call(Box<Call>),
    /// Nobody needs to hear that it did not work.
    Quiet(Box<Call>),
    /// The reader of this connection is at the end.
    Lost(u64),
    TryNow,
}

#[derive(Clone)]
pub struct Link {
    tasks: Sender<Task>,
}

impl Link {
    /// Connects, and starts the daemon first if it does not run.
    pub fn open(socket: PathBuf) -> (Self, async_channel::Receiver<News>) {
        let (news, receiver) = async_channel::unbounded();
        let (tasks, todo) = channel();
        let own = tasks.clone();
        let run = move || keep_connected(&socket, &todo, &own, &news, find_daemon().as_deref());
        if let Err(error) = thread::Builder::new().name("link".into()).spawn(run) {
            eprintln!("usrdeck: cannot start a thread: {error}");
        }
        (Self { tasks }, receiver)
    }

    /// Without a daemon. The test reads the calls.
    #[cfg(test)]
    pub fn fake() -> (Self, impl FnMut() -> Vec<Call>) {
        let (tasks, todo) = channel();
        let calls = move || {
            let calls = todo.try_iter().filter_map(|task| match task {
                Task::Call(call) | Task::Quiet(call) => Some(*call),
                _ => None,
            });
            calls.collect()
        };
        (Self { tasks }, calls)
    }

    /// Never waits. Without a connection the call is dropped; profiles are compared again later.
    pub fn send(&self, call: Call) {
        self.tasks.send(Task::Call(Box::new(call))).ok();
    }

    /// Like `send`, but a problem is not told.
    pub fn send_quietly(&self, call: Call) {
        self.tasks.send(Task::Quiet(Box::new(call))).ok();
    }

    pub fn try_now(&self) {
        self.tasks.send(Task::TryNow).ok();
    }
}

/// Beside this program, or in PATH.
pub fn find_daemon() -> Option<PathBuf> {
    let beside = env::current_exe().ok()?.with_file_name(PROGRAM);
    if beside.is_file() {
        return Some(beside);
    }
    let paths = env::var_os("PATH")?;
    env::split_paths(&paths)
        .map(|dir| dir.join(PROGRAM))
        .find(|path| path.is_file())
}

fn start_daemon(program: &Path) -> io::Result<()> {
    let mut child = Command::new(program)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Ctrl+C in the terminal of the editor must not end it.
        .process_group(0)
        .spawn()?;
    // Somebody has to wait for it, or it stays as a zombie when it ends.
    thread::spawn(move || child.wait());
    Ok(())
}

fn keep_connected(
    socket: &Path,
    todo: &Receiver<Task>,
    own: &Sender<Task>,
    news: &async_channel::Sender<News>,
    program: Option<&Path>,
) {
    let mut number = 0;
    let mut offline_since = Instant::now();
    let mut started: Option<Instant> = None;
    let mut told = false;
    loop {
        match UnixStream::connect(socket) {
            Ok(stream) => {
                number += 1;
                if let Err(error) = talk(stream, number, todo, own, news) {
                    eprintln!("usrdeck: lost the connection to {PROGRAM}: {error}");
                }
                if news.is_closed() {
                    return;
                }
                offline_since = Instant::now();
                told = false;
                // It may only be restarting.
                started = Some(Instant::now());
            }
            Err(_) => {
                let mut reason = None;
                if started.is_none_or(|at| at.elapsed() > START_AGAIN) {
                    started = Some(Instant::now());
                    match program.map(start_daemon) {
                        Some(Ok(())) => {}
                        Some(Err(error)) => {
                            reason = Some(format!("Cannot start {PROGRAM}: {error}"))
                        }
                        None => reason = Some(format!("{PROGRAM} is not installed.")),
                    }
                }
                if reason.is_none() && !told && offline_since.elapsed() > PATIENCE {
                    reason = Some(format!("{PROGRAM} does not answer."));
                }
                if let Some(reason) = reason {
                    told = true;
                    if news.send_blocking(News::Offline(reason)).is_err() {
                        return;
                    }
                }
            }
        }
        let until = Instant::now() + RETRY;
        loop {
            match todo.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(Task::TryNow) => {
                    started = None;
                    told = false;
                    break;
                }
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

/// Runs until the connection ends.
fn talk(
    stream: UnixStream,
    number: u64,
    todo: &Receiver<Task>,
    own: &Sender<Task>,
    news: &async_channel::Sender<News>,
) -> io::Result<()> {
    let asked = Arc::new(Mutex::new(HashMap::new()));
    let reader = stream.try_clone()?;
    let lost = own.clone();
    let (their_news, their_asked) = (news.clone(), Arc::clone(&asked));
    thread::Builder::new().name("news".into()).spawn(move || {
        read(reader, &their_asked, &their_news);
        lost.send(Task::Lost(number)).ok();
    })?;
    news.send_blocking(News::Connected).ok();

    let mut stream = stream;
    let mut id = 0;
    let mut send = |call: Call, is_quiet: bool| {
        id += 1;
        let about = match &call {
            Call::Status => Asked::Status,
            Call::Profiles => Asked::Profiles,
            Call::Actions => Asked::Actions,
            Call::Conditions => Asked::Conditions,
            Call::HoldBranch { .. } => Asked::Hold,
            Call::Plugins | Call::ReloadPlugins => Asked::Plugins,
            Call::Settings => Asked::Settings,
            Call::Fonts => Asked::Fonts,
            Call::Code => Asked::Code,
            Call::DeckDetails => Asked::Details,
            Call::Statistics { .. } => Asked::Statistics,
            Call::TrySound { .. } if is_quiet => Asked::QuietSound,
            Call::TrySound { .. } => Asked::Sound,
            Call::SaveProfile(profile) => Asked::Save(Box::new(profile.clone())),
            Call::DeleteProfile { id } => Asked::Delete(id.clone()),
            _ => Asked::Other,
        };
        let mut waiting = asked.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.insert(id, about);
        drop(waiting);
        let mut line = serde_json::to_vec(&Request { id, call })?;
        line.push(b'\n');
        stream.write_all(&line)
    };
    for call in [
        Call::Status,
        Call::Actions,
        Call::Conditions,
        Call::Profiles,
        Call::Plugins,
        Call::Settings,
        Call::Fonts,
        Call::Code,
        Call::Subscribe,
    ] {
        send(call, false)?;
    }
    while let Ok(task) = todo.recv() {
        match task {
            Task::Call(call) => send(*call, false)?,
            Task::Quiet(call) => send(*call, true)?,
            Task::Lost(which) if which == number => break,
            Task::Lost(_) | Task::TryNow => {}
        }
    }
    stream.shutdown(std::net::Shutdown::Both).ok();
    Ok(())
}

fn read(
    stream: UnixStream,
    asked: &Mutex<HashMap<u64, Asked>>,
    news: &async_channel::Sender<News>,
) {
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else { return };
        if line.trim().is_empty() {
            continue;
        }
        let item = match serde_json::from_str(&line) {
            Ok(Message::Event(event)) => from_event(event),
            Ok(Message::Reply { id, result }) => {
                let mut waiting = asked.lock().unwrap_or_else(PoisonError::into_inner);
                let about = waiting.remove(&id).unwrap_or(Asked::Other);
                drop(waiting);
                from_reply(about, result)
            }
            Err(error) => {
                eprintln!("usrdeck: cannot read a message from {PROGRAM}: {error}");
                None
            }
        };
        if let Some(item) = item
            && news.send_blocking(item).is_err()
        {
            return;
        }
    }
}

fn from_event(event: Event) -> Option<News> {
    Some(match event {
        Event::Status(status) => News::Status(status),
        Event::Profile(profile) => News::Profile(Box::new(profile)),
        Event::ProfileDeleted { id } => News::ProfileDeleted(id),
        Event::Actions(actions) => News::Actions(actions),
        Event::Picture { part, png } => News::Picture(part, decode(&png)?),
        Event::Plugins(plugins) => News::Plugins(plugins),
        Event::Code(code) => News::Code(code),
        Event::Console(line) => News::Console(line),
        Event::Decks(decks) => News::Decks(decks),
        Event::Settings(settings) => News::Settings(settings),
        Event::Slide { show, index } => News::Slide { show, index },
        Event::Input(input) => News::Input(input),
        Event::Panel { item } => News::Panel(item),
        Event::Conditions(conditions) => News::Conditions(conditions),
        Event::Block(block) => News::Block(block),
        Event::Failed { item, message } => News::ActionFailed { item, message },
    })
}

fn from_reply(asked: Asked, result: Outcome) -> Option<News> {
    fn parsed<T: DeserializeOwned>(value: Value, news: fn(T) -> News) -> Option<News> {
        match serde_json::from_value(value) {
            Ok(value) => Some(news(value)),
            Err(error) => Some(News::Refused(format!(
                "Cannot read the answer of {PROGRAM}: {error}"
            ))),
        }
    }
    let value = match result {
        Outcome::Ok(value) => value,
        // An older daemon does not know these calls. What they are for stays away then.
        Outcome::Error(_)
            if matches!(
                asked,
                Asked::Settings
                    | Asked::Fonts
                    | Asked::Code
                    | Asked::Details
                    | Asked::Conditions
                    | Asked::Hold
            ) =>
        {
            return None;
        }
        Outcome::Error(_) if matches!(asked, Asked::QuietSound) => {
            return Some(News::SoundOver(None));
        }
        Outcome::Error(message) if matches!(asked, Asked::Sound) => {
            return Some(News::SoundOver(Some(message)));
        }
        Outcome::Error(message) => return Some(News::Refused(message)),
    };
    match asked {
        Asked::Status => parsed(value, News::Status),
        Asked::Profiles => parsed(value, News::Profiles),
        Asked::Actions => parsed(value, News::Actions),
        Asked::Conditions => parsed(value, News::Conditions),
        // A reload may answer with nothing.
        Asked::Plugins if value.is_null() => None,
        Asked::Plugins => parsed(value, News::Plugins),
        Asked::Settings => parsed(value, News::Settings),
        Asked::Fonts => parsed(value, News::Fonts),
        Asked::Code => parsed(value, News::Code),
        Asked::Details => parsed(value, News::Details),
        Asked::Statistics => parsed(value, |all| News::Statistics(Box::new(all))),
        Asked::Save(profile) => Some(News::Profile(profile)),
        Asked::Delete(id) => Some(News::ProfileDeleted(id)),
        Asked::Sound | Asked::QuietSound => Some(News::SoundOver(None)),
        Asked::Hold | Asked::Other => None,
    }
}

fn decode(png: &str) -> Option<RgbaImage> {
    let bytes = BASE64_STANDARD.decode(png).ok()?;
    let reader = ImageReader::with_format(io::Cursor::new(bytes), ImageFormat::Png);
    Some(reader.decode().ok()?.into_rgba8())
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use usrdeck_core::provider::Command;

    use super::*;

    fn next(news: &async_channel::Receiver<News>) -> News {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            match news.try_recv() {
                Ok(item) => return item,
                Err(_) => thread::sleep(Duration::from_millis(5)),
            }
        }
        panic!("no news");
    }

    #[test]
    fn talks_and_connects_again() {
        let dir = env::temp_dir().join(format!("usrdeck-link-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("test.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let (tasks, todo) = channel();
        let link = Link {
            tasks: tasks.clone(),
        };
        let (sender, news) = async_channel::unbounded();
        let path = socket.clone();
        thread::spawn(move || keep_connected(&path, &todo, &tasks, &sender, None));

        for round in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let mut request =
                || -> Request { serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap() };
            assert!(matches!(next(&news), News::Connected), "round {round}");
            assert_eq!(request().call, Call::Status);
            let rest: Vec<_> = (0..8).map(|_| request().call).collect();
            assert_eq!(rest[7], Call::Subscribe);

            link.send(Call::Command(Command::NextPage));
            let id = request().id;
            let reply = Message::Reply {
                id,
                result: Outcome::Error("no such page".into()),
            };
            writeln!(stream, "{}", serde_json::to_string(&reply).unwrap()).unwrap();
            assert!(matches!(next(&news), News::Refused(text) if text == "no such page"));

            writeln!(stream, "not a message").unwrap();
            let png = BASE64_STANDARD.encode({
                let mut bytes = io::Cursor::new(Vec::new());
                RgbaImage::new(3, 2)
                    .write_to(&mut bytes, ImageFormat::Png)
                    .unwrap();
                bytes.into_inner()
            });
            let event = Message::Event(Event::Picture {
                part: Part::Strip,
                png,
            });
            writeln!(stream, "{}", serde_json::to_string(&event).unwrap()).unwrap();
            let News::Picture(Part::Strip, picture) = next(&news) else {
                panic!("not the picture");
            };
            assert_eq!(picture.dimensions(), (3, 2));
            stream.shutdown(std::net::Shutdown::Both).unwrap();
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
