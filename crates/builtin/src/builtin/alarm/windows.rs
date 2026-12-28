// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A timer of Windows for a time of the wall clock. It follows when somebody sets the clock
//! forward. Back is noticed by a look every now and then, but only while a time is set.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CancelWaitableTimer, CreateEventW,
    CreateWaitableTimerExW, INFINITE, SetEvent, SetWaitableTimer, TIMER_ALL_ACCESS,
    WaitForMultipleObjects,
};

use crate::system::since_start;
use crate::worker::spawn;

/// From 1601, where the clock of Windows starts, to 1970, in seconds.
const BEFORE: u64 = 11_644_473_600;
/// Between two looks whether somebody set the clock.
const LOOK: Duration = Duration::from_secs(10);
/// The clock is corrected by a little all the time.
const JUMP: Duration = Duration::from_millis(500);

struct Timer {
    timer: HANDLE,
    /// A time is set, or it is the end.
    changed: HANDLE,
}

// SAFETY: these handles may be used from every thread, and they are closed with the last one.
unsafe impl Send for Timer {}
// SAFETY: as above.
unsafe impl Sync for Timer {}

impl Timer {
    fn new() -> windows::core::Result<Self> {
        let all = TIMER_ALL_ACCESS.0;
        // SAFETY: neither has a name or special rights.
        unsafe {
            let changed = CreateEventW(None, false, false, None)?;
            // Without the first flag it is up to 16 milliseconds late.
            let timer =
                CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, all)
                    .or_else(|_| CreateWaitableTimerExW(None, None, 0, all));
            match timer {
                Ok(timer) => Ok(Self { timer, changed }),
                Err(error) => {
                    let _ = CloseHandle(changed);
                    Err(error)
                }
            }
        }
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        // SAFETY: nobody else has them any more.
        unsafe {
            let _ = CloseHandle(self.timer);
            let _ = CloseHandle(self.changed);
        }
    }
}

pub struct Alarm {
    /// None when Windows gives no timer. Clocks stand still then.
    timer: Option<Arc<Timer>>,
    is_set: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
}

impl Alarm {
    /// `ring` returns false when nobody listens any more.
    pub fn start(ring: impl Fn() -> bool + Send + 'static) -> Self {
        let timer = Timer::new().ok().map(Arc::new);
        let is_set = Arc::new(AtomicBool::new(false));
        let stopped = Arc::new(AtomicBool::new(false));
        if let Some(timer) = timer.clone() {
            let (is_set, stopped) = (is_set.clone(), stopped.clone());
            spawn("alarm", move || wait(&timer, &is_set, &stopped, &ring));
        }
        Self {
            timer,
            is_set,
            stopped,
        }
    }

    pub fn set(&self, at: Option<SystemTime>) {
        let Some(timer) = &self.timer else {
            return;
        };
        // SAFETY: the handles are open as long as `timer` is there.
        unsafe {
            let Some(at) = at else {
                self.is_set.store(false, Ordering::Relaxed);
                let _ = CancelWaitableTimer(timer.timer);
                return;
            };
            let _ = SetWaitableTimer(timer.timer, &ticks(at), 0, None, None, false);
            if !self.is_set.swap(true, Ordering::Relaxed) {
                let _ = SetEvent(timer.changed);
            }
        }
    }

    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        if let Some(timer) = &self.timer {
            // SAFETY: as in `set`.
            let _ = unsafe { SetEvent(timer.changed) };
        }
    }
}

/// In steps of 100 nanoseconds. Rounded up, or it would ring before the time.
fn ticks(at: SystemTime) -> i64 {
    let since = at
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    let ticks =
        (since.as_secs() + BEFORE) * 10_000_000 + u64::from(since.subsec_nanos()).div_ceil(100);
    ticks as i64
}

/// The wall clock at the start of the computer. It only changes when somebody sets the clock.
fn origin() -> Duration {
    let wall = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    wall.unwrap_or_default().saturating_sub(since_start())
}

fn wait(timer: &Timer, is_set: &AtomicBool, stopped: &AtomicBool, ring: &dyn Fn() -> bool) {
    let mut before = origin();
    loop {
        let look = match is_set.load(Ordering::Relaxed) {
            true => LOOK.as_millis() as u32,
            false => INFINITE,
        };
        // SAFETY: the handles are open as long as `timer` is there.
        let end = unsafe { WaitForMultipleObjects(&[timer.timer, timer.changed], false, look) };
        if stopped.load(Ordering::Relaxed) {
            return;
        }
        let now = origin();
        let was_set = now.abs_diff(before) > JUMP;
        before = now;
        let rings = end == WAIT_OBJECT_0;
        if !rings && end != WAIT_TIMEOUT && end.0 != WAIT_OBJECT_0.0 + 1 {
            return;
        }
        if (rings || was_set) && !ring() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn it_rings_at_the_time_and_not_before() {
        let (sender, rings) = channel();
        let alarm = Alarm::start(move || sender.send(SystemTime::now()).is_ok());
        let at = SystemTime::now() + Duration::from_millis(300);
        alarm.set(Some(at));
        let rang = rings.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(rang >= at, "{:?}", at.duration_since(rang));
        // One in the past rings at once, and one that was taken back does not.
        alarm.set(Some(SystemTime::UNIX_EPOCH));
        rings.recv_timeout(Duration::from_secs(10)).unwrap();
        alarm.set(Some(SystemTime::now() + Duration::from_millis(200)));
        alarm.set(None);
        assert!(rings.recv_timeout(Duration::from_millis(600)).is_err());
        alarm.stop();
        // The thread ends, and with it the other half of the channel.
        assert!(rings.recv_timeout(Duration::from_secs(10)).is_err());
    }

    #[test]
    fn the_clock_of_windows_starts_earlier() {
        assert_eq!(ticks(SystemTime::UNIX_EPOCH), 116_444_736_000_000_000);
        let later = SystemTime::UNIX_EPOCH + Duration::from_nanos(200);
        assert_eq!(ticks(later), 116_444_736_000_000_002);
    }
}
