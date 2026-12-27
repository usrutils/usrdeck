// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A text field for code.

mod elsewhere;
mod rows;
mod syntax;
mod text;
mod view;

pub use elsewhere::{Files, MOST_BYTES};
pub use syntax::Language;
pub use view::{CodeEvent, CodeField, keys};
