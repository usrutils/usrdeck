// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The connection to the daemon. Threads do all the waiting, the window only gets `News`.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use std::{env, io, thread};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use image::{ImageFormat, ImageReader, RgbaImage};
use serde::de::DeserializeOwned;
use serde_json::Value;
use usrdeck_core::action::{ActionInfo, Found};
use usrdeck_core::block::{BlockState, ConditionInfo};
use usrdeck_core::catalog::{Browser, Catalog, Installed, Progress, Question, Update};
use usrdeck_core::deck::{DeckDetails, DeckStatus};
use usrdeck_core::grant::CodeState;
use usrdeck_core::ipc::{
    Call, Event, Input, Message, Outcome, Part, PluginInfo, Request, Settings, Status,
};
use usrdeck_core::local::Stream;
use usrdeck_core::model::Profile;
use usrdeck_core::process::{own_program, start_detached};
use usrdeck_core::provider::Line;
use usrdeck_core::routine::{Routine, RoutineState, TopicInfo};
use usrdeck_core::stats::Statistics;

const PROGRAM: &str = "usrdeckd";
/// Between two tries to connect.
const RETRY: Duration = Duration::from_millis(400);
/// How long a daemon that was started may take until the window says that it does not run.
const PATIENCE: Duration = Duration::from_secs(4);
/// A daemon that ends at once is not started over and over.
const START_AGAIN: Duration = Duration::from_secs(30);

/// Pictures that arrived one after the other. A window that is slow gets only the newest one of
/// each part, so they never pile up.
#[derive(Default)]
pub struct Pictures(Mutex<Option<Vec<(Part, String)>>>);

impl Pictures {
    fn list(&self) -> MutexGuard<'_, Option<Vec<(Part, String)>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// False when the window has taken the others already.
    fn add(&self, part: Part, png: &mut String) -> bool {
        let mut list = self.list();
        let Some(list) = list.as_mut() else {
            return false;
        };
        let png = std::mem::take(png);
        match list.iter_mut().find(|(other, _)| *other == part) {
            Some((_, old)) => *old = png,
            None => list.push((part, png)),
        }
        true
    }

    /// Takes a few milliseconds, so not in the thread of the window.
    pub fn take(&self) -> Vec<(Part, RgbaImage)> {
        let list = self.list().take().unwrap_or_default();
        let pictures = list.into_iter();
        pictures
            .filter_map(|(part, png)| Some((part, decode(&png)?)))
            .collect()
    }
}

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
    /// Always all of them.
    Routines(Vec<Routine>),
    RoutineStates(Vec<RoutineState>),
    /// What routines can listen to.
    Topics(Vec<TopicInfo>),
    Plugins(Vec<PluginInfo>),
    Code(Vec<CodeState>),
    /// The code of an item wrote this.
    Console(Line),
    /// Those of the daemon.
    Settings(Settings),
    Statistics(Box<Statistics>),
    Fonts(Vec<String>),
    NoticeApps(Vec<String>),
    Winter(usrdeck_core::sky::Winter),
    /// Of this plugin.
    Sounds(
        String,
        Result<Vec<usrdeck_core::soundboard::SoundInfo>, String>,
    ),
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
    Pictures(Arc<Pictures>),
    Input(Input),
    /// The item whose panel lies over the whole strip.
    Panel(Option<String>),
    /// One of the sounds that were tried is over, or cannot be played.
    SoundOver(Option<String>),
    ActionFailed {
        item: String,
        message: String,
    },
    /// The answer to `Link::look_up` with this number, or what went wrong.
    Found(u64, Result<Found, String>),
    /// Whether there is a plugin browser, and from where.
    Browser(Browser),
    Catalog(Result<Box<Catalog>, String>),
    /// The picture of an entry. None: there is none after all.
    Preview(String, Option<RgbaImage>),
    Updates(Vec<Update>),
    /// The answer to a `Call::PrepareInstall` with this number.
    Question(u64, Result<Box<Question>, String>),
    Installing(Progress),
    Installed(u64, Result<Box<Installed>, String>),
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
    Routines,
    RoutineStates,
    Topics,
    /// Nobody waits for the answer.
    Hold,
    /// One of a list that somebody goes through.
    QuietSound,
    Plugins,
    Settings,
    Statistics,
    Fonts,
    NoticeApps,
    Winter,
    Sounds(String),
    Code,
    Details,
    Sound,
    Save(Box<Profile>),
    Delete(String),
    LookUp(u64),
    Browser,
    Catalog,
    Preview(String),
    Updates,
    Question(u64),
    Installed(u64),
    Other,
}

enum Task {
    Call(Box<Call>),
    /// Nobody needs to hear that it did not work.
    Quiet(Box<Call>),
    LookUp(u64, Box<Call>),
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
                Task::Call(call) | Task::Quiet(call) | Task::LookUp(_, call) => Some(*call),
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

    /// The answer has the same number, such as `News::Found`, unless the connection ends before.
    pub fn look_up(&self, number: u64, call: Call) {
        self.tasks.send(Task::LookUp(number, Box::new(call))).ok();
    }

    pub fn try_now(&self) {
        self.tasks.send(Task::TryNow).ok();
    }
}

/// Beside this program, or in PATH.
pub fn find_daemon() -> Option<PathBuf> {
    let name = own_program(PROGRAM);
    if Path::new(&name).is_absolute() {
        return Some(name.into());
    }
    let paths = env::var_os("PATH")?;
    env::split_paths(&paths)
        .map(|dir| dir.join(&name))
        .find(|path| path.is_file())
}

fn start_daemon(program: &Path) -> io::Result<()> {
    let mut command = Command::new(program);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    start_detached(command)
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
        match Stream::connect(socket) {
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
    stream: Stream,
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
    let mut send = |call: Call, is_quiet: bool, number: Option<u64>| {
        id += 1;
        let about = match &call {
            Call::LookUp { .. } => number.map_or(Asked::Other, Asked::LookUp),
            Call::PrepareInstall { .. } => Asked::Question(number.unwrap_or_default()),
            Call::ConfirmInstall { .. } => Asked::Installed(number.unwrap_or_default()),
            Call::CancelInstall { .. } => Asked::Hold,
            Call::Browser => Asked::Browser,
            Call::PluginCatalog { .. } => Asked::Catalog,
            Call::PluginPreview { id } => Asked::Preview(id.clone()),
            Call::PluginUpdates { .. } => Asked::Updates,
            Call::Status => Asked::Status,
            Call::Profiles => Asked::Profiles,
            Call::Actions => Asked::Actions,
            Call::Conditions => Asked::Conditions,
            Call::Routines => Asked::Routines,
            Call::RoutineStates => Asked::RoutineStates,
            Call::Topics => Asked::Topics,
            Call::HoldBranch { .. } => Asked::Hold,
            Call::Plugins | Call::ReloadPlugins => Asked::Plugins,
            Call::Settings => Asked::Settings,
            Call::Fonts => Asked::Fonts,
            Call::NoticeApps => Asked::NoticeApps,
            Call::Winter => Asked::Winter,
            Call::Sounds { board } => Asked::Sounds(board.clone()),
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
        Call::Routines,
        Call::RoutineStates,
        Call::Topics,
        Call::Browser,
        Call::Profiles,
        Call::Plugins,
        Call::Settings,
        Call::Fonts,
        Call::Code,
        Call::Subscribe,
    ] {
        send(call, false, None)?;
    }
    while let Ok(task) = todo.recv() {
        match task {
            Task::Call(call) => send(*call, false, None)?,
            Task::Quiet(call) => send(*call, true, None)?,
            Task::LookUp(number, call) => send(*call, false, Some(number))?,
            Task::Lost(which) if which == number => break,
            Task::Lost(_) | Task::TryNow => {}
        }
    }
    stream.shutdown().ok();
    Ok(())
}

fn read(stream: Stream, asked: &Mutex<HashMap<u64, Asked>>, news: &async_channel::Sender<News>) {
    // Only until something else arrives, because a picture belongs to the page that is open then.
    let mut pictures: Option<Arc<Pictures>> = None;
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else { return };
        if line.trim().is_empty() {
            continue;
        }
        let item = match serde_json::from_str(&line) {
            Ok(Message::Event(Event::Picture { part, mut png })) => {
                if let Some(open) = &pictures
                    && open.add(part, &mut png)
                {
                    continue;
                }
                let new = Pictures(Mutex::new(Some(vec![(part, png)])));
                Some(News::Pictures(Arc::clone(pictures.insert(new.into()))))
            }
            Ok(Message::Event(event)) => {
                pictures = None;
                from_event(event)
            }
            Ok(Message::Reply { id, result }) => {
                pictures = None;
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
        // They have their own way.
        Event::Picture { .. } => return None,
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
        Event::Browser(browser) => News::Browser(browser),
        Event::Installing(progress) => News::Installing(progress),
        Event::Failed { item, message } => News::ActionFailed { item, message },
        Event::Routines(routines) => News::Routines(routines),
        Event::Routine(state) => News::RoutineStates(vec![state]),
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
    if let Asked::LookUp(number) = asked {
        let found = match result {
            Outcome::Ok(value) => serde_json::from_value(value).map_err(|error| error.to_string()),
            Outcome::Error(problem) => Err(problem),
        };
        return Some(News::Found(number, found));
    }
    fn answer<T: DeserializeOwned>(result: Outcome) -> Result<T, String> {
        match result {
            Outcome::Ok(value) => serde_json::from_value(value).map_err(|error| error.to_string()),
            Outcome::Error(problem) => Err(problem),
        }
    }
    let asked = match asked {
        Asked::Catalog => return Some(News::Catalog(answer(result))),
        Asked::Sounds(board) => return Some(News::Sounds(board, answer(result))),
        Asked::Question(number) => return Some(News::Question(number, answer(result))),
        Asked::Installed(number) => return Some(News::Installed(number, answer(result))),
        Asked::Preview(id) => {
            let png = answer::<String>(result).ok();
            return Some(News::Preview(id, png.and_then(|png| decode(&png))));
        }
        asked => asked,
    };
    let value = match result {
        Outcome::Ok(value) => value,
        // An older daemon does not know these calls. What they are for stays away then.
        Outcome::Error(_)
            if matches!(
                asked,
                Asked::Settings
                    | Asked::Fonts
                    | Asked::NoticeApps
                    | Asked::Winter
                    | Asked::Code
                    | Asked::Details
                    | Asked::Conditions
                    | Asked::Routines
                    | Asked::RoutineStates
                    | Asked::Topics
                    | Asked::Browser
                    | Asked::Updates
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
        Asked::Routines => parsed(value, News::Routines),
        Asked::RoutineStates => parsed(value, News::RoutineStates),
        Asked::Browser => parsed(value, News::Browser),
        Asked::Updates => parsed(value, News::Updates),
        Asked::Topics => parsed(value, News::Topics),
        // A reload may answer with nothing.
        Asked::Plugins if value.is_null() => None,
        Asked::Plugins => parsed(value, News::Plugins),
        Asked::Settings => parsed(value, News::Settings),
        Asked::Fonts => parsed(value, News::Fonts),
        Asked::NoticeApps => parsed(value, News::NoticeApps),
        Asked::Winter => parsed(value, News::Winter),
        Asked::Code => parsed(value, News::Code),
        Asked::Details => parsed(value, News::Details),
        Asked::Statistics => parsed(value, |all| News::Statistics(Box::new(all))),
        Asked::Save(profile) => Some(News::Profile(profile)),
        Asked::Delete(id) => Some(News::ProfileDeleted(id)),
        Asked::Sound | Asked::QuietSound => Some(News::SoundOver(None)),
        Asked::Hold
        | Asked::LookUp(_)
        | Asked::Catalog
        | Asked::Sounds(_)
        | Asked::Preview(_)
        | Asked::Question(_)
        | Asked::Installed(_)
        | Asked::Other => None,
    }
}

fn decode(png: &str) -> Option<RgbaImage> {
    let bytes = BASE64_STANDARD.decode(png).ok()?;
    let reader = ImageReader::with_format(io::Cursor::new(bytes), ImageFormat::Png);
    Some(reader.decode().ok()?.into_rgba8())
}

#[cfg(test)]
mod tests {
    use usrdeck_core::local::Listener;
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
        std::fs::create_dir_all(dir.join("run")).unwrap();
        let socket = usrdeck_core::paths::socket_in(&dir);
        let listener = Listener::bind(&socket).unwrap();
        let (tasks, todo) = channel();
        let link = Link {
            tasks: tasks.clone(),
        };
        let (sender, news) = async_channel::unbounded();
        let path = socket.clone();
        thread::spawn(move || keep_connected(&path, &todo, &tasks, &sender, None));

        for round in 0..2 {
            let mut stream = listener.accept().unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let mut request =
                || -> Request { serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap() };
            assert!(matches!(next(&news), News::Connected), "round {round}");
            assert_eq!(request().call, Call::Status);
            let rest: Vec<_> = (0..12).map(|_| request().call).collect();
            assert_eq!(rest[11], Call::Subscribe);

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
            let mut show = |part, png: &str| {
                let png = png.to_owned();
                let event = Message::Event(Event::Picture { part, png });
                writeln!(stream, "{}", serde_json::to_string(&event).unwrap()).unwrap();
            };
            // Nobody looks for a while, so only the newest ones are left.
            for _ in 0..100 {
                show(Part::Strip, "old");
                show(Part::Key(1), &png);
            }
            show(Part::Strip, &png);
            let event = Message::Event(Event::Panel { item: None });
            writeln!(stream, "{}", serde_json::to_string(&event).unwrap()).unwrap();
            let mut show = |part, png: &str| {
                let png = png.to_owned();
                let event = Message::Event(Event::Picture { part, png });
                writeln!(stream, "{}", serde_json::to_string(&event).unwrap()).unwrap();
            };
            show(Part::Key(2), &png);
            let of = || match next(&news) {
                News::Pictures(pictures) => pictures,
                _ => panic!("no pictures"),
            };
            let first = of();
            assert!(matches!(next(&news), News::Panel(None)));
            let second = of();
            let first = first.take();
            let sizes: Vec<_> = first.iter().map(|(p, i)| (*p, i.dimensions())).collect();
            assert_eq!(sizes, [(Part::Strip, (3, 2)), (Part::Key(1), (3, 2))]);
            assert_eq!(second.take()[0].0, Part::Key(2), "after the panel");
            show(Part::Key(3), &png);
            let News::Pictures(third) = next(&news) else {
                panic!("no pictures");
            };
            assert_eq!(third.take()[0].0, Part::Key(3), "the others are taken");
            stream.shutdown().unwrap();
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
