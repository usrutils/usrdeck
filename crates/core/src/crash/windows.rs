// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::env;
use std::ptr::null_mut;

use windows_sys::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};

use super::Facts;
use crate::windows::{narrow, wide};

const KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
/// From this build on it is Windows 11, but the registry still says 10.
const ELEVEN: u32 = 22_000;

pub fn facts() -> Facts {
    let build = text("CurrentBuildNumber").unwrap_or_default();
    let number: u32 = build.parse().unwrap_or_default();
    let name = text("ProductName").unwrap_or_else(|| "Windows".into());
    let name = if number >= ELEVEN {
        name.replace("Windows 10", "Windows 11")
    } else {
        name
    };
    let version = text("DisplayVersion").or_else(|| text("ReleaseId"));
    let system = [Some(name), version].into_iter().flatten();
    let update = number_of("UBR").map_or(String::new(), |update| format!(".{update}"));
    vec![
        ("System", system.collect::<Vec<_>>().join(" ")),
        ("Build", format!("{build}{update}, {}", env::consts::ARCH)),
    ]
}

fn text(name: &str) -> Option<String> {
    let mut buffer = [0_u16; 128];
    let mut size = size_of_val(&buffer) as u32;
    // SAFETY: the names end with a zero, and the size is the one of the buffer.
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(KEY).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    (result == 0).then(|| narrow(&buffer))
}

fn number_of(name: &str) -> Option<u32> {
    let mut number = 0_u32;
    let mut size = size_of_val(&number) as u32;
    // SAFETY: the names end with a zero, and the size is the one of the number.
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(KEY).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&raw mut number).cast(),
            &mut size,
        )
    };
    (result == 0).then_some(number)
}
