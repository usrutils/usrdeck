// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Finds the keys for letters. A virtual keyboard presses keys by their place, and the desktop
//! makes letters of them with the layout of the user, so this does the same backwards.

use std::collections::HashMap;

use xkbcommon::xkb;

pub const CTRL: u16 = 29;
pub const SHIFT: u16 = 42;
pub const ALT: u16 = 56;
pub const ALT_GR: u16 = 100;
pub const SUPER: u16 = 125;
const SPACE: u16 = 57;

/// Accents that wait for the next letter. A space after them types the accent alone.
const DEAD: [(char, u32); 5] = [
    ('^', xkb::keysyms::KEY_dead_circumflex),
    ('`', xkb::keysyms::KEY_dead_grave),
    ('´', xkb::keysyms::KEY_dead_acute),
    ('~', xkb::keysyms::KEY_dead_tilde),
    ('¨', xkb::keysyms::KEY_dead_diaeresis),
];

/// A key with what has to be held down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stroke {
    pub key: u16,
    pub shift: bool,
    pub alt_gr: bool,
}

impl Stroke {
    pub fn modifiers(self) -> impl Iterator<Item = u16> {
        let shift = self.shift.then_some(SHIFT);
        shift.into_iter().chain(self.alt_gr.then_some(ALT_GR))
    }
}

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

    fn letter(&self, letter: char) -> Option<Stroke> {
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

    /// The keys of a combination such as `ctrl+shift+m`, in the order in which they go down.
    pub fn shortcut(&self, text: &str) -> Result<Vec<u16>, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("No keys are set".into());
        }
        let mut keys: Vec<u16> = Vec::new();
        let mut add = |key: u16| {
            if !keys.contains(&key) {
                keys.push(key);
            }
        };
        // `ctrl++` means the plus key.
        let (names, plus) = match text.strip_suffix('+') {
            Some(rest) => (rest.strip_suffix('+').unwrap_or(rest), true),
            None => (text, false),
        };
        let names = names
            .split('+')
            .map(str::trim)
            .filter(|name| !name.is_empty());
        for name in names.chain(plus.then_some("plus")) {
            let small = name.to_lowercase();
            if let Some(key) = named(&small) {
                add(key);
                continue;
            }
            let letter = match small.as_str() {
                "plus" => Some('+'),
                "minus" => Some('-'),
                "comma" => Some(','),
                "period" => Some('.'),
                _ => {
                    let mut letters = small.chars();
                    letters.next().filter(|_| letters.next().is_none())
                }
            };
            let stroke = letter
                .and_then(|letter| self.letter(letter).or_else(|| latin(letter)))
                .ok_or_else(|| format!("There is no key {name:?}"))?;
            stroke.modifiers().for_each(&mut add);
            add(stroke.key);
        }
        Ok(keys)
    }
}

/// Shortcuts use Latin letters, also with a Greek or Cyrillic layout. They are on the keys
/// where an American keyboard has them.
fn latin(letter: char) -> Option<Stroke> {
    let rows = [
        (2, "1234567890-="),
        (16, "qwertyuiop[]"),
        (30, "asdfghjkl;'`"),
        (44, "zxcvbnm,./"),
    ];
    rows.iter().find_map(|(first, row)| {
        Some(Stroke {
            key: first + row.find(letter)? as u16,
            shift: false,
            alt_gr: false,
        })
    })
}

/// Keys that are at the same place in every layout.
fn named(name: &str) -> Option<u16> {
    let number = name.strip_prefix('f').and_then(|rest| rest.parse().ok());
    if let Some(number) = number {
        return match number {
            1..=10 => Some(58 + number),
            11 | 12 => Some(76 + number),
            13..=24 => Some(170 + number),
            _ => None,
        };
    }
    Some(match name {
        "ctrl" | "control" => CTRL,
        "shift" => SHIFT,
        "alt" => ALT,
        "altgr" => ALT_GR,
        "super" | "meta" | "cmd" | "win" | "platform" => SUPER,
        "enter" | "return" => 28,
        "escape" | "esc" => 1,
        "tab" => 15,
        "space" => SPACE,
        "backspace" => 14,
        "delete" | "del" => 111,
        "insert" => 110,
        "home" => 102,
        "end" => 107,
        "pageup" => 104,
        "pagedown" => 109,
        "up" => 103,
        "down" => 108,
        "left" => 105,
        "right" => 106,
        "print" | "printscreen" => 99,
        "pause" => 119,
        "menu" => 127,
        "capslock" => 58,
        "numlock" => 69,
        "scrolllock" => 70,
        _ => return media(name),
    })
}

pub fn media(name: &str) -> Option<u16> {
    Some(match name {
        "play-pause" => 164,
        "next" => 163,
        "previous" => 165,
        "stop" => 166,
        "volume-up" => 115,
        "volume-down" => 114,
        "mute" => 113,
        "mute-microphone" => 248,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
