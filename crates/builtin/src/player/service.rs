// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The music services that have a plugin of their own. All of them are the same provider, which
//! talks to a player on this computer. No plugin has an account or asks a server of the service.

pub struct Service {
    /// The name of the provider, and of its player in the settings.
    pub id: &'static str,
    pub name: &'static str,
    /// Short names of the programs that play this service. See `News`.
    players: &'static [&'static str],
    /// Opens the app when it does not run.
    pub address: &'static str,
    /// It has a DJ who speaks between the songs.
    pub has_dj: bool,
}

pub static SPOTIFY: Service = Service {
    id: "spotify",
    name: "Spotify",
    players: &["spotify"],
    address: "spotify:",
    has_dj: true,
};

/// There is no official app for Linux, so these are the clients that others have made.
pub static TIDAL: Service = Service {
    id: "tidal",
    name: "Tidal",
    players: &[
        "tidal",
        "tidal-hifi",
        "com.mastermindzh.tidal-hifi",
        "io.github.nokse22.high-tide",
    ],
    address: "tidal://",
    has_dj: false,
};

impl Service {
    /// For a short name without its `.instance`.
    pub fn owns(&self, player: &str) -> bool {
        let mut players = self.players.iter();
        players.any(|own| own.eq_ignore_ascii_case(player))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_knows_its_players() {
        assert!(SPOTIFY.owns("spotify") && !SPOTIFY.owns("tidal-hifi"));
        assert!(TIDAL.owns("tidal-hifi") && TIDAL.owns("io.github.nokse22.High-Tide"));
        assert!(!TIDAL.owns("spotify") && !TIDAL.owns("chromium"));
        for service in [&SPOTIFY, &TIDAL] {
            assert!(service.owns(service.id));
        }
    }
}
