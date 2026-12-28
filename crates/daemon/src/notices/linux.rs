// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Reads along on the session bus. The bus gives a monitor a copy of what others send, so the
//! notification service of the desktop stays the only one that answers.

mod icons;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};
use futures_lite::{StreamExt, future};
use image::RgbaImage;
use zbus::connection::Builder;
use zbus::fdo::MonitoringProxy;
use zbus::{Connection, MatchRule, Message, MessageStream, OwnedVariant};

use super::{Notice, SIDE};

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
/// A desktop that hangs must not hold up the next one for long.
const PATIENCE: Duration = Duration::from_secs(2);
/// Until the next try when the bus ends.
const PAUSE: Duration = Duration::from_secs(10);
/// More than this in a second are left out before anybody looks at them.
const MOST: u32 = 10;
const LARGEST_FILE: u64 = 16 * 1024 * 1024;

/// Listens until it is dropped.
pub struct Listener {
    _stop: Sender<()>,
}

impl Listener {
    pub fn start(tell: impl Fn(Notice) + Send + 'static) -> Result<Self, String> {
        Self::start_on(None, tell)
    }

    /// `address` is the bus of a test.
    fn start_on(
        address: Option<String>,
        tell: impl Fn(Notice) + Send + 'static,
    ) -> Result<Self, String> {
        let (stop, stopped) = async_channel::bounded(1);
        let thread = std::thread::Builder::new().name("notices".into());
        let work = move || {
            let mut is_told = false;
            loop {
                let listen = async {
                    let result = listen(address.as_deref(), &tell).await;
                    Some(
                        result
                            .err()
                            .map_or_else(String::new, |error| error.to_string()),
                    )
                };
                let Some(problem) = zbus::block_on(future::or(ended(&stopped), listen)) else {
                    return;
                };
                if !std::mem::replace(&mut is_told, true) {
                    eprintln!("usrdeckd: cannot hear notifications: {problem}");
                }
                std::thread::sleep(PAUSE);
            }
        };
        thread.spawn(work).map_err(|error| error.to_string())?;
        Ok(Self { _stop: stop })
    }
}

/// None, as soon as the listener is dropped.
async fn ended<T>(stopped: &Receiver<()>) -> Option<T> {
    let _ = stopped.recv().await;
    None
}

async fn connect(address: Option<&str>) -> zbus::Result<Connection> {
    let bus = address.map_or_else(Builder::session, Builder::address);
    bus.method_timeout(PATIENCE).build().await
}

/// Until the bus is gone.
async fn listen(address: Option<&str>, tell: &impl Fn(Notice)) -> zbus::Result<()> {
    // The monitor cannot send anything any more, so questions need a second connection.
    let asking = connect(address).await?;
    let bus = connect(address).await?;
    let sent = MatchRule::builder()
        .msg_type(zbus::message::Type::MethodCall)
        .interface(SERVICE)
        .member("Notify")
        .build()?;
    let mut messages = MessageStream::from(&bus);
    MonitoringProxy::new(&bus)
        .await?
        .become_monitor(&[sent], 0)
        .await?;
    let (mut second, mut count) = (Instant::now(), 0);
    while let Some(message) = messages.next().await {
        let message = message?;
        let header = message.header();
        // Before the bus makes it a monitor, other messages can come too.
        let is_notice = header.message_type() == zbus::message::Type::MethodCall
            && header.member().is_some_and(|member| member == "Notify");
        if !is_notice {
            continue;
        }
        if second.elapsed() >= Duration::from_secs(1) {
            (second, count) = (Instant::now(), 0);
        }
        count += 1;
        if count > MOST || is_quiet(&asking).await {
            continue;
        }
        if let Some(notice) = read(&message) {
            tell(notice);
        }
    }
    Err(zbus::Error::InvalidReply)
}

/// "Do not disturb" is on. Plasma has a property for that, and GNOME a setting. A desktop that
/// knows neither counts as not quiet, but one that does not answer in time as quiet.
async fn is_quiet(bus: &Connection) -> bool {
    let properties = Some("org.freedesktop.DBus.Properties");
    let question = (SERVICE, "Inhibited");
    let answer = bus.call_method(Some(SERVICE), PATH, properties, "Get", &question);
    match answer.await {
        Ok(reply) => {
            let value = reply.body().deserialize::<OwnedVariant>().ok();
            value.is_some_and(|value| bool::try_from(value).unwrap_or(false))
        }
        Err(zbus::Error::MethodError(..)) => {
            let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
            desktop.split(':').any(|name| name == "GNOME") && has_no_banners()
        }
        Err(_) => true,
    }
}

fn has_no_banners() -> bool {
    let mut ask = Command::new("gsettings");
    ask.args(["get", "org.gnome.desktop.notifications", "show-banners"]);
    let answer = ask.stdin(Stdio::null()).stderr(Stdio::null()).output();
    answer.is_ok_and(|answer| answer.stdout.trim_ascii() == b"false")
}

type Hints = HashMap<String, OwnedVariant>;

fn read(message: &Message) -> Option<Notice> {
    type Body = (String, u32, String, String, String, Vec<String>, Hints, i32);
    let body = message.body();
    let (app, replaces, icon, title, text, _, mut hints, _): Body = body.deserialize().ok()?;
    let entry = hints
        .remove("desktop-entry")
        .and_then(|entry| String::try_from(entry).ok());
    let entry = entry.unwrap_or_default();
    let app = if app.trim().is_empty() { &entry } else { &app };
    let urgency = hints
        .remove("urgency")
        .and_then(|urgency| u8::try_from(urgency).ok());
    Some(Notice {
        picture: picture(&mut hints, &icon, &entry),
        is_urgent: urgency == Some(2),
        is_update: replaces != 0,
        ..Notice::new(app, &title, &text)
    })
}

/// In the order of the specification. Some programs still use the old names.
fn picture(hints: &mut Hints, icon: &str, entry: &str) -> Option<RgbaImage> {
    let mut take = |names: [&str; 2]| names.into_iter().find_map(|name| hints.remove(name));
    let data = take(["image-data", "image_data"]);
    let path = take(["image-path", "image_path"]);
    let old = take(["icon_data", "icon_data"]);
    let path = path.and_then(|path| String::try_from(path).ok());
    let of_path = |text: &str| file(text).and_then(|file| open(&file));
    data.and_then(pixels)
        .or_else(|| of_path(&path?))
        .or_else(|| of_path(icon))
        .or_else(|| old.and_then(pixels))
        .or_else(|| open(&icons::of_program(entry)?))
}

/// From a path, a `file:` address or the name of an icon.
fn file(text: &str) -> Option<PathBuf> {
    if let Some(path) = text.strip_prefix("file://") {
        let path = percent(path);
        return Some(PathBuf::from(path)).filter(|path| path.is_absolute());
    }
    if text.starts_with('/') {
        return Some(text.into());
    }
    icons::find(text)
}

fn percent(text: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = text.as_bytes();
    while let [first, tail @ ..] = rest {
        let code = tail.get(..2).filter(|_| *first == b'%');
        let code = code.and_then(|code| std::str::from_utf8(code).ok());
        match code.and_then(|code| u8::from_str_radix(code, 16).ok()) {
            Some(byte) => {
                bytes.push(byte);
                rest = &tail[2..];
            }
            None => {
                bytes.push(*first);
                rest = tail;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn open(path: &Path) -> Option<RgbaImage> {
    let bytes = usrdeck_pictures::read_file(path, LARGEST_FILE).ok()?;
    usrdeck_pictures::small(&bytes, SIDE).ok()
}

/// `image-data`: width, height, bytes of a row, whether there is alpha, bits of a color, colors.
fn pixels(data: OwnedVariant) -> Option<RgbaImage> {
    type Data = (i32, i32, i32, bool, i32, i32, Vec<u8>);
    let (width, height, row, has_alpha, bits, colors, bytes) = Data::try_from(data).ok()?;
    let size = |number: i32| usize::try_from(number).ok().filter(|number| *number > 0);
    let (width, height, row, colors) = (size(width)?, size(height)?, size(row)?, size(colors)?);
    if bits != 8 || colors != 3 + usize::from(has_alpha) || row < width.checked_mul(colors)? {
        return None;
    }
    // The last row can be shorter.
    if bytes.len() < row.checked_mul(height - 1)?.checked_add(width * colors)? {
        return None;
    }
    let rows = bytes.chunks(row).take(height);
    let pixels = rows.flat_map(|row| row[..width * colors].chunks_exact(colors));
    let pixels = pixels.flat_map(|pixel| {
        let alpha = pixel.get(3).copied().unwrap_or(255);
        [pixel[0], pixel[1], pixel[2], alpha]
    });
    let image = RgbaImage::from_raw(width as u32, height as u32, pixels.collect())?;
    Some(usrdeck_pictures::shrink(image, SIDE))
}
