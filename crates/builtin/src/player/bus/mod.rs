// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Talks to the players. They tell what changes, so there is one thread that waits, and only while
//! something is shown.

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod system;

use super::state::{Repeat, Status};
use crate::worker::{Number, spawn};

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
    /// How people call the player, where the system knows it.
    pub title: Option<String>,
    /// The names of its app in the volumes of the computer, where the system knows it.
    pub sounds: Option<Vec<String>>,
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

/// Players have short names in small letters, such as `spotify`. Another one of the same program
/// ends with `.instance` and a number.
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::large_enum_variant)] // Only a few exist at a time.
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
            system::run(inbox, &tell);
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    /// Only reads.
    #[test]
    #[ignore = "needs a player"]
    fn the_players_of_this_computer() {
        let (news, inbox) = channel();
        let _bus = Bus::connect(move |_, one| news.send(one).is_ok());
        while let Ok(one) = inbox.recv_timeout(Duration::from_secs(1)) {
            println!("{one:?}");
        }
    }
}
