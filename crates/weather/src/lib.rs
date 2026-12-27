// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The provider `weather`, with data from Open-Meteo.
//!
//! Nothing is asked before the user has chosen a place, and only while an item shows it or a page
//! listens. The server gets the place, rounded to about a kilometer, or the text of a search, and
//! nothing about the user. Places never get into a log, a problem or a crash report, so none of
//! the types with a place has `Debug`.

mod engine;
mod place;
mod report;
mod service;
mod view;

use usrdeck_builtin::worker::{Out, Worker};
use usrdeck_core::paths;
use usrdeck_core::provider::{Outbox, Provider};

pub use engine::APIS;
use engine::{Engine, Pace};

pub const NAME: &str = "weather";

pub fn start(outbox: Outbox) -> Box<dyn Provider> {
    let file = paths::state().join("weather.json");
    Box::new(Worker::start(NAME, move |inbox, own| {
        Engine::new(Out::new(NAME, outbox), own, file, Pace::default()).run(inbox);
    }))
}
