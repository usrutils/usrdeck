// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The fonts that come with usrdeck. Those of the system only help with letters they lack.

pub const TEXT: &str = "DejaVu Sans";
pub const MONO: &str = "Hack";

pub static FILES: [&[u8]; 4] = [
    include_bytes!("../../../assets/fonts/DejaVuSans.ttf"),
    include_bytes!("../../../assets/fonts/DejaVuSans-Bold.ttf"),
    include_bytes!("../../../assets/fonts/Hack-Regular.ttf"),
    include_bytes!("../../../assets/fonts/Hack-Bold.ttf"),
];

/// `cosmic-text` and `usvg` use different versions of the same crate.
macro_rules! database {
    ($fontdb:path) => {{
        use $fontdb as fontdb;
        let mut fonts = fontdb::Database::new();
        for file in $crate::fonts::FILES {
            fonts.load_font_source(fontdb::Source::Binary(std::sync::Arc::new(file)));
        }
        fonts.set_sans_serif_family($crate::fonts::TEXT);
        fonts.set_serif_family($crate::fonts::TEXT);
        fonts.set_cursive_family($crate::fonts::TEXT);
        fonts.set_fantasy_family($crate::fonts::TEXT);
        fonts.set_monospace_family($crate::fonts::MONO);
        fonts
    }};
}
pub(crate) use database;
