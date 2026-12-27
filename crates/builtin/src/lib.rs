// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The actions that come with usrdeck. Each provider has a thread of its own that sleeps until
//! something happens, and connects to other programs only while one of its items is shown.

mod audio;
mod builtin;
mod fields;
mod known;
mod openxlr;
mod pen;
mod player;
mod widths;
mod worker;

use usrdeck_core::provider::{Outbox, Provider};

pub fn start(outbox: Outbox) -> Vec<Box<dyn Provider>> {
    vec![
        builtin::start(outbox.clone()),
        player::start(outbox.clone()),
        openxlr::start(outbox),
    ]
}
