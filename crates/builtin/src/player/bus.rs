// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Talks to the players over MPRIS on the session bus. Players tell what changes, so there is
//! one thread that waits, and only while something is shown.

use std::collections::HashMap;
use std::time::Duration;

use futures_lite::{StreamExt, future};
use zbus::message::{Flags, Type};
use zbus::names::BusName;
use zbus::zvariant::{OwnedVariant, Variant};
use zbus::{Connection, MatchRule, Message, MessageStream, ObjectPath};

use super::state::{Repeat, Status};
use crate::worker::{Number, spawn};

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// A player that hangs must not hold up the others for long.
const PATIENCE: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    PlayPause,
    Play,
    Pause,
    Next,
    Previous,
    Shuffle(bool),
    Repeat(Repeat),
    Volume(f64),
    /// In microseconds. The track has to be the one that plays.
    Seek {
        track: String,
        to: i64,
        /// The same as a way from where it plays now, for players that know only that.
        by: i64,
    },
    /// Tell the position again.
    Position,
}

/// What a player said. Fields that it did not name are None.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    pub status: Option<Status>,
    pub shuffle: Option<bool>,
    pub repeat: Option<Repeat>,
    pub volume: Option<f64>,
    pub rate: Option<f64>,
    pub can_seek: Option<bool>,
    pub track: Option<Track>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// In microseconds, 0 if it is unknown.
    pub length: i64,
    pub art: String,
}

/// Players are named by the end of their bus name, such as `spotify`.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    Changed(String, Change),
    Position(String, i64),
    Gone(String),
    /// All players that were there in the beginning have been told.
    Ready,
    /// The bus is gone, and all players with it.
    Lost,
}

/// The connection ends when this is dropped.
pub struct Bus {
    /// Every news comes with it.
    pub number: Number,
    orders: async_channel::Sender<(String, Order)>,
}

impl Bus {
    pub fn connect(tell: impl Fn(Number, News) -> bool + Send + 'static) -> Self {
        let (orders, inbox) = async_channel::unbounded();
        let number = Number::next();
        spawn("players", move || {
            let tell = |news| tell(number, news);
            // The end of the bus is the only error that matters here.
            let _ = zbus::block_on(talk(inbox, &tell));
            tell(News::Lost);
        });
        Self { number, orders }
    }

    #[cfg(test)]
    pub fn fake() -> (Self, async_channel::Receiver<(String, Order)>) {
        let (orders, inbox) = async_channel::unbounded();
        let number = Number::next();
        (Self { number, orders }, inbox)
    }

    pub fn order(&self, player: &str, order: Order) {
        let _ = self.orders.try_send((player.into(), order));
    }
}

type Properties = HashMap<String, OwnedVariant>;

async fn talk(
    orders: async_channel::Receiver<(String, Order)>,
    tell: &impl Fn(News) -> bool,
) -> zbus::Result<()> {
    let bus = zbus::connection::Builder::session()
        .method_timeout(PATIENCE)
        .build()
        .await?;
    let signals = |interface: &'static str, member: &'static str| {
        MatchRule::builder()
            .msg_type(Type::Signal)
            .interface(interface)
            .member(member)
    };
    let changed = signals(PROPERTIES, "PropertiesChanged")
        .path(PATH)
        .build()?;
    let seeked = signals(PLAYER, "Seeked").path(PATH).build()?;
    let owners = signals("org.freedesktop.DBus", "NameOwnerChanged")
        .arg0ns("org.mpris.MediaPlayer2")
        .build()?;
    let changed = MessageStream::for_match_rule(changed, &bus, None).await?;
    let seeked = MessageStream::for_match_rule(seeked, &bus, None).await?;
    let owners = MessageStream::for_match_rule(owners, &bus, None).await?;
    let mut messages = changed.or(seeked).or(owners);

    // Signals come from the unique name of a player, such as `:1.140`.
    let mut players: HashMap<String, String> = HashMap::new();
    let reply = ask(
        &bus,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "ListNames",
        &(),
    )
    .await?;
    let names: Vec<String> = reply.body().deserialize()?;
    for name in names.iter().filter_map(|name| player_name(name)) {
        let full = format!("{PREFIX}{name}");
        let reply = ask(
            &bus,
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "GetNameOwner",
            &full,
        )
        .await;
        if let Ok(owner) = reply.and_then(|reply| reply.body().deserialize::<String>()) {
            players.insert(owner, name.to_string());
            greet(&bus, name, tell).await;
        }
    }

    if !tell(News::Ready) {
        return Ok(());
    }

    enum Next {
        Order(Option<(String, Order)>),
        Message(Option<zbus::Result<Message>>),
    }
    loop {
        let order = async { Next::Order(orders.recv().await.ok()) };
        let message = async { Next::Message(messages.next().await) };
        let message = match future::or(order, message).await {
            Next::Order(None) | Next::Message(None) => return Ok(()),
            Next::Order(Some((player, Order::Position))) => {
                tell_position(&bus, &player, tell).await;
                continue;
            }
            Next::Order(Some((player, order))) => {
                obey(&bus, &player, order).await?;
                continue;
            }
            Next::Message(Some(Err(_))) => continue,
            Next::Message(Some(Ok(message))) => message,
        };
        let header = message.header();
        let sender = header.sender().map(ToString::to_string).unwrap_or_default();
        let member = header.member().map(ToString::to_string).unwrap_or_default();
        let body = message.body();
        let player = players.get(&sender).cloned();
        match (member.as_str(), player) {
            ("NameOwnerChanged", _) => {
                let Ok((name, old, new)) = body.deserialize::<(String, String, String)>() else {
                    continue;
                };
                let Some(name) = player_name(&name) else {
                    continue;
                };
                if !old.is_empty() {
                    players.remove(&old);
                    if !tell(News::Gone(name.into())) {
                        return Ok(());
                    }
                }
                if !new.is_empty() {
                    players.insert(new, name.into());
                    greet(&bus, name, tell).await;
                }
            }
            ("PropertiesChanged", Some(player)) => {
                let read = body.deserialize::<(String, Properties, Vec<String>)>();
                let Ok((interface, values, missing)) = read else {
                    continue;
                };
                if interface != PLAYER {
                    continue;
                }
                if !missing.is_empty() {
                    greet(&bus, &player, tell).await;
                } else if !tell(News::Changed(player, change(values))) {
                    return Ok(());
                }
            }
            ("Seeked", Some(player)) => {
                if let Ok(position) = body.deserialize::<i64>()
                    && !tell(News::Position(player, position))
                {
                    return Ok(());
                }
            }
            _ => {}
        }
    }
}

/// `spotify` for `org.mpris.MediaPlayer2.spotify`. A proxy for other players is left out.
fn player_name(name: &str) -> Option<&str> {
    name.strip_prefix(PREFIX)
        .filter(|name| !name.is_empty() && *name != "playerctld")
}

async fn ask<B: zbus::export::serde::Serialize + zbus::zvariant::Type>(
    bus: &Connection,
    to: &str,
    path: &str,
    interface: &str,
    method: &str,
    body: &B,
) -> zbus::Result<Message> {
    bus.call_method(Some(to), path, Some(interface), method, body)
        .await
}

/// Everything about a player that is new here.
async fn greet(bus: &Connection, player: &str, tell: &impl Fn(News) -> bool) {
    let name = format!("{PREFIX}{player}");
    let reply = ask(bus, &name, PATH, PROPERTIES, "GetAll", &PLAYER).await;
    let Ok(values) = reply.and_then(|reply| reply.body().deserialize::<Properties>()) else {
        return;
    };
    let position = values.get("Position").and_then(|value| whole(value));
    tell(News::Changed(player.into(), change(values)));
    if let Some(position) = position {
        tell(News::Position(player.into(), position));
    }
}

async fn tell_position(bus: &Connection, player: &str, tell: &impl Fn(News) -> bool) {
    let name = format!("{PREFIX}{player}");
    let reply = ask(bus, &name, PATH, PROPERTIES, "Get", &(PLAYER, "Position")).await;
    let value = reply.and_then(|reply| reply.body().deserialize::<OwnedVariant>());
    if let Some(position) = value.ok().and_then(|value| whole(&value)) {
        tell(News::Position(player.into(), position));
    }
}

/// Without waiting for an answer, except for `seek`. What it did comes back as a change.
async fn obey(bus: &Connection, player: &str, order: Order) -> zbus::Result<()> {
    let set = |name: &'static str, value: Variant<'static>| {
        message(player, PROPERTIES, "Set", &(PLAYER, name, value))
    };
    let message = match order {
        Order::PlayPause => message(player, PLAYER, "PlayPause", &()),
        Order::Play => message(player, PLAYER, "Play", &()),
        Order::Pause => message(player, PLAYER, "Pause", &()),
        Order::Next => message(player, PLAYER, "Next", &()),
        Order::Previous => message(player, PLAYER, "Previous", &()),
        Order::Shuffle(on) => set("Shuffle", on.into()),
        Order::Repeat(repeat) => set("LoopStatus", repeat.name().into()),
        Order::Volume(volume) => set("Volume", volume.into()),
        Order::Seek { track, to, by } => {
            seek(bus, player, &track, (to, by)).await;
            return Ok(());
        }
        Order::Position => return Ok(()),
    };
    bus.send(&message?).await
}

/// `SetPosition` does nothing when the track has changed meanwhile, so it is the better one. Players
/// without it, or without a name for the track, get `Seek`.
async fn seek(bus: &Connection, player: &str, track: &str, (to, by): (i64, i64)) {
    if let Some(track) = track_path(track) {
        let name = format!("{PREFIX}{player}");
        let reply = ask(bus, &name, PATH, PLAYER, "SetPosition", &(track, to)).await;
        if !reply.is_err_and(|error| is_unknown(&error)) {
            return;
        }
    }
    if let Ok(message) = message(player, PLAYER, "Seek", &by) {
        let _ = bus.send(&message).await;
    }
}

fn track_path(track: &str) -> Option<ObjectPath<'_>> {
    let path = ObjectPath::try_from(track).ok()?;
    (track != "/" && !track.ends_with("/TrackList/NoTrack")).then_some(path)
}

fn is_unknown(error: &zbus::Error) -> bool {
    use zbus::fdo::Error::{NotSupported, UnknownMethod};
    let zbus::Error::FDO(error) = error else {
        return false;
    };
    matches!(**error, UnknownMethod(_) | NotSupported(_))
}

fn message<B: zbus::export::serde::Serialize + zbus::zvariant::Type>(
    player: &str,
    interface: &str,
    method: &str,
    body: &B,
) -> zbus::Result<Message> {
    let name = BusName::try_from(format!("{PREFIX}{player}"))?;
    Message::method_call(PATH, method)
        .interface(interface)
        .destination(name)
        .with_flags(Flags::NO_REPLY_EXPECTED)
        .build(body)
}

/// Players send any kind of number.
fn whole(value: &Variant) -> Option<i64> {
    match value {
        Variant::I64(value) => Some(*value),
        Variant::U64(value) => i64::try_from(*value).ok(),
        Variant::I32(value) => Some((*value).into()),
        Variant::U32(value) => Some((*value).into()),
        Variant::F64(value) => Some(*value as i64),
        Variant::Variant(inner) => whole(inner),
        _ => None,
    }
}

fn words(value: &Variant) -> Option<String> {
    match value {
        Variant::Str(text) => Some(text.to_string()),
        Variant::ObjectPath(path) => Some(path.to_string()),
        Variant::Array(list) => {
            let list: Vec<String> = list.iter().filter_map(words).collect();
            Some(list.join(", "))
        }
        Variant::Variant(inner) => words(inner),
        _ => None,
    }
}

fn change(values: Properties) -> Change {
    let get = |name: &str| values.get(name).map(|value| &**value);
    let real = |name: &str| match get(name) {
        Some(Variant::F64(value)) if value.is_finite() => Some(*value),
        _ => None,
    };
    let text = |name: &str| get(name).and_then(words);
    let track = match get("Metadata") {
        Some(Variant::Dict(data)) => {
            let mut track = Track::default();
            for (key, value) in data.iter() {
                let key = words(key).unwrap_or_default();
                let text = || words(value).unwrap_or_default();
                match key.as_str() {
                    "mpris:trackid" => track.id = text(),
                    "mpris:length" => track.length = whole(value).unwrap_or(0).max(0),
                    "mpris:artUrl" => track.art = text(),
                    "xesam:title" => track.title = text(),
                    "xesam:artist" => track.artist = text(),
                    "xesam:album" => track.album = text(),
                    _ => {}
                }
            }
            Some(track)
        }
        _ => None,
    };
    Change {
        status: text("PlaybackStatus").map(|name| match name.as_str() {
            "Playing" => Status::Plays,
            "Paused" => Status::Paused,
            _ => Status::Stopped,
        }),
        shuffle: match get("Shuffle") {
            Some(Variant::Bool(on)) => Some(*on),
            _ => None,
        },
        repeat: text("LoopStatus").map(|name| Repeat::from_name(&name)),
        volume: real("Volume"),
        rate: real("Rate"),
        can_seek: match get("CanSeek") {
            Some(Variant::Bool(can)) => Some(*can),
            _ => None,
        },
        track,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn metadata_of_every_kind() {
        let mut data: HashMap<String, Variant> = HashMap::new();
        data.insert("mpris:trackid".into(), "/com/spotify/track/1".into());
        data.insert("mpris:length".into(), 5_000_000u64.into());
        data.insert("xesam:title".into(), "Song".into());
        data.insert("xesam:artist".into(), vec!["One", "Two"].into());
        let mut values = Properties::new();
        let mut add = |name: &str, value: Variant<'static>| {
            values.insert(name.into(), value.try_into().unwrap());
        };
        add("Metadata", data.into());
        add("PlaybackStatus", "Playing".into());
        add("Volume", 0.5.into());
        let change = change(values);
        let track = change.track.unwrap();
        assert_eq!(track.artist, "One, Two");
        assert_eq!(track.length, 5_000_000);
        assert_eq!(track.id, "/com/spotify/track/1");
        assert_eq!(change.status, Some(Status::Plays));
        assert_eq!(change.volume, Some(0.5));
        assert_eq!(change.shuffle, None);
    }

    #[test]
    fn tracks_without_a_name() {
        assert!(track_path("/com/spotify/track/1").is_some());
        for none in [
            "",
            "/",
            "spotify:track:1",
            "/org/mpris/MediaPlayer2/TrackList/NoTrack",
        ] {
            assert!(track_path(none).is_none(), "{none}");
        }
    }

    #[test]
    fn names_of_players() {
        assert_eq!(
            player_name("org.mpris.MediaPlayer2.spotify"),
            Some("spotify")
        );
        assert_eq!(player_name("org.mpris.MediaPlayer2.playerctld"), None);
        assert_eq!(player_name("org.kde.plasmashell"), None);
    }

    /// Only reads.
    #[test]
    #[ignore = "needs a session bus with a player"]
    fn the_players_of_this_computer() {
        let (news, inbox) = channel();
        let _bus = Bus::connect(move |_, one| news.send(one).is_ok());
        while let Ok(one) = inbox.recv_timeout(Duration::from_secs(1)) {
            println!("{one:?}");
        }
    }
}
