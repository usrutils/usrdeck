// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What the deck shows for a moment where somebody presses, turns or touches it.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Effect {
    #[default]
    Off,
    /// Rings that grow, and waves that pass by with a dial.
    Ripple,
    /// Light at the edge, which runs along with a dial.
    Glow,
    /// What is there gives way.
    Push,
    /// Bright points that fly away.
    Sparks,
}
