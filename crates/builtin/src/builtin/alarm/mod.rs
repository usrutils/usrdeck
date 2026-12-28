// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Wakes the provider at a time of the wall clock, also when the clock was set or the computer
//! slept, which a normal timeout would miss.

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod system;

pub use system::Alarm;

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;
    use std::time::{Duration, SystemTime};

    use super::Alarm;

    #[test]
    fn a_time_that_is_over_rings_at_once() {
        let (sender, rings) = channel();
        let alarm = Alarm::start(move || sender.send(()).is_ok());
        alarm.set(Some(SystemTime::now() - Duration::from_secs(1)));
        assert!(rings.recv_timeout(Duration::from_secs(5)).is_ok());
        alarm.stop();
    }
}
