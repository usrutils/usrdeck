// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Tells the actions for soundboards which plugins offer one, and lets them use these.

use usrdeck_core::grant::Permission;
use usrdeck_core::soundboard::{Board, PROVIDER, is_offered};

use super::api::Caller;
use super::*;

impl Daemon {
    fn soundboards(&self) -> Vec<Board> {
        let list = self.plugins.list().into_iter();
        let there = list.filter(|info| !info.removed && !info.changed && info.problem.is_none());
        let offered = there.filter(|info| is_offered(&info.apis));
        let boards = offered.map(|info| Board {
            id: info.id,
            name: info.name,
        });
        boards.collect()
    }

    pub(super) fn has_soundboard(&self, id: &str) -> bool {
        self.soundboards.iter().any(|board| board.id == id)
    }

    /// Only when it is another list than before.
    pub(super) fn tell_soundboards(&mut self) {
        let boards = self.soundboards();
        if boards != self.soundboards {
            self.soundboards.clone_from(&boards);
            self.send_to(PROVIDER, ToProvider::Soundboards { boards });
        }
    }

    /// It comes with usrdeck and is no plugin, so nobody has to allow it anything. It can only use
    /// plugins with a soundboard.
    pub(super) fn soundboard_caller(&self) -> Caller {
        let boards = self.soundboards.iter();
        Caller {
            subject: PROVIDER.into(),
            name: "Soundboard".into(),
            hash: String::new(),
            granted: boards
                .map(|board| Permission::Plugin(board.id.clone()))
                .collect(),
        }
    }
}
