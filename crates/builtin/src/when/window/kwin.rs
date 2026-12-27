// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! KWin runs a script of ours as long as somebody wants to know. It sends the name of the program
//! to us and to nobody else. The script is loaded for this moment only: KWin does not keep it, and
//! its settings stay as they are.

use std::fs;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use futures_lite::{StreamExt, future};
use usrdeck_core::paths;
use zbus::message::Header;
use zbus::{Connection, MatchRule, MessageStream, interface};

use super::{End, Front, Tell, names_of, wait};

const KWIN: &str = "org.kde.KWin";
const BUS: &str = "org.freedesktop.DBus";
const PATH: &str = "/org/usrutils/usrdeck/Window";
const PATIENCE: Duration = Duration::from_secs(2);
const START: &str = "usrdeck-window-";

/// `ADDRESS` is our own connection. Nobody else can have it.
const SCRIPT: &str = r#"
let known = null;
function tell() {
    const window = workspace.activeWindow;
    const name = window ? String(window.desktopFileName || window.resourceClass || "") : "";
    callDBus("ADDRESS", "/org/usrutils/usrdeck/Window", "org.usrutils.usrdeck.Window", "Front", name);
}
function follow(window) {
    if (known) {
        known.desktopFileNameChanged.disconnect(tell);
        known.windowClassChanged.disconnect(tell);
    }
    known = window;
    if (known) {
        known.desktopFileNameChanged.connect(tell);
        known.windowClassChanged.connect(tell);
    }
    tell();
}
workspace.windowActivated.connect(follow);
workspace.windowRemoved.connect((window) => { if (window === known) known = null; });
follow(workspace.activeWindow);
"#;

/// Hears what the script says.
struct Ear {
    /// The unique name of KWin.
    kwin: String,
    names: async_channel::Sender<String>,
}

#[interface(name = "org.usrutils.usrdeck.Window", introspection_docs = false)]
impl Ear {
    fn front(&self, #[zbus(header)] header: Header<'_>, name: String) {
        // Any program could call this.
        if header
            .sender()
            .is_some_and(|sender| sender.as_str() == self.kwin)
        {
            let _ = self.names.try_send(name);
        }
    }
}

/// The scripts of this usrdeck, and of one that crashed. The name is the same in KWin.
pub(super) fn folder() -> PathBuf {
    let socket = paths::socket();
    socket.parent().map(Into::into).unwrap_or_default()
}

/// Takes away what a crash has left in KWin. Without such a file it does nothing.
pub fn clean() {
    let files = fs::read_dir(folder()).into_iter().flatten().flatten();
    let names = files.filter_map(|file| {
        let name = file.file_name().into_string().ok()?;
        let name = name.strip_suffix(".js")?;
        name.starts_with(START).then(|| name.to_owned())
    });
    let names: Vec<String> = names.collect();
    if names.is_empty() {
        return;
    }
    let _ = zbus::block_on(async {
        let bus = connect().await?;
        for name in &names {
            unload(&bus, name).await;
        }
        zbus::Result::Ok(())
    });
}

async fn connect() -> zbus::Result<Connection> {
    let bus = zbus::connection::Builder::session();
    bus.method_timeout(PATIENCE).build().await
}

async fn unload(bus: &Connection, name: &str) {
    let scripting = Some("org.kde.kwin.Scripting");
    // If KWin is gone, its scripts are, too.
    let _ = bus
        .call_method(Some(KWIN), "/Scripting", scripting, "unloadScript", &name)
        .await;
    let _ = fs::remove_file(folder().join(format!("{name}.js")));
}

/// None: this is not KWin.
pub fn look(stopped: &UnixStream, tell: Tell) -> Option<End> {
    // A thread that only waits for the end, because the bus waits in its own way.
    let (sender, end) = async_channel::bounded::<()>(1);
    let copy = stopped.try_clone().ok()?;
    let (over, is_over) = UnixStream::pair().ok()?;
    std::thread::scope(|scope| {
        scope.spawn(move || {
            wait_for_both(&copy, &is_over);
            drop(sender);
        });
        let result = zbus::block_on(talk(&end, tell));
        drop(over);
        match result {
            Ok(end) => end,
            Err(_) => Some(End::Lost),
        }
    })
}

fn wait_for_both(stopped: &UnixStream, is_over: &UnixStream) {
    use std::os::fd::AsFd;
    // Either of them has something to read, or its other end is gone.
    let _ = wait(Some(is_over.as_fd()), stopped, None);
}

async fn talk(end: &async_channel::Receiver<()>, tell: Tell<'_>) -> zbus::Result<Option<End>> {
    let Ok(bus) = connect().await else {
        return Ok(None);
    };
    let owners = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(BUS)
        .interface(BUS)
        .member("NameOwnerChanged")
        .arg(0, KWIN)
        .build()?;
    let mut owners = MessageStream::for_match_rule(owners, &bus, None).await?;
    let owner = bus
        .call_method(
            Some(BUS),
            "/org/freedesktop/DBus",
            Some(BUS),
            "GetNameOwner",
            &KWIN,
        )
        .await;
    let Ok(kwin) = owner.and_then(|reply| reply.body().deserialize::<String>()) else {
        return Ok(None);
    };
    let (names, heard) = async_channel::unbounded();
    bus.object_server().at(PATH, Ear { kwin, names }).await?;
    let address = bus.unique_name().map(ToString::to_string);
    let script = SCRIPT.replace("ADDRESS", &address.unwrap_or_default());
    let name = format!("{START}{}", std::process::id());
    let result = follow(&bus, &name, &script, tell, &heard, end, &mut owners).await;
    unload(&bus, &name).await;
    result.map(Some)
}

async fn follow(
    bus: &Connection,
    name: &str,
    script: &str,
    tell: Tell<'_>,
    heard: &async_channel::Receiver<String>,
    end: &async_channel::Receiver<()>,
    owners: &mut MessageStream,
) -> zbus::Result<End> {
    let file = folder().join(format!("{name}.js"));
    fs::write(&file, script).map_err(|error| zbus::Error::Failure(error.to_string()))?;
    let path = file.to_string_lossy().into_owned();
    let scripting = Some("org.kde.kwin.Scripting");
    let reply = bus
        .call_method(
            Some(KWIN),
            "/Scripting",
            scripting,
            "loadScript",
            &(&path, name),
        )
        .await?;
    let number: i32 = reply.body().deserialize()?;
    let object = format!("/Scripting/Script{number}");
    bus.call_method(
        Some(KWIN),
        object.as_str(),
        Some("org.kde.kwin.Script"),
        "run",
        &(),
    )
    .await?;
    enum Next {
        Stop,
        /// KWin ended or is another one now.
        Lost,
        Name(Option<String>),
    }
    loop {
        let stop = async {
            let _ = end.recv().await;
            Next::Stop
        };
        let lost = async {
            owners.next().await;
            Next::Lost
        };
        let name = async { Next::Name(heard.recv().await.ok()) };
        match future::or(stop, future::or(lost, name)).await {
            Next::Stop => return Ok(End::Stopped),
            Next::Lost | Next::Name(None) => return Ok(End::Lost),
            Next::Name(Some(name)) => {
                let front: Front = Ok(names_of(&name));
                if !tell(front) {
                    return Ok(End::Stopped);
                }
            }
        }
    }
}
