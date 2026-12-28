// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The media controls of Windows. Every program that shows up there is a player. They have no
//! volume, so a player gets the one that its program has in the volume mixer.

use std::collections::HashMap;
use std::sync::mpsc::channel;
use std::time::{Duration, SystemTime};

use futures_lite::future;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
};
use windows::Media::MediaPlaybackAutoRepeatMode as RepeatMode;
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
use windows::core::{Error, HSTRING, Interface, Result, RuntimeType};
use windows_future::IAsyncOperation;

use super::{Change, News, Order, Track};
use crate::audio::{self, Link, Part, Sound, Volumed};
use crate::player::cover;
use crate::player::state::{Repeat, Status, base};
use crate::system::{self, Com};

/// A player that hangs must not hold up the others for long.
const PATIENCE: Duration = Duration::from_secs(2);
/// Larger covers are not even asked for.
const LARGEST: u64 = 5 * 1024 * 1024;
/// From 1601, where the clock of Windows starts, to 1970, in steps of 100 nanoseconds.
const BEFORE: i64 = 116_444_736_000_000_000;
/// A time that is older than this was never set. In microseconds.
const OLDEST: i64 = 24 * 60 * 60 * 1_000_000;

#[allow(clippy::large_enum_variant)] // Only a few exist at a time.
enum Event {
    /// Players came or went away.
    Sessions,
    /// By the number of the player.
    Track(u64),
    Playback(u64),
    Timeline(u64),
    Sound(Option<Sound>),
}

enum Next {
    Order(String, Order),
    Event(Event),
}

type Events = async_channel::Sender<Event>;
type Orders = async_channel::Receiver<(String, Order)>;

/// Until nobody listens.
pub fn run(orders: Orders, tell: &impl Fn(News) -> bool) {
    let _com = Com::new();
    let _ = talk(&orders, tell);
}

/// None at the end.
fn talk(orders: &Orders, tell: &impl Fn(News) -> bool) -> Option<()> {
    let manager = wait(&Manager::RequestAsync().ok()?).ok()?;
    let (events, inbox) = async_channel::unbounded();
    let news = events.clone();
    let changed = TypedEventHandler::new(move |_, _| {
        let _ = news.try_send(Event::Sessions);
        Ok(())
    });
    let changed = manager.SessionsChanged(&changed).ok()?;
    let news = events.clone();
    let link = audio::connect(move |_, sound| news.try_send(Event::Sound(sound)).is_ok());
    let mut players = Players {
        list: Vec::new(),
        last: 0,
        sound: None,
        link,
        events,
    };
    let result = players.serve(&manager, orders, &inbox, tell);
    let _ = manager.RemoveSessionsChanged(changed);
    result
}

/// A program that does not answer is left alone after a while.
fn wait<T: RuntimeType + 'static>(answer: &IAsyncOperation<T>) -> Result<T> {
    let (sender, done) = channel();
    answer.when(move |_| {
        let _ = sender.send(());
    })?;
    match done.recv_timeout(PATIENCE) {
        Ok(()) => answer.GetResults(),
        Err(_) => Err(Error::empty()),
    }
}

/// One entry of the media controls, which tells about its changes until this is dropped.
struct Player {
    /// Events come with it, because names can move to another one.
    number: u64,
    name: String,
    title: Option<String>,
    owner: Owner,
    /// The names of its sound.
    sounds: Vec<String>,
    session: Session,
    tokens: [i64; 3],
    track: Track,
    volume: Option<f64>,
}

impl Drop for Player {
    fn drop(&mut self) {
        let [track, playback, timeline] = self.tokens;
        let _ = self.session.RemoveMediaPropertiesChanged(track);
        let _ = self.session.RemovePlaybackInfoChanged(playback);
        let _ = self.session.RemoveTimelinePropertiesChanged(timeline);
    }
}

impl Player {
    fn new(
        session: Session,
        name: String,
        (title, owner): (Option<String>, Owner),
        number: u64,
        events: &Events,
    ) -> Result<Self> {
        let send = |event: fn(u64) -> Event| {
            let events = events.clone();
            move || {
                let _ = events.try_send(event(number));
                Ok(())
            }
        };
        let track = send(Event::Track);
        let playback = send(Event::Playback);
        let timeline = send(Event::Timeline);
        let track = TypedEventHandler::new(move |_, _| track());
        let playback = TypedEventHandler::new(move |_, _| playback());
        let timeline = TypedEventHandler::new(move |_, _| timeline());
        let tokens = [
            session.MediaPropertiesChanged(&track)?,
            session.PlaybackInfoChanged(&playback)?,
            session.TimelinePropertiesChanged(&timeline)?,
        ];
        Ok(Self {
            number,
            name,
            title,
            owner,
            sounds: Vec::new(),
            session,
            tokens,
            track: Track::default(),
            volume: None,
        })
    }

    /// None when it does not answer.
    fn read_track(&self) -> Option<Track> {
        let about = wait(&self.session.TryGetMediaPropertiesAsync().ok()?).ok()?;
        let text = |text: Result<HSTRING>| text.unwrap_or_default().to_string_lossy();
        let artist = text(about.Artist());
        let mut track = Track {
            title: text(about.Title()),
            artist: match artist.is_empty() {
                true => text(about.AlbumArtist()),
                false => artist,
            },
            album: text(about.AlbumTitle()),
            length: self.length(),
            ..Track::default()
        };
        // Windows does not say which one it is.
        track.id = [&*track.title, &track.artist, &track.album].join("\u{1f}");
        let art = about.Thumbnail().ok().and_then(|art| picture(&art));
        track.art = art.unwrap_or_default();
        Some(track)
    }

    fn length(&self) -> i64 {
        let read = || -> Result<i64> {
            let times = self.session.GetTimelineProperties()?;
            Ok((times.EndTime()?.Duration - times.StartTime()?.Duration).max(0) / 10)
        };
        read().unwrap_or_default()
    }

    fn read_playback(&self) -> Result<Change> {
        let about = self.session.GetPlaybackInfo()?;
        let repeat = about.AutoRepeatMode().and_then(|mode| mode.Value()).ok();
        Ok(Change {
            title: self.title.clone(),
            status: Some(match about.PlaybackStatus()? {
                PlaybackStatus::Playing => Status::Plays,
                PlaybackStatus::Paused | PlaybackStatus::Changing => Status::Paused,
                _ => Status::Stopped,
            }),
            shuffle: about.IsShuffleActive().and_then(|on| on.Value()).ok(),
            repeat: repeat.map(|mode| match mode {
                RepeatMode::Track => Repeat::One,
                RepeatMode::List => Repeat::All,
                _ => Repeat::Off,
            }),
            rate: about.PlaybackRate().and_then(|rate| rate.Value()).ok(),
            can_seek: about.Controls()?.IsPlaybackPositionEnabled().ok(),
            ..Change::default()
        })
    }

    /// The program told it some time ago, and it went on since then.
    fn position(&self) -> Option<i64> {
        let times = self.session.GetTimelineProperties().ok()?;
        let position = times.Position().ok()?.Duration - times.StartTime().ok()?.Duration;
        let told = times.LastUpdatedTime().ok()?.UniversalTime;
        let playback = self.read_playback().ok()?;
        let rate = match playback.status {
            Some(Status::Plays) => playback.rate.filter(|rate| *rate > 0.0).unwrap_or(1.0),
            _ => 0.0,
        };
        Some(position_now(position / 10, told, rate, SystemTime::now()))
    }

    fn change(&self, change: Change) -> News {
        News::Changed(self.name.clone(), change)
    }
}

/// `position` in microseconds, and `told` in the time of Windows.
fn position_now(position: i64, told: i64, rate: f64, now: SystemTime) -> i64 {
    let now = now.duration_since(SystemTime::UNIX_EPOCH);
    let passed = now.unwrap_or_default().as_micros() as i64 - (told - BEFORE) / 10;
    match (0..OLDEST).contains(&passed) {
        true => position + (passed as f64 * rate) as i64,
        false => position,
    }
}

/// Windows has only the picture, so it is kept as a file.
fn picture(art: &IRandomAccessStreamReference) -> Option<String> {
    let stream = wait(&art.OpenReadAsync().ok()?).ok()?;
    let size = stream.Size().ok()?;
    if !(1..=LARGEST).contains(&size) {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    let load = reader.LoadAsync(size as u32).ok()?;
    let size: u32 = wait(&load.cast::<IAsyncOperation<u32>>().ok()?).ok()?;
    let mut picture = vec![0; size as usize];
    reader.ReadBytes(&mut picture).ok()?;
    cover::keep(&picture)
}

/// `Spotify.exe` and `SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify` are `spotify`.
fn short_name(id: &str) -> String {
    let id = id.to_lowercase();
    // Firefox gives a number made of its folder, which is this one for nearly everybody.
    if id.contains("firefox") || id == "308046b0af4a39cb" {
        return "firefox".into();
    }
    let name = match id.split_once('!') {
        // Many apps from the store only have `App` after their long name.
        Some((family, "app")) => {
            let name = family.split('_').next().unwrap_or(family);
            name.rsplit('.').next().unwrap_or(name)
        }
        Some((_, app)) => app,
        // The installer Squirrel, which many apps have, names them after package and program.
        None => match id.strip_prefix("com.squirrel.") {
            Some(name) => name.rsplit('.').next().unwrap_or(name),
            None => id.rsplit(['\\', '/']).next().unwrap_or(&id),
        },
    };
    name.strip_suffix(".exe").unwrap_or(name).into()
}

/// Which program a player is. The media controls only have the id of an app, and the volume
/// mixer only has processes.
#[derive(Clone, Debug, Default, PartialEq)]
struct Owner {
    /// The id of an app from the store, in small letters.
    app: Option<String>,
    /// The program of any other id, in small letters.
    file: Option<String>,
}

impl Owner {
    /// With the name of the app for people.
    fn of(id: &str) -> (Option<String>, Self) {
        let about = system::app(id);
        let owner = match id.contains('!') {
            true => Self {
                app: Some(id.to_lowercase()),
                file: None,
            },
            false => Self {
                app: None,
                file: about.file.or_else(|| system::file_of_window(id)),
            },
        };
        (about.title, owner)
    }
}

/// The part of the id of an app that all apps of its package have.
fn family(app: &str) -> &str {
    app.split_once('!').map_or(app, |(family, _)| family)
}

/// The sound of a player. What is known for sure comes first, and names are only for the rest.
fn sound_of<'a>(player: &str, owner: &Owner, sound: Option<&'a Sound>) -> Option<&'a Volumed> {
    let apps = &sound?.apps;
    let find = |fits: &dyn Fn(&Part) -> bool| {
        let mut apps = apps.iter();
        apps.find(|app| app.parts.iter().any(fits))
    };
    if let Some(own) = &owner.app {
        let same = find(&|part| part.app.as_ref() == Some(own));
        let near = || find(&|part| part.app.as_deref().map(family) == Some(family(own)));
        if let Some(found) = same.or_else(near) {
            return Some(found);
        }
    }
    if let Some(file) = &owner.file
        && let Some(found) = find(&|part| part.file == *file)
    {
        return Some(found);
    }
    let player = base(player);
    if player.is_empty() {
        return None;
    }
    // An app from the store that has another id is not the one, whatever its name is.
    find(&|part| {
        let is_other = owner.app.is_some() && part.app.is_some();
        !is_other && (part.program == player || part.name.to_lowercase() == player)
    })
}

struct Players {
    list: Vec<Player>,
    last: u64,
    sound: Option<Sound>,
    link: Link,
    events: Events,
}

/// The answers are None when nobody listens any more.
impl Players {
    fn serve(
        &mut self,
        manager: &Manager,
        orders: &Orders,
        inbox: &async_channel::Receiver<Event>,
        tell: &impl Fn(News) -> bool,
    ) -> Option<()> {
        self.list(manager, tell)?;
        tell(News::Ready).then_some(())?;
        loop {
            let order = async {
                let (player, order) = orders.recv().await.ok()?;
                Some(Next::Order(player, order))
            };
            let event = async { inbox.recv().await.ok().map(Next::Event) };
            match future::block_on(future::or(order, event))? {
                Next::Order(player, order) => self.obey(&player, order, tell)?,
                Next::Event(Event::Sessions) => self.list(manager, tell)?,
                Next::Event(Event::Track(number)) => self.track(number, tell)?,
                Next::Event(Event::Playback(number)) => self.playback(number, tell)?,
                Next::Event(Event::Timeline(number)) => self.timeline(number, tell)?,
                Next::Event(Event::Sound(sound)) => {
                    self.sound = sound;
                    self.volumes(tell)?;
                }
            }
        }
    }

    fn list(&mut self, manager: &Manager, tell: &impl Fn(News) -> bool) -> Option<()> {
        let old: Vec<String> = self.list.iter().map(|one| one.name.clone()).collect();
        self.list.clear();
        let mut counts: HashMap<String, u32> = HashMap::new();
        for session in manager.GetSessions().into_iter().flatten() {
            let Ok(id) = session.SourceAppUserModelId() else {
                continue;
            };
            let id = id.to_string_lossy();
            let name = short_name(&id);
            let count = counts.entry(name.clone()).or_default();
            *count += 1;
            let name = match *count {
                1 => name,
                count => format!("{name}.instance{count}"),
            };
            self.last += 1;
            let player = Player::new(session, name, Owner::of(&id), self.last, &self.events);
            self.list.extend(player);
        }
        for name in old {
            if !self.list.iter().any(|player| player.name == name) {
                tell(News::Gone(name)).then_some(())?;
            }
        }
        let numbers: Vec<u64> = self.list.iter().map(|player| player.number).collect();
        for number in numbers {
            self.playback(number, tell)?;
            self.track(number, tell)?;
        }
        self.volumes(tell)
    }

    /// It may have gone away before its event came.
    fn find(&mut self, number: u64) -> Option<&mut Player> {
        self.list.iter_mut().find(|player| player.number == number)
    }

    fn track(&mut self, number: u64, tell: &impl Fn(News) -> bool) -> Option<()> {
        let Some(player) = self.find(number) else {
            return Some(());
        };
        if let Some(track) = player.read_track() {
            player.track = track;
            tell_track(player, tell)?;
        }
        tell_position(player, tell)
    }

    fn playback(&mut self, number: u64, tell: &impl Fn(News) -> bool) -> Option<()> {
        let Some(player) = self.find(number) else {
            return Some(());
        };
        match player.read_playback() {
            Ok(change) => tell(player.change(change)).then_some(()),
            Err(_) => Some(()),
        }
    }

    fn timeline(&mut self, number: u64, tell: &impl Fn(News) -> bool) -> Option<()> {
        let Some(player) = self.find(number) else {
            return Some(());
        };
        let length = player.length();
        if length != player.track.length {
            player.track.length = length;
            tell_track(player, tell)?;
        }
        tell_position(player, tell)
    }

    fn volumes(&mut self, tell: &impl Fn(News) -> bool) -> Option<()> {
        for player in &mut self.list {
            // A program that has not played yet is not in the mixer.
            let Some(sound) = sound_of(&player.name, &player.owner, self.sound.as_ref()) else {
                continue;
            };
            let volume = Some(f64::from(sound.volume()));
            let mut sounds = vec![sound.name.clone()];
            for part in &sound.parts {
                if !sounds.contains(&part.name) {
                    sounds.push(part.name.clone());
                }
            }
            if volume == player.volume && sounds == player.sounds {
                continue;
            }
            player.volume = volume;
            player.sounds.clone_from(&sounds);
            let change = Change {
                volume,
                sounds: Some(sounds),
                ..Change::default()
            };
            tell(player.change(change)).then_some(())?;
        }
        Some(())
    }

    /// Without waiting for an answer. What it did comes back as an event.
    fn obey(&self, name: &str, order: Order, tell: &impl Fn(News) -> bool) -> Option<()> {
        let Some(player) = self.list.iter().find(|player| player.name == name) else {
            return Some(());
        };
        let session = &player.session;
        let _ = match order {
            Order::PlayPause => session.TryTogglePlayPauseAsync(),
            Order::Play => session.TryPlayAsync(),
            Order::Pause => session.TryPauseAsync(),
            Order::Next => session.TrySkipNextAsync(),
            Order::Previous => session.TrySkipPreviousAsync(),
            Order::Shuffle(on) => session.TryChangeShuffleActiveAsync(on),
            Order::Repeat(repeat) => session.TryChangeAutoRepeatModeAsync(match repeat {
                Repeat::Off => RepeatMode::None,
                Repeat::All => RepeatMode::List,
                Repeat::One => RepeatMode::Track,
            }),
            Order::Volume(volume) => {
                if let Some(sound) = sound_of(name, &player.owner, self.sound.as_ref()) {
                    let _ = self.link.set_volume(sound, volume as f32);
                }
                return Some(());
            }
            // The track has changed meanwhile.
            Order::Seek { track, .. } if track != player.track.id => return Some(()),
            Order::Seek { to, .. } => {
                let times = session.GetTimelineProperties();
                let start = times.and_then(|times| times.StartTime());
                let start = start.unwrap_or_default().Duration;
                session.TryChangePlaybackPositionAsync(start + to * 10)
            }
            Order::Position => return tell_position(player, tell),
        };
        Some(())
    }
}

fn tell_track(player: &Player, tell: &impl Fn(News) -> bool) -> Option<()> {
    let change = Change {
        track: Some(player.track.clone()),
        ..Change::default()
    };
    tell(player.change(change)).then_some(())
}

fn tell_position(player: &Player, tell: &impl Fn(News) -> bool) -> Option<()> {
    let Some(position) = player.position() else {
        return Some(());
    };
    tell(News::Position(player.name.clone(), position)).then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{Kind, full};

    #[test]
    fn names_of_players() {
        for (id, name) in [
            ("Spotify.exe", "spotify"),
            ("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "spotify"),
            ("Someone.Player_8wekyb3d8bbwe!App", "player"),
            ("308046B0AF4A39CB", "firefox"),
            ("Chrome", "chrome"),
            ("com.squirrel.Player.Player", "player"),
            (r"C:\Tools\Player.exe", "player"),
        ] {
            assert_eq!(short_name(id), name);
        }
    }

    #[test]
    fn the_position_goes_on() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1000);
        let told = |second: i64| BEFORE + second * 10_000_000;
        let at = |told, rate| position_now(5_000_000, told, rate, now);
        assert_eq!(at(told(990), 1.0), 15_000_000);
        assert_eq!(at(told(990), 2.0), 25_000_000);
        assert_eq!(at(told(990), 0.0), 5_000_000);
        // Never set, or the clock was set back.
        assert_eq!(at(0, 1.0), 5_000_000);
        assert_eq!(at(told(1001), 1.0), 5_000_000);
    }

    /// One process in the volume mixer.
    fn app(name: &str, file: &str, app: Option<&str>) -> Volumed {
        let file = file.to_lowercase();
        let program = file.rsplit('\\').next().unwrap_or(&file);
        Volumed {
            kind: Kind::App,
            name: name.into(),
            title: None,
            parts: vec![Part {
                program: program.trim_end_matches(".exe").into(),
                name: name.into(),
                app: app.map(str::to_lowercase),
                file,
                ..full(1)
            }],
            muted: false,
        }
    }

    const SPOTIFY: &str = "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify";
    const MEDIA: &str = "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic";

    /// `file` is the program that Windows knows for the id. Gives the name of the sound.
    fn sound(id: &str, file: Option<&str>, apps: &[Volumed]) -> Option<String> {
        let owner = Owner {
            app: id.contains('!').then(|| id.to_lowercase()),
            file: file.map(str::to_lowercase),
        };
        let sound = Sound {
            apps: apps.to_vec(),
            ..Sound::default()
        };
        let player = format!("{}.instance2", short_name(id));
        sound_of(&player, &owner, Some(&sound)).map(|app| app.name.clone())
    }

    #[test]
    fn players_have_the_volume_of_their_program() {
        let edge = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe";
        let chrome = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
        let firefox = r"C:\Program Files\Mozilla Firefox\firefox.exe";
        let nightly = r"C:\Program Files\Firefox Nightly\firefox.exe";
        let spotify = r"C:\Users\A\AppData\Roaming\Spotify\Spotify.exe";
        let media = r"C:\Program Files\WindowsApps\M\Microsoft.Media.Player.exe";
        let all = [
            app("System sounds", "", None),
            app("Microsoft Edge", edge, None),
            app("Google Chrome", chrome, None),
            app("Firefox", firefox, None),
            app("Firefox Nightly", nightly, None),
            app("Spotify", spotify, None),
            app("Microsoft.Media.Player", media, Some(MEDIA)),
        ];
        let is = |id: &str, file: Option<&str>, name: &str| {
            assert_eq!(sound(id, file, &all).as_deref(), Some(name), "{id}");
        };
        is("MSEdge", Some(edge), "Microsoft Edge");
        is("MSEdge", None, "Microsoft Edge");
        is("Chrome", Some(chrome), "Google Chrome");
        is("Chrome", None, "Google Chrome");
        // With an id for each profile, from its window.
        is("Chrome.UserData.Profile1", Some(chrome), "Google Chrome");
        is("308046B0AF4A39CB", Some(firefox), "Firefox");
        is("308046B0AF4A39CB", None, "Firefox");
        // Another folder has another number.
        is("6F193CCC56814779", Some(nightly), "Firefox Nightly");
        is("Spotify.exe", None, "Spotify");
        is(MEDIA, None, "Microsoft.Media.Player");
        for unknown in ["Someone.Else_123!App", "6F193CCC56814779", "Other.exe"] {
            assert_eq!(sound(unknown, None, &all), None, "{unknown}");
        }
        assert_eq!(sound("", None, &all), None);
    }

    #[test]
    fn spotify_can_be_from_the_store() {
        let inside = r"C:\Program Files\WindowsApps\SpotifyAB\Spotify.exe";
        let store = app("Spotify", inside, Some(SPOTIFY));
        let mut other = app("Spotify (beta)", r"C:\Beta\Spotify.exe", None);
        let both = [other.clone(), store.clone()];
        assert_eq!(sound(SPOTIFY, None, &both).as_deref(), Some("Spotify"));
        // Another program of the same package.
        let helper = SPOTIFY.replace("!Spotify", "!Helper");
        let both = [other.clone(), app("Helper", inside, Some(&helper))];
        assert_eq!(sound(SPOTIFY, None, &both).as_deref(), Some("Helper"));
        // The name does not count when it is another app from the store.
        other.parts[0].app = Some("someone.spotify_1!spotify".into());
        assert_eq!(sound(SPOTIFY, None, &[other]), None);
    }
}
