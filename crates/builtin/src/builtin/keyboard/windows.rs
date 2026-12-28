// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! `SendInput` with the places of keys, which games understand, too. Text goes out as letters and
//! needs no layout. Windows keeps both away from programs that run as administrator, and says
//! nothing about it, so this looks at the window in front first.

use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, E_ACCESSDENIED, HANDLE};
use windows::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_MANDATORY_LABEL,
    TOKEN_QUERY, TokenIntegrityLevel,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, KEYEVENTF_UNICODE, SendInput, VIRTUAL_KEY,
    VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK, VK_MEDIA_STOP, VK_PAUSE,
    VK_RETURN, VK_SNAPSHOT, VK_TAB, VK_VOLUME_DOWN, VK_VOLUME_MUTE, VK_VOLUME_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use crate::audio;
use crate::builtin::layout::{Layout, MUTE_MICROPHONE};

/// Some programs lose keys that come faster.
const BETWEEN: Duration = Duration::from_millis(4);
const ABOVE: &str =
    "The window in front runs as administrator, and Windows keeps the keys of usrdeck away from it";

/// How Windows names a key.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Key {
    /// The place on the keyboard, and whether it is one of the keys that came later.
    Place(u16, bool),
    /// For keys without a place, or with more than one.
    Named(VIRTUAL_KEY),
}

/// The key with this number of Linux. Up to F12 the numbers are the same as the places.
fn key(number: u16) -> Option<Key> {
    let later = |place| Some(Key::Place(place, true));
    match number {
        119 => Some(Key::Named(VK_PAUSE)),
        99 => Some(Key::Named(VK_SNAPSHOT)),
        1..=88 => Some(Key::Place(number, false)),
        96 => later(0x1c),
        97 => later(0x1d),
        98 => later(0x35),
        100 => later(0x38),
        102 => later(0x47),
        103 => later(0x48),
        104 => later(0x49),
        105 => later(0x4b),
        106 => later(0x4d),
        107 => later(0x4f),
        108 => later(0x50),
        109 => later(0x51),
        110 => later(0x52),
        111 => later(0x53),
        125 => later(0x5b),
        126 => later(0x5c),
        127 => later(0x5d),
        183..=193 => Some(Key::Place(number - 183 + 0x64, false)),
        194 => Some(Key::Place(0x76, false)),
        113 => Some(Key::Named(VK_VOLUME_MUTE)),
        114 => Some(Key::Named(VK_VOLUME_DOWN)),
        115 => Some(Key::Named(VK_VOLUME_UP)),
        163 => Some(Key::Named(VK_MEDIA_NEXT_TRACK)),
        164 => Some(Key::Named(VK_MEDIA_PLAY_PAUSE)),
        165 => Some(Key::Named(VK_MEDIA_PREV_TRACK)),
        166 => Some(Key::Named(VK_MEDIA_STOP)),
        _ => None,
    }
}

fn input(key: VIRTUAL_KEY, place: u16, flags: KEYBD_EVENT_FLAGS, down: bool) -> INPUT {
    let up = if down {
        KEYBD_EVENT_FLAGS(0)
    } else {
        KEYEVENTF_KEYUP
    };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                wScan: place,
                dwFlags: flags | up,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn press(key: Key, down: bool) -> INPUT {
    match key {
        Key::Place(place, false) => input(VIRTUAL_KEY(0), place, KEYEVENTF_SCANCODE, down),
        Key::Place(place, true) => {
            let flags = KEYEVENTF_SCANCODE | KEYEVENTF_EXTENDEDKEY;
            input(VIRTUAL_KEY(0), place, flags, down)
        }
        // The media keys and the print key are among those that came later.
        Key::Named(VK_PAUSE) => input(VK_PAUSE, 0, KEYBD_EVENT_FLAGS(0), down),
        Key::Named(key) => input(key, 0, KEYEVENTF_EXTENDEDKEY, down),
    }
}

/// The presses that type a text. Lines and tabs are keys, because programs do not take them as
/// letters.
fn typed(text: &str) -> Vec<[INPUT; 2]> {
    let both = |key, letter, flags| {
        [
            input(key, letter, flags, true),
            input(key, letter, flags, false),
        ]
    };
    let text = text.replace("\r\n", "\n");
    let letters = text.encode_utf16().map(|unit| match unit {
        0x0a | 0x0d => both(VK_RETURN, 0x1c, KEYBD_EVENT_FLAGS(0)),
        0x09 => both(VK_TAB, 0x0f, KEYBD_EVENT_FLAGS(0)),
        unit => both(VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE),
    });
    letters.collect()
}

fn send(inputs: &[INPUT]) -> Result<(), String> {
    // SAFETY: the list is valid during the call, and all of it are keys.
    let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    if sent as usize == inputs.len() {
        return Ok(());
    }
    // Such as on the lock screen, or while Windows asks for permission.
    Err("Windows did not take the keys".into())
}

/// How much a process may do. More than ours: Windows does not let us send keys to it.
fn rank(process: HANDLE) -> windows::core::Result<u32> {
    let mut token = HANDLE::default();
    // The label is followed by its name. It is much shorter than this.
    let mut label = [0u64; 16];
    let mut size = 0;
    // SAFETY: all pointers are valid during the calls, and the name is inside of the label.
    unsafe {
        OpenProcessToken(process, TOKEN_QUERY, &mut token)?;
        let room = size_of_val(&label) as u32;
        let place = Some(label.as_mut_ptr().cast());
        let found = GetTokenInformation(token, TokenIntegrityLevel, place, room, &mut size);
        let _ = CloseHandle(token);
        found?;
        let sid = (*label.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
        let last = u32::from(*GetSidSubAuthorityCount(sid)).saturating_sub(1);
        Ok(*GetSidSubAuthority(sid, last))
    }
}

fn is_above() -> bool {
    let mut number = 0;
    // SAFETY: only questions, and the process is closed again.
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut number));
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, number) else {
            // There is no window, or it is one of the system.
            return false;
        };
        let theirs = rank(process);
        let _ = CloseHandle(process);
        match (theirs, rank(GetCurrentProcess())) {
            (Ok(theirs), Ok(ours)) => theirs > ours,
            // Only processes with more rights refuse this.
            (Err(error), Ok(_)) => error.code() == E_ACCESSDENIED,
            _ => false,
        }
    }
}

#[derive(Default)]
pub struct Keys {
    layout: Option<Layout>,
}

impl Keys {
    /// There is nothing to prepare.
    pub fn open(&mut self) -> Result<(), String> {
        Ok(())
    }

    /// Nobody else would release them.
    pub fn close(&mut self, held: Vec<u16>) {
        let up = held.into_iter().filter_map(key);
        let up: Vec<INPUT> = up.map(|key| press(key, false)).collect();
        if !up.is_empty() {
            let _ = send(&up);
        }
    }

    pub fn text(&mut self, text: &str) -> Result<(), String> {
        if is_above() {
            return Err(ABOVE.into());
        }
        // In pieces, because some programs lose letters of a long text that comes at once.
        for letters in typed(text).chunks(8) {
            send(letters.as_flattened())?;
            std::thread::sleep(BETWEEN);
        }
        Ok(())
    }

    pub fn emit(&mut self, keys: &[(u16, bool)]) -> Result<(), String> {
        // Media keys go to Windows itself, not to a window.
        let is_place = |number| matches!(key(number), Some(Key::Place(..)));
        if keys.iter().any(|(key, down)| *down && is_place(*key)) && is_above() {
            return Err(ABOVE.into());
        }
        for (number, down) in keys {
            // Keyboards for Windows have no such key.
            if *number == MUTE_MICROPHONE {
                if *down {
                    audio::toggle_microphone()?;
                }
                continue;
            }
            let key = key(*number).ok_or("Windows has no such key")?;
            send(&[press(key, *down)])?;
            std::thread::sleep(BETWEEN);
        }
        Ok(())
    }

    /// The one of the window in front, because each window can have its own.
    pub fn layout(&mut self) -> Result<&Layout, String> {
        Ok(self.layout.insert(Layout::current()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin::layout::media;

    fn parts(input: &INPUT) -> (u16, u16, u32) {
        // SAFETY: all of them are keys.
        let key = unsafe { input.Anonymous.ki };
        (key.wVk.0, key.wScan, key.dwFlags.0)
    }

    #[test]
    fn keys_have_places() {
        assert_eq!(key(30), Some(Key::Place(0x1e, false)));
        assert_eq!(key(88), Some(Key::Place(0x58, false)));
        assert_eq!(key(105), Some(Key::Place(0x4b, true)));
        assert_eq!(key(183), Some(Key::Place(0x64, false)));
        assert_eq!(key(194), Some(Key::Place(0x76, false)));
        assert_eq!(key(300), None);
        for name in [
            "play-pause",
            "next",
            "previous",
            "stop",
            "volume-up",
            "mute",
        ] {
            assert!(matches!(key(media(name).unwrap()), Some(Key::Named(_))));
        }
        assert_eq!(parts(&press(Key::Place(0x4b, true), false)), (0, 0x4b, 11));
    }

    #[test]
    fn text_is_typed_as_letters() {
        let letters = typed("ä\r\n🎵");
        // The last one has two halves.
        assert_eq!(letters.len(), 4);
        assert_eq!(parts(&letters[0][0]), (0, 0xe4, 4));
        assert_eq!(parts(&letters[0][1]), (0, 0xe4, 6));
        assert_eq!(parts(&letters[1][0]), (VK_RETURN.0, 0x1c, 0));
    }
}
