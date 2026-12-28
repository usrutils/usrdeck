// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The files of the kernel.

use std::path::{Path, PathBuf};

use super::Times;

pub const HAS_HEAT: bool = true;

fn file(path: &str) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

pub fn times() -> Option<Times> {
    read_times(&file("/proc/stat"))
}

/// Used and all memory in bytes.
pub fn memory() -> Option<(f32, f32)> {
    read_memory(&file("/proc/meminfo"))
}

/// Received and sent bytes of all devices together.
pub fn traffic() -> (u64, u64) {
    read_traffic(&file("/proc/net/dev"), |name| {
        // Bridges and tunnels would count the same bytes again.
        let folder = Path::new("/sys/class/net").join(name);
        folder.join("device").exists()
    })
}

/// The one of the processor.
pub struct Sensor(PathBuf);

impl Sensor {
    pub fn find() -> Option<Self> {
        find_sensor(Path::new("/sys/class/hwmon")).map(Self)
    }

    /// In degrees Celsius.
    pub fn read(&self) -> Option<f32> {
        let heat: f32 = std::fs::read_to_string(&self.0).ok()?.trim().parse().ok()?;
        Some(heat / 1000.0)
    }
}

fn read_times(stat: &str) -> Option<Times> {
    let line = stat.lines().next()?.strip_prefix("cpu ")?;
    // The last two are in the first ones already.
    let numbers = line.split_whitespace().take(8);
    let numbers: Vec<u64> = numbers.filter_map(|number| number.parse().ok()).collect();
    let all: u64 = numbers.iter().sum();
    let idle = numbers.get(3)? + numbers.get(4)?;
    Some((all - idle, all))
}

fn read_memory(info: &str) -> Option<(f32, f32)> {
    let get = |name: &str| {
        let mut lines = info.lines();
        let line = lines.find_map(|line| line.strip_prefix(name))?;
        line.split_whitespace().next()?.parse::<f32>().ok()
    };
    let all = get("MemTotal:").filter(|all| *all > 0.0)?;
    Some(((all - get("MemAvailable:")?) * 1024.0, all * 1024.0))
}

fn read_traffic(table: &str, counts: impl Fn(&str) -> bool) -> (u64, u64) {
    let devices = table.lines().filter_map(|line| {
        let (name, numbers) = line.split_once(':')?;
        if !counts(name.trim()) {
            return None;
        }
        let mut numbers = numbers.split_whitespace();
        let down: u64 = numbers.next()?.parse().ok()?;
        let up: u64 = numbers.nth(7)?.parse().ok()?;
        Some((down, up))
    });
    devices.fold((0, 0), |all, one| (all.0 + one.0, all.1 + one.1))
}

/// The sensor of the processor among all of the computer.
fn find_sensor(folder: &Path) -> Option<PathBuf> {
    let chips = std::fs::read_dir(folder).ok()?.flatten();
    let mut found: Vec<(usize, PathBuf)> = chips
        .filter_map(|chip| {
            let chip = chip.path();
            let name = std::fs::read_to_string(chip.join("name")).ok()?;
            let known = ["k10temp", "zenpower", "coretemp", "cpu_thermal", "acpitz"];
            let place = known.iter().position(|known| *known == name.trim())?;
            let sensor = chip.join("temp1_input");
            sensor.exists().then_some((place, sensor))
        })
        .collect();
    found.sort();
    found.into_iter().next().map(|(_, sensor)| sensor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_files_of_the_kernel() {
        let first = read_times("cpu  100 0 100 700 100 0 0 0 0 0\ncpu0 1 1 1").unwrap();
        let second = read_times("cpu  175 0 125 800 100 0 0 0 0 0\n").unwrap();
        assert_eq!((first, second), ((200, 1000), (300, 1200)));
        assert_eq!(read_times("nothing"), None);
        let info = "MemTotal:       1000 kB\nMemFree: 1 kB\nMemAvailable:    250 kB\n";
        assert_eq!(read_memory(info), Some((768_000.0, 1_024_000.0)));
        assert_eq!(read_memory(""), None);
        let table = "Inter-|   Receive  |  Transmit\n face |bytes packets|bytes\n\
            lo: 5 1 0 0 0 0 0 0 5 1 0 0 0 0 0 0\n\
            eth0: 100 1 0 0 0 0 0 0 30 1 0 0 0 0 0 0\n wlan0: 7 1 0 0 0 0 0 0 2 1\n";
        assert_eq!(read_traffic(table, |name| name != "lo"), (107, 32));
    }
}
