// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The cover of what somebody listens to, for widgets of others. It has a thread and a
//! connection of its own, which are there only while such a widget is shown. Only a new song, a
//! new cover, a pause or its end is told, so a song that just plays costs nothing.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::bus::{Bus, News, Track};
use super::scene::{Art, Change, Scene};
use super::state::{Player, Players, base};
use super::tones::Tones;
use super::{AGAIN, cover};
use crate::audio::lock;
use crate::listen::Source;
use crate::worker::spawn;

enum Event {
    News(News),
    Cover(String, Option<(String, Option<Tones>)>),
    Stop,
}

#[derive(Clone, Debug, PartialEq)]
enum Picture {
    Ready(String, Option<Tones>),
    Missing,
    Loading,
}

#[derive(Clone)]
struct Seen {
    player: Player,
    picture: Picture,
}

type Shared = Arc<Mutex<Option<Seen>>>;

pub struct Watch {
    seen: Shared,
    events: Sender<Event>,
}

impl Watch {
    /// `wake` is called on another thread when there is something new to draw.
    pub fn start(source: &Source, wake: impl Fn() + Send + 'static) -> Self {
        let (events, inbox) = channel();
        let seen = Shared::default();
        let desk = Desk {
            source: source.clone(),
            seen: seen.clone(),
            events: events.clone(),
            players: Players::default(),
            picture: None,
        };
        spawn("covers", move || desk.run(&inbox, &wake));
        Self { seen, events }
    }

    /// Takes over what plays now. An empty scene when no player fits.
    pub fn update(&self, scene: &mut Scene, drift: bool, now: Instant) {
        let seen = lock(&self.seen);
        let Some(Seen { player, picture }) = seen.as_ref() else {
            *scene = Scene::default();
            return;
        };
        let art = match picture {
            Picture::Ready(path, _) => Art::Ready(path),
            Picture::Missing => Art::Missing,
            Picture::Loading => Art::Waiting,
        };
        let how = Change {
            animate: true,
            scroll: false,
            back: false,
            drift,
            pauses: false,
        };
        scene.update(player, art, &how, now);
        let tones = match picture {
            Picture::Ready(_, tones) => tones.clone(),
            Picture::Missing | Picture::Loading => None,
        };
        scene.tint(tones, now);
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.events.send(Event::Stop);
    }
}

struct Desk {
    source: Source,
    seen: Shared,
    events: Sender<Event>,
    players: Players,
    /// The address and what came of it.
    picture: Option<(String, Picture)>,
}

/// The sound server and the players have different names for the same program, such as
/// `Google Chrome` and `chrome`.
fn fits(app: &str, player: &str) -> bool {
    let (app, player) = (app.to_lowercase(), player.to_lowercase());
    !app.is_empty() && !player.is_empty() && (app.contains(&player) || player.contains(&app))
}

impl Desk {
    fn run(mut self, inbox: &Receiver<Event>, wake: &dyn Fn()) {
        let mut bus = Some(self.connect());
        let mut retry = None;
        loop {
            let event = match retry {
                Some(at) => {
                    inbox.recv_timeout(Instant::saturating_duration_since(&at, Instant::now()))
                }
                None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match event {
                Ok(Event::News(news)) => {
                    if news == News::Lost {
                        bus = None;
                        retry = Some(Instant::now() + AGAIN);
                    }
                    self.players.hear(news, Instant::now());
                }
                Ok(Event::Cover(address, path)) => {
                    if let Some((wanted, picture)) = &mut self.picture
                        && *wanted == address
                    {
                        *picture = path.map_or(Picture::Missing, |(path, tones)| {
                            Picture::Ready(path, tones)
                        });
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    retry = None;
                    bus = Some(self.connect());
                }
                Ok(Event::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            }
            if self.look() {
                wake();
            }
        }
        drop(bus);
    }

    fn connect(&self) -> Bus {
        let events = self.events.clone();
        // There is no second one before the last words of the first.
        Bus::connect(move |_, news| events.send(Event::News(news)).is_ok())
    }

    fn player(&self) -> Option<Player> {
        let name = match &self.source {
            Source::Output => "any".into(),
            Source::App(app) => {
                if let Some(player) = self.players.of_sound(app) {
                    return Some(player.clone());
                }
                let names = self.players.names();
                let mut names = names.filter(|name| fits(app, name));
                names.next()?.to_string()
            }
        };
        self.players.find(&name).cloned()
    }

    /// True when it looks different now.
    fn look(&mut self) -> bool {
        let new = self.player().map(|player| {
            let picture = self.picture(&player.track);
            Seen { player, picture }
        });
        let mut seen = lock(&self.seen);
        let about = |seen: &Seen| {
            let Seen { player, picture } = seen;
            let track = &player.track;
            let song = (track.id.clone(), track.title.clone());
            (
                song,
                player.plays(),
                base(&player.name).to_string(),
                picture.clone(),
            )
        };
        let is_new = seen.as_ref().map(about) != new.as_ref().map(about);
        if is_new {
            *seen = new;
        }
        is_new
    }

    fn picture(&mut self, track: &Track) -> Picture {
        if let Some(own) = cover::own(track) {
            return Picture::Ready(own.into(), Some(Tones::of_dj()));
        }
        let art = &track.art;
        if art.is_empty() {
            return Picture::Missing;
        }
        if let Some((address, picture)) = &self.picture
            && address == art
        {
            return picture.clone();
        }
        self.picture = Some((art.clone(), Picture::Loading));
        let (events, art) = (self.events.clone(), art.clone());
        spawn("cover", move || {
            let path = cover::with_tones(&art);
            let _ = events.send(Event::Cover(art, path));
        });
        Picture::Loading
    }
}

#[cfg(test)]
mod tests {
    use super::super::bus;
    use super::super::state::Status;
    use super::*;

    fn desk(source: Source) -> (Desk, Receiver<Event>) {
        let (events, inbox) = channel();
        let desk = Desk {
            source,
            seen: Shared::default(),
            events,
            players: Players::default(),
            picture: None,
        };
        (desk, inbox)
    }

    fn plays(desk: &mut Desk, player: &str, title: &str, status: Status) -> bool {
        let change = bus::Change {
            status: Some(status),
            track: Some(Track {
                id: title.into(),
                title: title.into(),
                ..Track::default()
            }),
            ..bus::Change::default()
        };
        let news = News::Changed(player.into(), change);
        desk.players.hear(news, Instant::now());
        desk.look()
    }

    #[test]
    fn names_of_one_program_fit() {
        assert!(fits("Spotify", "spotify") && fits("Google Chrome", "chrome"));
        assert!(fits("mpv", "mpv") && !fits("Firefox", "spotify") && !fits("", "spotify"));
    }

    #[test]
    fn the_output_shows_the_player_that_plays() {
        let (mut desk, _inbox) = desk(Source::Output);
        assert!(plays(&mut desk, "spotify", "Up Next", Status::Plays));
        // The same again is no reason to draw.
        assert!(!plays(&mut desk, "spotify", "Up Next", Status::Plays));
        assert!(!plays(&mut desk, "firefox", "Video", Status::Paused));
        let seen = |desk: &Desk| lock(&desk.seen).clone().unwrap();
        assert!(matches!(seen(&desk).picture, Picture::Ready(..)));
        assert!(plays(&mut desk, "spotify", "Song", Status::Paused));
        assert!(plays(&mut desk, "firefox", "Video", Status::Plays));
        assert_eq!(seen(&desk).player.name, "firefox");
        assert_eq!(seen(&desk).picture, Picture::Missing);
        desk.players
            .hear(News::Gone("firefox".into()), Instant::now());
        desk.players
            .hear(News::Gone("spotify".into()), Instant::now());
        assert!(desk.look() && lock(&desk.seen).is_none());
    }

    #[test]
    fn an_app_shows_only_its_own_player() {
        let (mut desk, _inbox) = desk(Source::App("Spotify".into()));
        assert!(!plays(&mut desk, "firefox", "Video", Status::Plays));
        assert!(plays(&mut desk, "spotify", "Song", Status::Plays));
    }

    #[test]
    fn the_sound_of_a_player_wins_over_its_name() {
        let (mut desk, _inbox) = desk(Source::App("Maker.Media.Player".into()));
        assert!(!plays(&mut desk, "maker.music", "Song", Status::Plays));
        let change = bus::Change {
            sounds: Some(vec!["Maker.Media.Player".into()]),
            ..bus::Change::default()
        };
        let news = News::Changed("maker.music".into(), change);
        desk.players.hear(news, Instant::now());
        assert!(desk.look());
    }

    #[test]
    fn a_cover_that_nobody_may_read_is_missing() {
        let (mut desk, inbox) = desk(Source::Output);
        let track = Track {
            art: "http://example.com/a".into(),
            ..Track::default()
        };
        assert_eq!(desk.picture(&track), Picture::Loading);
        let Ok(Event::Cover(address, None)) = inbox.recv() else {
            panic!("no answer");
        };
        assert_eq!(address, track.art);
    }
}
