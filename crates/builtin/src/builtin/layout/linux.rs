// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The layouts of xkbcommon.

use std::collections::HashMap;

use xkbcommon::xkb;

use super::{SPACE, Stroke};

/// Accents that wait for the next letter. A space after them types the accent alone.
const DEAD: [(char, u32); 5] = [
    ('^', xkb::keysyms::KEY_dead_circumflex),
    ('`', xkb::keysyms::KEY_dead_grave),
    ('´', xkb::keysyms::KEY_dead_acute),
    ('~', xkb::keysyms::KEY_dead_tilde),
    ('¨', xkb::keysyms::KEY_dead_diaeresis),
];

pub struct Layout {
    pub name: String,
    strokes: HashMap<u32, Stroke>,
}

impl Layout {
    /// Names as in `setxkbmap`, such as `de` and `nodeadkeys`.
    pub fn new(layout: &str, variant: &str) -> Option<Self> {
        if layout.contains('\0') || variant.contains('\0') {
            return None;
        }
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let keymap = xkb::Keymap::new_from_names(
            &context,
            "evdev",
            "pc105",
            layout,
            variant,
            None,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )?;
        let bit = |name: &str| 1u32.checked_shl(keymap.mod_get_index(name)).unwrap_or(0);
        let (shift, level3) = (bit(xkb::MOD_NAME_SHIFT), bit("Mod5"));
        let mut strokes: HashMap<u32, Stroke> = HashMap::new();
        // Fewer keys first, so a letter that is there twice gets the easier one.
        for wanted in [0, shift, level3, shift | level3] {
            for code in keymap.min_keycode().raw()..=keymap.max_keycode().raw().min(255) {
                let key = xkb::Keycode::new(code);
                // The numbers of X are 8 higher than those of the kernel.
                let Some(place) = code.checked_sub(8).filter(|place| *place > 0) else {
                    continue;
                };
                for level in 0..keymap.num_levels_for_key(key, 0) {
                    let mut masks = [0; 16];
                    let count = keymap.key_get_mods_for_level(key, 0, level, &mut masks);
                    if !masks[..count].contains(&wanted) {
                        continue;
                    }
                    if let [symbol] = keymap.key_get_syms_by_level(key, 0, level) {
                        strokes.entry(symbol.raw()).or_insert(Stroke {
                            key: place as u16,
                            shift: wanted & shift != 0,
                            alt_gr: wanted & level3 != 0,
                        });
                    }
                }
            }
        }
        let name = layout.to_string();
        Some(Self { name, strokes })
    }

    pub fn letter(&self, letter: char) -> Option<Stroke> {
        let symbol = match letter {
            '\n' => xkb::keysyms::KEY_Return,
            '\t' => xkb::keysyms::KEY_Tab,
            letter => xkb::utf32_to_keysym(letter.into()).raw(),
        };
        self.strokes.get(&symbol).copied()
    }

    /// The keys that type a text, one after the other.
    pub fn text(&self, text: &str) -> Result<Vec<Stroke>, String> {
        let mut strokes = Vec::new();
        for letter in text.replace("\r\n", "\n").chars() {
            if let Some(stroke) = self.letter(letter) {
                strokes.push(stroke);
                continue;
            }
            let dead = DEAD.iter().find(|(accent, _)| *accent == letter);
            let dead = dead.and_then(|(_, symbol)| self.strokes.get(symbol));
            let Some(dead) = dead else {
                let name = &self.name;
                return Err(format!(
                    "The keyboard layout {name} has no key for {letter:?}"
                ));
            };
            strokes.push(*dead);
            strokes.push(Stroke {
                key: SPACE,
                shift: false,
                alt_gr: false,
            });
        }
        Ok(strokes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin::layout::{ALT, CTRL, SHIFT, SUPER};

    fn stroke(key: u16, shift: bool, alt_gr: bool) -> Stroke {
        Stroke { key, shift, alt_gr }
    }

    #[test]
    fn shortcuts_follow_the_layout() {
        let us = Layout::new("us", "").unwrap();
        let de = Layout::new("de", "").unwrap();
        assert_eq!(us.shortcut("ctrl+shift+m").unwrap(), [CTRL, SHIFT, 50]);
        // Z and Y change places.
        assert_eq!(us.shortcut("ctrl+z").unwrap(), [CTRL, 44]);
        assert_eq!(de.shortcut("ctrl+z").unwrap(), [CTRL, 21]);
        // The plus needs shift on one of them.
        assert_eq!(us.shortcut("ctrl++").unwrap(), [CTRL, SHIFT, 13]);
        assert_eq!(de.shortcut("ctrl+plus").unwrap(), [CTRL, 27]);
        assert_eq!(us.shortcut("super").unwrap(), [SUPER]);
        assert_eq!(us.shortcut("Alt+F4").unwrap(), [ALT, 62]);
        assert_eq!(us.shortcut("f13").unwrap(), [183]);
        assert_eq!(us.shortcut("f").unwrap(), [33]);
        assert!(us.shortcut("").is_err());
        assert!(us.shortcut("ctrl+nothing").is_err());
        let greek = Layout::new("gr", "").unwrap();
        assert_eq!(greek.shortcut("ctrl+c").unwrap(), [CTRL, 46]);
    }

    #[test]
    fn text_follows_the_layout() {
        let de = Layout::new("de", "").unwrap();
        let strokes = de.text("Zö@\n").unwrap();
        let expected = [
            stroke(21, true, false),
            stroke(39, false, false),
            stroke(16, false, true),
            stroke(28, false, false),
        ];
        assert_eq!(strokes, expected);
        // On this layout the accent waits for a letter.
        assert_eq!(de.text("^").unwrap().len(), 2);
        let us = Layout::new("us", "").unwrap();
        assert_eq!(
            us.text("ö").unwrap_err(),
            "The keyboard layout us has no key for 'ö'"
        );
    }

    #[test]
    fn unknown_layouts_are_refused() {
        assert!(Layout::new("no-such-layout", "").is_none());
    }
}
