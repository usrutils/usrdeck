// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Starts the real program with a simulated deck, in a folder of its own, and talks to it like
//! the editor does.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use base64::Engine;
use serde_json::{Value, json};
use usrdeck_core::ipc::{Call, Event, Input, Message, Outcome, Part, Request, Status};
use usrdeck_core::model::{FORMAT, Item, Look, Page, Profile, Widget};
use usrdeck_core::provider::Command as Order;

const PATIENCE: Duration = Duration::from_secs(20);

struct Daemon {
    child: Child,
    home: PathBuf,
}

impl Daemon {
    fn start() -> Self {
        Self::start_with(|_| {})
    }

    /// `prepare` gets the folder before the daemon does.
    fn start_with(prepare: impl FnOnce(&Path)) -> Self {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let home =
            std::env::temp_dir().join(format!("usrdeck-e2e-{}-{number}", std::process::id()));
        fs::create_dir_all(&home).unwrap();
        prepare(&home);
        let child = Self::command(&home).spawn().unwrap();
        Self { child, home }
    }

    fn command(home: &Path) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_usrdeckd"));
        command
            .arg("--simulate")
            .env("USRDECK_HOME", home)
            .stdin(Stdio::null());
        command
    }

    fn connect(&self) -> Client {
        let start = Instant::now();
        loop {
            if let Ok(stream) = UnixStream::connect(self.home.join("run/usrdeckd.sock")) {
                stream.set_read_timeout(Some(PATIENCE)).unwrap();
                return Client {
                    reader: BufReader::new(stream),
                    last: 0,
                    events: Vec::new(),
                };
            }
            assert!(start.elapsed() < PATIENCE, "the daemon did not start");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn ends(&mut self) -> bool {
        let start = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status.success();
            }
            assert!(start.elapsed() < PATIENCE, "the daemon did not end");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.home);
    }
}

struct Client {
    reader: BufReader<UnixStream>,
    last: u64,
    events: Vec<Event>,
}

impl Client {
    fn try_call(&mut self, call: Call) -> Outcome {
        self.last += 1;
        let request = Request {
            id: self.last,
            call,
        };
        let line = serde_json::to_string(&request).unwrap() + "\n";
        self.reader.get_mut().write_all(line.as_bytes()).unwrap();
        loop {
            match self.read() {
                Message::Reply { id, result } if id == self.last => return result,
                Message::Event(event) => self.events.push(event),
                Message::Reply { .. } => {}
            }
        }
    }

    fn call(&mut self, call: Call) -> Value {
        match self.try_call(call) {
            Outcome::Ok(value) => value,
            Outcome::Error(error) => panic!("{error}"),
        }
    }

    fn read(&mut self) -> Message {
        let mut line = String::new();
        self.reader.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn event(&mut self) -> Event {
        if !self.events.is_empty() {
            return self.events.remove(0);
        }
        loop {
            if let Message::Event(event) = self.read() {
                return event;
            }
        }
    }

    /// The next picture of this part that is not black.
    fn picture(&mut self, wanted: Part) -> image::RgbaImage {
        loop {
            if let Event::Picture { part, png } = self.event()
                && part == wanted
            {
                let picture = decode(&png);
                if picture.pixels().any(|pixel| pixel.0 != [0, 0, 0, 255]) {
                    return picture;
                }
            }
        }
    }
}

fn decode(png: &str) -> image::RgbaImage {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(png)
        .unwrap();
    image::load_from_memory(&bytes).unwrap().into_rgba8()
}

fn item(id: &str, action: &str) -> Item {
    Item {
        id: id.into(),
        action: action.into(),
        settings: json!({}),
        extras: Vec::new(),
        menu: None,
        look: Look {
            background: Some("#204060".into()),
            ..Look::default()
        },
    }
}

fn profile() -> Profile {
    let first = Page {
        id: "one".into(),
        name: "One".into(),
        keys: [(0, item("key", "missing/action"))].into(),
        strip: vec![Widget {
            x: 300,
            width: 260,
            dials: vec![1],
            item: item("widget", "missing/widget"),
        }],
        ..Page::default()
    };
    let second = Page {
        id: "two".into(),
        name: "Two".into(),
        keys: [(5, item("other", "missing/action"))].into(),
        ..Page::default()
    };
    Profile {
        format: FORMAT,
        id: "games".into(),
        name: "Games".into(),
        pages: vec![first, second],
        pinned: Page::default(),
    }
}

#[test]
fn from_a_saved_profile_to_pictures() {
    let mut daemon = Daemon::start();
    let mut client = daemon.connect();

    let status: Status = serde_json::from_value(client.call(Call::Status)).unwrap();
    assert_eq!(status.profile, "default");

    client.call(Call::Subscribe);
    assert!(client.events.is_empty(), "events came before the reply");
    let mut first = BTreeMap::new();
    while first.len() < 9 {
        if let Event::Picture { part, png } = client.event() {
            let size = decode(&png).dimensions();
            first.insert(format!("{part:?}"), size);
        }
    }
    assert_eq!(first["Strip"], (800, 100));
    assert_eq!(first["Key(7)"], (120, 120));

    client.call(Call::SaveProfile(profile()));
    client.call(Call::Command(Order::Profile { id: "games".into() }));
    let key = client.picture(Part::Key(0));
    assert_eq!(key.get_pixel(60, 3).0, [0x20, 0x40, 0x60, 255]);
    let strip = client.picture(Part::Strip);
    let color = |x| strip.get_pixel(x, 2).0;
    assert_eq!(color(299), [0, 0, 0, 255]);
    assert_eq!([color(300), color(559)], [[0x20, 0x40, 0x60, 255]; 2]);
    assert_eq!(color(560), [0, 0, 0, 255]);

    client.call(Call::Input(Input::KeyDown { key: 0 }));
    client.call(Call::Input(Input::KeyUp { key: 0 }));
    while client.event() != Event::Input(Input::KeyUp { key: 0 }) {}
    assert!(matches!(
        client.try_call(Call::Input(Input::KeyDown { key: 8 })),
        Outcome::Error(_)
    ));

    // A swipe over the empty part turns the page.
    client.call(Call::Input(Input::Swipe {
        from: (290, 50),
        to: (20, 50),
    }));
    client.picture(Part::Key(5));
    let status: Status = serde_json::from_value(client.call(Call::Status)).unwrap();
    assert_eq!(status.page, "two");

    client.call(Call::Quit);
    assert!(daemon.ends());
    assert!(!daemon.home.join("run/usrdeckd.sock").exists());
    let saved = fs::read(daemon.home.join("config/profiles/games.json")).unwrap();
    assert_eq!(
        serde_json::from_slice::<Profile>(&saved).unwrap(),
        profile()
    );

    // The next start opens the same page.
    daemon.child = Daemon::command(&daemon.home).spawn().unwrap();
    let mut client = daemon.connect();
    let status: Status = serde_json::from_value(client.call(Call::Status)).unwrap();
    assert_eq!(
        (status.profile, status.page),
        ("games".into(), "two".into())
    );
}

#[test]
fn only_one_runs_and_only_the_user_gets_in() {
    let mut daemon = Daemon::start();
    let mut client = daemon.connect();
    let mode = |path: &str| {
        let info = fs::metadata(daemon.home.join(path)).unwrap();
        info.permissions().mode() & 0o777
    };
    assert_eq!(mode("run"), 0o700);
    assert_eq!(mode("run/usrdeckd.sock"), 0o600);

    let second = Daemon::command(&daemon.home).output().unwrap();
    assert!(!second.status.success());
    assert!(String::from_utf8_lossy(&second.stderr).contains("already running"));

    // Nonsense gets an answer, and the connection goes on.
    let line = b"{\"id\":7,\"call\":\"dance\"}\n";
    client.reader.get_mut().write_all(line).unwrap();
    assert!(matches!(
        client.read(),
        Message::Reply {
            id: 7,
            result: Outcome::Error(_)
        }
    ));
    client.call(Call::Status);

    let id = daemon.child.id().to_string();
    let killed = Command::new("kill").args(["-TERM", &id]).status().unwrap();
    assert!(killed.success());
    assert!(daemon.ends());
}

fn is_running(process: &str) -> bool {
    // A process that ended but was not collected is a zombie, with the state Z.
    let stat = fs::read_to_string(format!("/proc/{process}/stat")).unwrap_or_default();
    let state = stat
        .rsplit(") ")
        .next()
        .and_then(|rest| rest.chars().next());
    state.is_some_and(|state| state != 'Z')
}

/// The unit leaves all of this to the daemon, see `KillMode` in usrdeckd.service.
#[test]
fn a_stop_ends_plugins_but_not_what_a_key_started() {
    let mut daemon = Daemon::start_with(|home| {
        let folder = home.join("data/plugins/counter.usrdeck");
        fs::create_dir_all(&folder).unwrap();
        let source = Path::new(env!("CARGO_MANIFEST_DIR"));
        let source = source.join("../../examples/plugins/counter.usrdeck");
        fs::copy(source.join("plugin.toml"), folder.join("plugin.toml")).unwrap();
        // Tells its number, and then goes on as usual.
        let program = fs::read_to_string(source.join("main.py")).unwrap();
        let start = "import os\nopen('process', 'w').write(str(os.getpid()))\n";
        fs::write(folder.join("main.py"), format!("{start}{program}")).unwrap();
    });
    let mut client = daemon.connect();
    let read = |path: PathBuf| {
        let start = Instant::now();
        loop {
            let text = fs::read_to_string(&path).unwrap_or_default();
            if !text.trim().is_empty() {
                return text.trim().to_owned();
            }
            assert!(
                start.elapsed() < PATIENCE,
                "{} is not there",
                path.display()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    };

    let started = daemon.home.join("started");
    let mut profile = profile();
    let mut run = item("run", "builtin/run");
    let line = format!("echo $$ > '{}'; exec sleep 60", started.display());
    run.settings = json!({ "command": line });
    let page = &mut profile.pages[0];
    page.keys = [(0, run), (1, item("count", "counter/count"))].into();
    page.strip.clear();
    client.call(Call::Subscribe);
    client.call(Call::SaveProfile(profile));
    client.call(Call::Command(Order::Profile { id: "games".into() }));
    client.picture(Part::Key(1));
    let plugin = read(daemon.home.join("data/plugins/counter.usrdeck/process"));
    client.call(Call::Input(Input::KeyDown { key: 0 }));
    client.call(Call::Input(Input::KeyUp { key: 0 }));
    let command = read(started);
    assert!(is_running(&plugin) && is_running(&command));

    let id = daemon.child.id().to_string();
    Command::new("kill").args(["-TERM", &id]).status().unwrap();
    assert!(daemon.ends());
    let (plugin, command_runs) = (is_running(&plugin), is_running(&command));
    Command::new("kill").arg(&command).status().unwrap();
    assert!(!plugin, "the plugin still runs");
    assert!(command_runs, "the command was ended too");
}
