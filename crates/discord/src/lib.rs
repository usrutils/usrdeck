// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The provider `discord`. It controls the Discord app on this computer over its local socket,
//! with an application that the user made at Discord.
//!
//! Discord puts voice settings back when the program that changed them disconnects. A user who is
//! muted from the deck would be heard again, so the connection stays when the last item is gone.
//! It only ends with the provider, with a sign-out, or when Discord ends. For
//! the same reason it says that it is busy, so that its process does not end.
//!
//! Names of people and channels are shown and never logged. Only those that the user chose for an
//! item are saved, see `names`.

mod actions;
mod call;
mod engine;
mod link;
mod names;
mod state;
mod token;

use usrdeck_builtin::worker::{Out, Worker};
use usrdeck_core::paths;
use usrdeck_core::provider::{Outbox, Provider};

pub use engine::APIS;
use engine::{Engine, Places};

pub const NAME: &str = "discord";

pub fn start(outbox: Outbox) -> Box<dyn Provider> {
    let places = Places {
        folders: link::folders(),
        server: token::DISCORD.into(),
        state: paths::state(),
    };
    start_with(outbox, places)
}

fn start_with(outbox: Outbox, places: Places) -> Box<dyn Provider> {
    Box::new(Worker::start(NAME, move |inbox, own| {
        Engine::new(Out::new(NAME, outbox), own, places).run(inbox);
    }))
}
