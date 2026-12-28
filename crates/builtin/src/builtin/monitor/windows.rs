// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use windows::Win32::Foundation::{ERROR_SUCCESS, FILETIME};
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

use super::Times;

/// Windows tells the temperature of the processor only to drivers.
pub const HAS_HEAT: bool = false;
/// The first bit of the flags: it is a device and not a bridge or a tunnel, which would count the
/// same bytes again.
const DEVICE: u8 = 1;
/// The second bit: a filter on top of a device, with the same numbers.
const FILTER: u8 = 2;

pub fn times() -> Option<Times> {
    let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
    // SAFETY: the places for the answers are valid during the call.
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    let whole =
        |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    // The time of the kernel has the idle one in it.
    let all = whole(kernel) + whole(user);
    Some((all.saturating_sub(whole(idle)), all))
}

/// Used and all memory in bytes.
pub fn memory() -> Option<(f32, f32)> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..MEMORYSTATUSEX::default()
    };
    // SAFETY: the place for the answer is valid and knows its size.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    let all = status.ullTotalPhys;
    let used = all.saturating_sub(status.ullAvailPhys);
    (all > 0).then_some((used as f32, all as f32))
}

/// Received and sent bytes of all devices together.
pub fn traffic() -> (u64, u64) {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: the list has as many entries as it says, and is given back after the last look.
    unsafe {
        if GetIfTable2(&mut table) != ERROR_SUCCESS || table.is_null() {
            return (0, 0);
        }
        let first = (&raw const (*table).Table).cast();
        let all: &[windows::Win32::NetworkManagement::IpHelper::MIB_IF_ROW2] =
            std::slice::from_raw_parts(first, (*table).NumEntries as usize);
        let counts = all
            .iter()
            .filter(|row| row.InterfaceAndOperStatusFlags._bitfield & (DEVICE | FILTER) == DEVICE);
        let sum = counts.fold((0, 0), |sum, row| {
            (sum.0 + row.InOctets, sum.1 + row.OutOctets)
        });
        FreeMibTable(table.cast());
        sum
    }
}

pub struct Sensor;

impl Sensor {
    pub fn find() -> Option<Self> {
        None
    }

    pub fn read(&self) -> Option<f32> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_tells_the_load() {
        let (busy, all) = times().unwrap();
        assert!(busy <= all && all > 0);
        let (used, all) = memory().unwrap();
        assert!(used > 0.0 && used <= all);
        // Nobody can say how much it is, only that asking works.
        println!("{:?}", traffic());
    }
}
