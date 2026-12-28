// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::System::Threading::GetSystemTimes;

use super::Times;

pub fn times() -> Option<Times> {
    let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
    // SAFETY: all three are there for the whole call.
    let result = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
    let number =
        |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    // The time of the kernel has the idle time in it.
    (result != 0).then(|| Times {
        all: number(kernel) + number(user),
        idle: number(idle),
    })
}
