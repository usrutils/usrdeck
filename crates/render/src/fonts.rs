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

/// The system says which family is meant by names such as `serif`, and `load_system_fonts` takes
/// that over. It often names one that is not installed, and then nothing is found. Ours takes its
/// place.
macro_rules! repair {
    ($fonts:expr, $fontdb:path) => {{
        use $fontdb as fontdb;
        let fonts: &mut fontdb::Database = &mut $fonts;
        let is_missing = |fonts: &fontdb::Database, family| {
            let query = fontdb::Query {
                families: &[family],
                ..Default::default()
            };
            fonts.query(&query).is_none()
        };
        if is_missing(fonts, fontdb::Family::SansSerif) {
            fonts.set_sans_serif_family($crate::fonts::TEXT);
        }
        if is_missing(fonts, fontdb::Family::Serif) {
            fonts.set_serif_family($crate::fonts::TEXT);
        }
        if is_missing(fonts, fontdb::Family::Cursive) {
            fonts.set_cursive_family($crate::fonts::TEXT);
        }
        if is_missing(fonts, fontdb::Family::Fantasy) {
            fonts.set_fantasy_family($crate::fonts::TEXT);
        }
        if is_missing(fonts, fontdb::Family::Monospace) {
            fonts.set_monospace_family($crate::fonts::MONO);
        }
    }};
}
pub(crate) use {database, repair};

#[cfg(test)]
mod tests {
    use super::*;
    use cosmic_text::fontdb::{Database, Family};

    #[test]
    fn missing_families_become_ours_and_others_stay() {
        let mut fonts: Database = database!(cosmic_text::fontdb);
        fonts.set_serif_family("Nobody has this");
        fonts.set_monospace_family("Nobody has this");
        fonts.set_cursive_family(MONO);
        repair!(fonts, cosmic_text::fontdb);
        assert_eq!(fonts.family_name(&Family::Serif), TEXT);
        assert_eq!(fonts.family_name(&Family::Monospace), MONO);
        assert_eq!(fonts.family_name(&Family::Cursive), MONO);
    }
}
