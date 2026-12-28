// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Finds the keys for letters. Keys are pressed by their place, and the system makes letters of
//! them with the layout of the user, so this does the same backwards.

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod system;

pub use system::Layout;

/// Keys have the numbers that Linux gives them.
pub const CTRL: u16 = 29;
pub const SHIFT: u16 = 42;
pub const ALT: u16 = 56;
pub const ALT_GR: u16 = 100;
pub const SUPER: u16 = 125;
const SPACE: u16 = 57;
pub const MUTE_MICROPHONE: u16 = 248;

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

impl Layout {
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
        "mute-microphone" => MUTE_MICROPHONE,
        _ => return None,
    })
}
