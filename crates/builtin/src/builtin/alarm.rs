// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Wakes the provider at a time of the wall clock. The kernel also wakes it when the clock was
//! set or the computer slept, which a normal timeout would miss.

use std::os::fd::OwnedFd;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use rustix::io::Errno;
use rustix::time::{
    Itimerspec, TimerfdClockId, TimerfdFlags, TimerfdTimerFlags, Timespec, timerfd_create,
    timerfd_settime,
};

use crate::worker::spawn;

pub struct Alarm {
    /// None when the kernel gives no timer. Clocks stand still then.
    timer: Option<Arc<OwnedFd>>,
    stopped: Arc<AtomicBool>,
}

impl Alarm {
    /// `ring` returns false when nobody listens any more.
    pub fn start(ring: impl Fn() -> bool + Send + 'static) -> Self {
        let timer = timerfd_create(TimerfdClockId::Realtime, TimerfdFlags::CLOEXEC);
        let timer = timer.ok().map(Arc::new);
        let stopped = Arc::new(AtomicBool::new(false));
        if let Some(timer) = timer.clone() {
            let stopped = stopped.clone();
            spawn("alarm", move || {
                let mut count = [0; 8];
                loop {
                    match rustix::io::read(&*timer, &mut count) {
                        Ok(_) | Err(Errno::CANCELED) => {}
                        Err(Errno::INTR) => continue,
                        Err(_) => return,
                    }
                    if stopped.load(Ordering::Relaxed) || !ring() {
                        return;
                    }
                }
            });
        }
        Self { timer, stopped }
    }

    pub fn set(&self, at: Option<SystemTime>) {
        let Some(timer) = &self.timer else {
            return;
        };
        let since = at.map(|at| {
            at.duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
        });
        // Zero turns it off.
        let value = since.map_or((0, 0), |since| {
            (
                since.as_secs() as i64,
                i64::from(since.subsec_nanos()).max(1),
            )
        });
        let spec = Itimerspec {
            it_interval: Timespec {
                tv_sec: 0,
                tv_nsec: 0,
            },
            it_value: Timespec {
                tv_sec: value.0,
                tv_nsec: value.1,
            },
        };
        let flags = TimerfdTimerFlags::ABSTIME | TimerfdTimerFlags::CANCEL_ON_SET;
        // It reports an earlier change of the clock here, and sets the timer all the same.
        let _ = timerfd_settime(&**timer, flags, &spec);
    }

    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        self.set(Some(SystemTime::UNIX_EPOCH));
    }
}
