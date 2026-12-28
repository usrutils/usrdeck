// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Windows tells when another window comes to the front.

use std::sync::mpsc::channel;
use std::thread::JoinHandle;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EVENT_SYSTEM_FOREGROUND, EnumChildWindows, GetForegroundWindow, GetMessageW,
    GetWindowThreadProcessId, KillTimer, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
    SetTimer, WINEVENT_OUTOFCONTEXT, WM_APP, WM_QUIT, WM_TIMER,
};
use windows::core::BOOL;

use super::Front;
use crate::when::programs::{name_of, names_of};
use crate::worker::spawn;

pub const NOTE: &str = "Looks only at the program of the active window, never at titles.";
/// Apps from the store have their window inside of one of this program.
const FRAME: &str = "applicationframehost";
/// Until such an app has put its window there, in milliseconds.
const SETTLE: u32 = 400;

/// There is nothing that a crash could leave.
pub fn clean() {}

/// Looks as long as this is there.
pub struct Eye {
    /// The number of the thread for messages.
    number: u32,
    thread: Option<JoinHandle<()>>,
}

impl Eye {
    /// `tell` returns false when nobody listens any more.
    pub fn open(tell: impl Fn(Front) -> bool + Send + 'static) -> Option<Self> {
        let (sender, number) = channel();
        let thread = spawn("window", move || {
            let mut message = MSG::default();
            // SAFETY: only this thread uses the message, and the question makes its queue.
            unsafe {
                let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
                let _ = sender.send(GetCurrentThreadId());
            }
            look(&tell);
        });
        let number = number.recv().ok()?;
        Some(Self { number, thread })
    }
}

impl Drop for Eye {
    fn drop(&mut self) {
        // SAFETY: only a message. If the thread has ended, it goes nowhere.
        let _ = unsafe { PostThreadMessageW(self.number, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Windows calls this on the thread that waits for messages, but does not end the wait.
unsafe extern "system" fn changed(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _window: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    // SAFETY: a message to this thread.
    let _ = unsafe { PostThreadMessageW(GetCurrentThreadId(), WM_APP, WPARAM(0), LPARAM(0)) };
}

fn look(tell: &dyn Fn(Front) -> bool) {
    let event = EVENT_SYSTEM_FOREGROUND;
    // SAFETY: the function stays, and the hook is taken away before the thread ends.
    let hook = unsafe {
        SetWinEventHook(
            event,
            event,
            None,
            Some(changed),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    };
    if hook.is_invalid() {
        tell(Err("Windows does not tell which window is in front".into()));
        return;
    }
    let mut told = None;
    let mut timer = 0;
    loop {
        let front = front();
        if told.as_ref() != Some(&front) {
            told = Some(front.clone());
            if !tell(Ok(front)) {
                break;
            }
        }
        if !wait(&mut timer) {
            break;
        }
    }
    // SAFETY: it is the hook from above.
    let _ = unsafe { UnhookWinEvent(hook) };
}

/// Until it is worth another look. False at the end.
fn wait(timer: &mut usize) -> bool {
    let mut message = MSG::default();
    // SAFETY: the message and the timer belong to this thread.
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            match message.message {
                WM_APP => {
                    *timer = SetTimer(None, *timer, SETTLE, None);
                    return true;
                }
                WM_TIMER if message.wParam.0 == *timer => {
                    let _ = KillTimer(None, *timer);
                    *timer = 0;
                    return true;
                }
                _ => {
                    DispatchMessageW(&message);
                }
            }
        }
    }
    false
}

fn process_of(window: HWND) -> u32 {
    let mut number = 0;
    // SAFETY: only a question. It stays 0 when there is no such window.
    unsafe { GetWindowThreadProcessId(window, Some(&mut number)) };
    number
}

fn front() -> Vec<String> {
    // SAFETY: only a question.
    let window = unsafe { GetForegroundWindow() };
    let mut number = process_of(window);
    let mut name = name_of(number).filter(|_| number != 0);
    if name.as_deref() == Some(FRAME) {
        // The frame first, then the app that was found in it.
        let mut both = (number, 0);
        let place = LPARAM(&raw mut both as isize);
        // SAFETY: the function gets the place of `both`, which lives longer than the call.
        let _ = unsafe { EnumChildWindows(Some(window), Some(inside), place) };
        if both.1 != 0 {
            number = both.1;
            name = name_of(number);
        }
    }
    name.map_or_else(Vec::new, |name| names_of(number, name))
}

/// Finds the first window of another process.
unsafe extern "system" fn inside(window: HWND, both: LPARAM) -> BOOL {
    // SAFETY: `front` gives the place, and waits until this is done.
    let both = unsafe { &mut *(both.0 as *mut (u32, u32)) };
    let number = process_of(window);
    if number != 0 && number != both.0 {
        both.1 = number;
        return false.into();
    }
    true.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn it_tells_at_once_and_ends_when_nobody_needs_it() {
        let (sender, fronts) = channel();
        let eye = Eye::open(move |front| sender.send(front).is_ok()).unwrap();
        // Which one it is depends on the computer.
        let first = fronts.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(first.is_ok());
        drop(eye);
        while fronts.try_recv().is_ok() {}
        assert!(fronts.recv_timeout(Duration::from_secs(1)).is_err());
    }
}
