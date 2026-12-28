// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The layouts of Windows. It answers one letter after the other, so nothing is kept.

use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayout, HKL, MAPVK_VK_TO_VSC_EX, MapVirtualKeyExW, VkKeyScanExW,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use super::Stroke;

pub struct Layout {
    layout: HKL,
}

impl Layout {
    pub fn current() -> Self {
        // SAFETY: only questions. Without a window it is the layout of this thread.
        let layout = unsafe {
            let thread = GetWindowThreadProcessId(GetForegroundWindow(), None);
            GetKeyboardLayout(thread)
        };
        Self { layout }
    }

    pub fn letter(&self, letter: char) -> Option<Stroke> {
        let mut units = [0; 2];
        let [unit] = letter.encode_utf16(&mut units) else {
            return None;
        };
        // SAFETY: only questions about numbers.
        let (found, place) = unsafe {
            let found = VkKeyScanExW(*unit, self.layout) as u16;
            let key = u32::from(found & 0xff);
            let place = MapVirtualKeyExW(key, MAPVK_VK_TO_VSC_EX, Some(self.layout));
            (found, place)
        };
        stroke(found, place)
    }
}

/// `found` has the key in its lower half and what has to be held in the upper one.
fn stroke(found: u16, place: u32) -> Option<Stroke> {
    let [_, held] = found.to_le_bytes();
    // Ctrl and Alt together are the key on the right. Ctrl alone makes no letters.
    let (shift, alt_gr) = match held {
        0..=1 => (held == 1, false),
        6..=7 => (held == 7, true),
        _ => return None,
    };
    // Letters are only on keys that have the same number on Linux.
    let key = u16::try_from(place)
        .ok()
        .filter(|place| (1..=88).contains(place))?;
    Some(Stroke { key, shift, alt_gr })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin::layout::{ALT, CTRL, SHIFT};
    use windows::Win32::UI::Input::KeyboardAndMouse::{KLF_NOTELLSHELL, LoadKeyboardLayoutW};
    use windows::core::HSTRING;

    #[test]
    fn answers_of_windows_become_keys() {
        let stroked = |key, shift, alt_gr| Some(Stroke { key, shift, alt_gr });
        assert_eq!(stroke(0x0141, 0x1e), stroked(30, true, false));
        assert_eq!(stroke(0x0651, 0x10), stroked(16, false, true));
        assert_eq!(stroke(0x0241, 0x1e), None);
        assert_eq!(stroke(0xffff, 0), None);
    }

    #[test]
    fn shortcuts_follow_the_layout() {
        let load = |name: &str| Layout {
            // SAFETY: the name is valid during the call.
            layout: unsafe { LoadKeyboardLayoutW(&HSTRING::from(name), KLF_NOTELLSHELL) }.unwrap(),
        };
        let us = load("00000409");
        assert_eq!(us.shortcut("ctrl+shift+m").unwrap(), [CTRL, SHIFT, 50]);
        assert_eq!(us.shortcut("ctrl++").unwrap(), [CTRL, SHIFT, 13]);
        assert_eq!(us.shortcut("Alt+F4").unwrap(), [ALT, 62]);
        assert!(us.shortcut("ctrl+nothing").is_err());
        let de = load("00000407");
        // Wine and small installations have only one.
        if de.layout != us.layout {
            assert_eq!(de.shortcut("ctrl+z").unwrap(), [CTRL, 21]);
        }
    }
}
