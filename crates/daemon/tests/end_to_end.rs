// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Starts the real program with a simulated deck, in a folder of its own, and talks to it like
//! the editor does.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use base64::Engine;
use serde_json::{Value, json};
use usrdeck_core::catalog::{Browser, IS_OFF, InstallFrom, Question};
use usrdeck_core::deck::{DeckDetails, DeckStatus};
use usrdeck_core::ipc::{Call, Event, Input, Message, Outcome, Part, Request, Settings, Status};
use usrdeck_core::local::Stream;
use usrdeck_core::model::{FORMAT, Item, Look, Page, Profile, Widget};
use usrdeck_core::paths;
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

    fn start_decks(models: &str) -> Self {
        Self::start_all(models, |_| {})
    }

    /// `prepare` gets the folder before the daemon does.
    fn start_with(prepare: impl FnOnce(&Path)) -> Self {
        Self::start_all("plus", prepare)
    }

    fn start_all(models: &str, prepare: impl FnOnce(&Path)) -> Self {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let home =
            std::env::temp_dir().join(format!("usrdeck-e2e-{}-{number}", std::process::id()));
        fs::create_dir_all(&home).unwrap();
        prepare(&home);
        let child = Self::command(&home, models).spawn().unwrap();
        Self { child, home }
    }

    fn command(home: &Path, models: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_usrdeckd"));
        command
            .arg(format!("--simulate={models}"))
            .env("USRDECK_HOME", home)
            // Not the player of whoever runs this test.
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nowhere")
            .stdin(Stdio::null());
        command
    }

    fn connect(&self) -> Client {
        let start = Instant::now();
        loop {
            if let Ok(stream) = Stream::connect(&paths::socket_in(&self.home)) {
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

    /// As the system does it, not over the socket.
    fn ask_to_end(&self) {
        let id = self.child.id().to_string();
        let mut command = if cfg!(windows) {
            let mut command = Command::new("taskkill");
            command.args(["/PID", &id]);
            command
        } else {
            let mut command = Command::new("kill");
            command.args(["-TERM", &id]);
            command
        };
        assert!(command.status().unwrap().success());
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
    reader: BufReader<Stream>,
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
        links: Vec::new(),
        size: usrdeck_core::span::KeySize::default(),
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
        soundboards: Vec::new(),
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
    assert!(!&paths::socket_in(&daemon.home).exists());
    let saved = fs::read(daemon.home.join("config/profiles/games.json")).unwrap();
    assert_eq!(
        serde_json::from_slice::<Profile>(&saved).unwrap(),
        profile()
    );

    // The next start opens the same page.
    daemon.child = Daemon::command(&daemon.home, "plus").spawn().unwrap();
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
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &str| {
            let info = fs::metadata(daemon.home.join(path)).unwrap();
            info.permissions().mode() & 0o777
        };
        assert_eq!(mode("run"), 0o700);
        assert_eq!(mode("run/usrdeckd.sock"), 0o600);
    }

    let second = Daemon::command(&daemon.home, "plus").output().unwrap();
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

    daemon.ask_to_end();
    assert!(daemon.ends());
}

#[cfg(target_os = "linux")]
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
#[cfg(target_os = "linux")]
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

    daemon.ask_to_end();
    assert!(daemon.ends());
    let (plugin, command_runs) = (is_running(&plugin), is_running(&command));
    Command::new("kill").arg(&command).status().unwrap();
    assert!(!plugin, "the plugin still runs");
    assert!(command_runs, "the command was ended too");
}

#[test]
fn programs_choose_a_deck() {
    let daemon = Daemon::start_decks("plus,plus-xl");
    let (mut first, mut second) = (daemon.connect(), daemon.connect());
    let decks = |client: &mut Client| -> Vec<DeckStatus> {
        serde_json::from_value(client.call(Call::Decks)).unwrap()
    };
    let start = Instant::now();
    while decks(&mut first).len() < 2 {
        assert!(start.elapsed() < PATIENCE);
        std::thread::sleep(Duration::from_millis(10));
    }
    let all = decks(&mut first);
    let ids: Vec<&str> = all.iter().map(|deck| deck.deck.id.as_str()).collect();
    assert_eq!(ids, ["simulated", "simulated-plus-xl"]);
    assert!(all[0].is_chosen && !all[1].is_chosen);

    first.call(Call::Subscribe);
    second.call(Call::Subscribe);
    let deck = Some("simulated-plus-xl".to_owned());
    second.call(Call::UseDeck { deck });
    assert!(decks(&mut second)[1].is_chosen);
    let unknown = Some("nothing".to_owned());
    let result = second.try_call(Call::UseDeck { deck: unknown });
    assert!(matches!(result, Outcome::Error(_)));

    // All pictures of the new one come, also those that are empty.
    let mut keys = 0;
    let strip = loop {
        if let Event::Picture { part, png } = second.event() {
            match part {
                Part::Key(key) if key >= 8 => keys += 1,
                Part::Strip if keys > 0 => break decode(&png),
                _ => {}
            }
        }
    };
    assert_eq!((keys, strip.dimensions()), (28, (1200, 100)));

    // Input and pages belong to one deck.
    second.call(Call::SaveProfile(profile()));
    second.call(Call::Command(Order::Profile { id: "games".into() }));
    second.call(Call::Input(Input::KeyDown { key: 35 }));
    let result = first.try_call(Call::Input(Input::KeyDown { key: 35 }));
    assert!(matches!(result, Outcome::Error(_)));
    let status = |client: &mut Client| -> Status {
        serde_json::from_value(client.call(Call::Status)).unwrap()
    };
    assert_eq!(status(&mut first).profile, "default");
    let own = status(&mut second);
    assert_eq!((own.profile.as_str(), own.page.as_str()), ("games", "one"));
    assert!(
        !first
            .events
            .contains(&Event::Input(Input::KeyDown { key: 35 }))
    );

    let details: DeckDetails = serde_json::from_value(second.call(Call::DeckDetails)).unwrap();
    assert_eq!((details.deck.dials, details.limit), (6, 30));
    assert!(details.traffic.pictures >= 37 && details.traffic.bytes > 0);
    assert_eq!((details.is_slowed, details.processor), (false, None));
    assert!(details.facts.connected.is_some());
}

#[test]
fn the_processor_is_watched_only_when_somebody_wants_it() {
    let daemon = Daemon::start();
    let mut client = daemon.connect();
    let settings = Settings {
        slow_when_busy: true,
        busy_limit: 100,
        ..Settings::default()
    };
    client.call(Call::SaveSettings(settings));
    let start = Instant::now();
    loop {
        let details: DeckDetails = serde_json::from_value(client.call(Call::DeckDetails)).unwrap();
        if let Some(percent) = details.processor {
            assert!(percent <= 100);
            break;
        }
        assert!(start.elapsed() < PATIENCE);
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn lists_fonts_and_reads_icon_packs_again() {
    let daemon = Daemon::start();
    let mut client = daemon.connect();
    let fonts: Vec<String> = serde_json::from_value(client.call(Call::Fonts)).unwrap();
    assert!(fonts.is_sorted_by_key(|font| font.to_lowercase()));
    assert_eq!(client.call(Call::ReloadIcons), Value::Null);
}

#[test]
fn a_plugin_that_comes_with_usrdeck_can_be_removed() {
    let mut daemon = Daemon::start();
    let mut client = daemon.connect();
    let actions = |client: &mut Client| {
        let actions = client.call(Call::Actions);
        let actions = actions.as_array().unwrap().iter();
        let of_spotify =
            actions.filter(|info| info["id"].as_str().unwrap().starts_with("spotify/"));
        of_spotify.count()
    };
    let start = Instant::now();
    while actions(&mut client) == 0 {
        assert!(start.elapsed() < PATIENCE);
        std::thread::sleep(Duration::from_millis(10));
    }
    let spotify = |client: &mut Client| {
        let plugins = client.call(Call::Plugins);
        let plugins = plugins.as_array().unwrap().iter();
        let mut found = plugins.filter(|plugin| plugin["id"] == "spotify").cloned();
        found.next().unwrap()
    };
    let info = spotify(&mut client);
    assert_eq!(
        (&info["kind"], &info["running"]),
        (&json!("built-in"), &json!(true))
    );

    // Its sister is a plugin of its own.
    let plugins = client.call(Call::Plugins);
    let mut plugins = plugins.as_array().unwrap().iter();
    let tidal = plugins.find(|plugin| plugin["id"] == "tidal").unwrap();
    assert_eq!(
        (&tidal["kind"], &tidal["name"]),
        (&json!("built-in"), &json!("Tidal"))
    );
    assert!(
        daemon
            .home
            .join("data/plugins/tidal.usrdeck/icon.svg")
            .exists()
    );

    let mut profile: Profile =
        serde_json::from_value(client.call(Call::Profiles)[0].clone()).unwrap();
    profile.pages[0].keys.insert(0, item("song", "spotify/now"));
    client.call(Call::SaveProfile(profile.clone()));
    client.call(Call::Subscribe);
    let id = || "spotify".to_owned();
    let folder = daemon.home.join("data/plugins/spotify.usrdeck");
    assert!(folder.join("plugin.toml").exists() && folder.join("icon.svg").exists());
    client.call(Call::RemovePlugin { id: id() });
    assert!(!folder.exists());
    assert_eq!(actions(&mut client), 0);
    assert!(daemon.home.join("data/plugins/tidal.usrdeck").exists());
    // Before that, others can tell that they have started.
    let told = loop {
        if let Event::Plugins(plugins) = client.event() {
            let mut plugins = plugins.into_iter();
            let told = plugins.find(|plugin| plugin.id == "spotify").unwrap();
            if told.removed {
                break told;
            }
        }
    };
    assert!(!told.running && told.problem.is_none());
    // The item is still there, and the plugin stays away after a new start.
    let saved = client.call(Call::Profiles)[0].clone();
    assert_eq!(serde_json::from_value::<Profile>(saved).unwrap(), profile);
    client.call(Call::Quit);
    assert!(daemon.ends());
    daemon.child = Daemon::command(&daemon.home, "plus").spawn().unwrap();
    let mut client = daemon.connect();
    assert_eq!(actions(&mut client), 0);
    assert_eq!(spotify(&mut client)["removed"], true);

    client.call(Call::AddPlugin { id: id() });
    let start = Instant::now();
    while actions(&mut client) == 0 {
        assert!(start.elapsed() < PATIENCE);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(spotify(&mut client)["running"], true);
    assert!(folder.exists());

    // A changed folder is off after the next look, and its files are kept.
    fs::write(folder.join("plugin.toml"), "name = 'Mine'").unwrap();
    client.call(Call::ReloadPlugins);
    let info = spotify(&mut client);
    assert_eq!(
        (&info["changed"], &info["running"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(actions(&mut client), 0);
    client.call(Call::AddPlugin { id: id() });
    let old = folder.with_extension("usrdeck.old").join("plugin.toml");
    assert_eq!(fs::read_to_string(old).unwrap(), "name = 'Mine'");
    let start = Instant::now();
    while actions(&mut client) == 0 {
        assert!(start.elapsed() < PATIENCE);
        std::thread::sleep(Duration::from_millis(10));
    }
    for id in ["builtin", "nothing"] {
        let result = client.try_call(Call::RemovePlugin { id: id.into() });
        assert!(matches!(result, Outcome::Error(_)), "{id}");
    }
}

/// With the conditions that come with usrdeck.
#[test]
fn an_if_block_follows_a_file() {
    let daemon = Daemon::start();
    let file = daemon.home.join("sign");
    let mut client = daemon.connect();
    // Their provider tells them in a moment.
    let start = Instant::now();
    while !client
        .call(Call::Conditions)
        .to_string()
        .contains("when/file")
    {
        assert!(start.elapsed() < PATIENCE);
        std::thread::sleep(Duration::from_millis(20));
    }
    client.call(Call::Subscribe);
    let test = json!({ "id": "t", "kind": "when/file", "settings": { "path": file } });
    let mut profile = profile();
    profile.pages[0].blocks = vec![
        serde_json::from_value(json!({
            "id": "block",
            "keys": [4],
            "branches": [
                { "id": "yes", "when": test, "keys": { "4": item("yes", "missing/action") } },
                { "id": "else", "keys": { "4": item("else", "missing/action") } },
            ],
        }))
        .unwrap(),
    ];
    client.call(Call::SaveProfile(profile));
    client.call(Call::Command(Order::Profile { id: "games".into() }));
    let mut wait = |open, value| {
        loop {
            if let Event::Block(state) = client.event()
                && (state.open, state.tests[0].value) == (Some(open), Some(value))
            {
                break;
            }
        }
    };
    wait(1, false);
    fs::write(&file, "").unwrap();
    wait(0, true);
    fs::remove_file(&file).unwrap();
    wait(1, false);
}

/// Nothing is installed before the yes, and only the program that asked can give it.
#[test]
fn a_plugin_from_a_folder_is_installed_after_a_question() {
    let daemon = Daemon::start();
    let mut client = daemon.connect();
    let folder = daemon.home.join("drive.usrdeck");
    fs::create_dir(&folder).unwrap();
    let about = "name = 'Drive'\nversion = '1.0'\ncommand = ['./run']\n[[actions]]\n\
        id = 'a'\nname = 'A'\nplaces = ['key']\n";
    fs::write(folder.join("plugin.toml"), about).unwrap();
    fs::write(folder.join("run"), "#!/bin/sh\ntouch started\ncat\n").unwrap();
    // The ending says what is a program on Windows.
    fs::write(folder.join("run.exe"), "").unwrap();
    let prepare = |client: &mut Client| {
        let from = InstallFrom::File(folder.display().to_string());
        let question = client.call(Call::PrepareInstall { from });
        serde_json::from_value::<Question>(question).unwrap()
    };
    let confirm = |client: &mut Client, question: &Question, trust| {
        let ticket = question.ticket.clone();
        client.try_call(Call::ConfirmInstall { ticket, trust })
    };
    let place = daemon.home.join("data/plugins/drive.usrdeck");
    let drafts = || {
        let items = fs::read_dir(daemon.home.join("data/drafts"));
        items.into_iter().flatten().count()
    };

    let question = prepare(&mut client);
    assert_eq!((&*question.name, question.needs_trust), ("Drive", true));
    assert!(!place.exists() && drafts() == 1);
    let mut other = daemon.connect();
    for (client, trust) in [(&mut other, true), (&mut client, false)] {
        let result = confirm(client, &question, trust);
        assert!(matches!(result, Outcome::Error(_)));
    }
    let ticket = Some(question.ticket.clone());
    client.call(Call::CancelInstall { ticket });
    assert!(matches!(
        confirm(&mut client, &question, true),
        Outcome::Error(_)
    ));
    assert!(!place.exists() && drafts() == 0);

    // Whoever goes away does not install anything.
    prepare(&mut other);
    drop(other);
    let start = Instant::now();
    while drafts() > 0 {
        assert!(start.elapsed() < PATIENCE);
        std::thread::sleep(Duration::from_millis(10));
    }

    let question = prepare(&mut client);
    assert!(matches!(
        confirm(&mut client, &question, true),
        Outcome::Ok(_)
    ));
    assert!(matches!(
        confirm(&mut client, &question, true),
        Outcome::Error(_)
    ));
    assert!(place.join("plugin.toml").exists() && drafts() == 0);
    let info = |client: &mut Client, name: &str| {
        let plugins = client.call(Call::Plugins);
        let mut plugins = plugins.as_array().unwrap().iter();
        plugins.find(|info| info["name"] == name).unwrap().clone()
    };
    assert!(info(&mut client, "Drive")["problem"].is_null());
    // Its program runs only when something of it is on the deck.
    assert!(!place.join("started").exists());

    // Other plugins cannot lose their name to it.
    let taken = daemon.home.join("spotify.usrdeck");
    fs::rename(&folder, &taken).unwrap();
    let from = InstallFrom::File(taken.display().to_string());
    let result = client.try_call(Call::PrepareInstall { from });
    assert!(matches!(result, Outcome::Error(error) if error.contains("spotify")));

    client.call(Call::RemovePlugin { id: "drive".into() });
    assert!(!place.exists());

    // One without a program for this system says so before, after and in the list.
    let folder = daemon.home.join("other.usrdeck");
    fs::create_dir(&folder).unwrap();
    let about = "name = 'Other'\ncommand = ['./gone']";
    fs::write(folder.join("plugin.toml"), about).unwrap();
    let from = InstallFrom::File(folder.display().to_string());
    let question = client.call(Call::PrepareInstall { from });
    let question: Question = serde_json::from_value(question).unwrap();
    let reason = question.problem.clone().unwrap();
    assert!(reason.contains("./gone"), "{reason}");
    let Outcome::Ok(installed) = confirm(&mut client, &question, true) else {
        panic!("it is a plugin");
    };
    assert!(installed["notes"][0].as_str().unwrap().contains(&reason));
    assert_eq!(info(&mut client, "Other")["problem"], *reason);
}

#[test]
fn the_plugin_browser_is_off_at_first() {
    let daemon = Daemon::start();
    let mut client = daemon.connect();
    let browser: Browser = serde_json::from_value(client.call(Call::Browser)).unwrap();
    assert!(!browser.enabled && !browser.is_custom);
    for call in [
        Call::PluginCatalog { refresh: true },
        Call::PluginUpdates { refresh: true },
        Call::PluginPreview { id: "dice".into() },
        Call::PrepareInstall {
            from: InstallFrom::Catalog("dice".into()),
        },
    ] {
        let result = client.try_call(call);
        assert!(matches!(result, Outcome::Error(error) if error == IS_OFF));
    }
    let address = Some("http://plugins.example/index.json".to_owned());
    let result = client.try_call(Call::SetPluginSource { address });
    assert!(matches!(result, Outcome::Error(_)));
    let address = Some("https://plugins.example/index.json".to_owned());
    client.call(Call::SetPluginSource { address });
    assert!(client.call(Call::Browser)["is_custom"] == true);
    client.call(Call::SetPluginSource { address: None });
    assert!(client.call(Call::Browser)["is_custom"] == false);
}
