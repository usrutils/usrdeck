// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::fs;

use super::Times;

pub fn times() -> Option<Times> {
    read(&fs::read_to_string("/proc/stat").ok()?)
}

fn read(stat: &str) -> Option<Times> {
    let line = stat.lines().next()?.strip_prefix("cpu ")?;
    // Guests are counted in the first two already.
    let times = line.split_whitespace().take(8);
    let times: Vec<u64> = times.map(|time| time.parse().ok()).collect::<Option<_>>()?;
    Some(Times {
        all: times.iter().sum(),
        // Waiting for a disk is not work.
        idle: times.get(3)? + times.get(4)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_first_line() {
        let of = |text| read(text).unwrap();
        let old = of("cpu  100 0 100 700 100 0 0 0 50 0\ncpu0 1 2 3");
        let new = of("cpu  180 0 100 710 110 0 0 0 90 0\n");
        assert_eq!(new.percent_since(old), Some(80));
        assert_eq!((old.all, old.idle), (1000, 800));
        assert_eq!(read("cpu  1 2"), None);
        assert_eq!(read(""), None);
    }
}
