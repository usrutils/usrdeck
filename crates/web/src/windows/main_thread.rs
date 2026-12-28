// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Everything of WebView2 belongs to the first thread, which handles the messages of Windows.
//! Timers and other threads reach it through a window that nobody sees.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::{Arc, Mutex, Once, PoisonError};
use std::time::Duration;

use ::windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use ::windows::Win32::System::LibraryLoader::GetModuleHandleW;
use ::windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, HWND_MESSAGE, KillTimer, PostMessageW, RegisterClassExW,
    SetTimer, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_TIMER, WNDCLASSEXW,
};
use ::windows::core::{PCWSTR, w};

const CLASS: PCWSTR = w!("usrdeck-web-messages");
const HEAR: u32 = WM_APP + 1;

type Run = Rc<dyn Fn()>;

thread_local! {
    static WINDOW: Cell<Option<HWND>> = const { Cell::new(None) };
    static RUNS: RefCell<HashMap<usize, Run>> = RefCell::default();
    static LAST: Cell<usize> = const { Cell::new(0) };
}

/// Drops everything that waits for something, with the pages in it. This is the usual end.
pub fn clear() {
    // What goes may start or stop others.
    loop {
        let old = RUNS.take();
        if old.is_empty() {
            break;
        }
        drop(old);
    }
}

/// Ends at once, also from the middle of something. Nothing is dropped, because the pages could
/// still be in use, and Windows and the engine clean up behind a process.
pub fn leave(code: i32) -> ! {
    let _ = RUNS.try_with(|runs| {
        if let Ok(mut runs) = runs.try_borrow_mut() {
            std::mem::forget(std::mem::take(&mut *runs));
        }
    });
    std::process::exit(code);
}

fn window() -> HWND {
    static ONCE: Once = Once::new();
    if let Some(window) = WINDOW.get() {
        return window;
    }
    // SAFETY: the class name is a constant, and the function below fits.
    let window = unsafe {
        let module = GetModuleHandleW(None).unwrap_or_default();
        ONCE.call_once(|| {
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(handle),
                hInstance: module.into(),
                lpszClassName: CLASS,
                ..WNDCLASSEXW::default()
            };
            RegisterClassExW(&class);
        });
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            CLASS,
            w!(""),
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(module.into()),
            None,
        )
    };
    let window = window.unwrap_or_else(|error| {
        eprintln!("there is no window for messages: {error}");
        leave(1);
    });
    WINDOW.set(Some(window));
    window
}

fn keep(run: Run) -> usize {
    let number = LAST.get() + 1;
    LAST.set(number);
    RUNS.with_borrow_mut(|runs| runs.insert(number, run));
    number
}

fn forget(number: usize) {
    // It goes after the list is free again: what it holds may forget others.
    let gone = RUNS.try_with(|runs| runs.borrow_mut().remove(&number));
    drop(gone);
}

/// SAFETY: Windows calls it for our window, on its thread.
unsafe extern "system" fn handle(
    window: HWND,
    message: u32,
    word: WPARAM,
    long: LPARAM,
) -> LRESULT {
    if message == HEAR || message == WM_TIMER {
        // A panic in here would end the process, so this also works while the thread ends.
        let run = RUNS.try_with(|runs| runs.try_borrow().ok()?.get(&word.0).cloned());
        if let Ok(Some(run)) = run {
            run();
        }
        return LRESULT(0);
    }
    // SAFETY: these are the values that we got.
    unsafe { DefWindowProcW(window, message, word, long) }
}

/// Runs something once after a while, unless it is dropped before.
pub struct Timer(usize);

impl Timer {
    pub fn new(pause: Duration, run: impl FnOnce() + 'static) -> Self {
        let run = Cell::new(Some(run));
        let number = Rc::new(Cell::new(0));
        let own = number.clone();
        number.set(start(pause, move || {
            stop(own.get());
            if let Some(run) = run.take() {
                run();
            }
        }));
        Self(number.get())
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        stop(self.0);
    }
}

fn start(pause: Duration, run: impl Fn() + 'static) -> usize {
    let number = keep(Rc::new(run));
    let pause = u32::try_from(pause.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: the window is ours, and the number belongs to nobody else.
    unsafe { SetTimer(Some(window()), number, pause, None) };
    number
}

fn stop(number: usize) {
    if let Ok(Some(window)) = WINDOW.try_with(Cell::get) {
        // SAFETY: the window is ours. A timer that is gone is only an error.
        let _ = unsafe { KillTimer(Some(window), number) };
    }
    forget(number);
}

/// Calls it again and again until it returns false.
pub fn every(pause: Duration, run: impl FnMut() -> bool + 'static) {
    let run = RefCell::new(run);
    let number = Rc::new(Cell::new(0));
    let own = number.clone();
    number.set(start(pause, move || {
        // It is busy when Windows handles a message in between. The next time is soon.
        let is_over = run.try_borrow_mut().is_ok_and(|mut run| !run());
        if is_over {
            stop(own.get());
        }
    }));
}

/// Speaks to the first thread from any other.
pub struct Mouth<T> {
    waiting: Arc<Mutex<VecDeque<T>>>,
    window: isize,
    number: usize,
}

impl<T: Send> Mouth<T> {
    pub fn say(&self, message: T) {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.push_back(message);
        drop(waiting);
        let window = HWND(self.window as *mut _);
        // SAFETY: only a number goes in. The window lives as long as the process.
        let _ = unsafe { PostMessageW(Some(window), HEAR, WPARAM(self.number), LPARAM(0)) };
    }
}

/// `run` gets on this thread what others say, one after the other.
pub fn hear<T: Send + 'static>(run: impl Fn(T) + 'static) -> Mouth<T> {
    let waiting = Arc::new(Mutex::new(VecDeque::new()));
    let own = waiting.clone();
    let is_busy = Cell::new(false);
    let number = keep(Rc::new(move || {
        if is_busy.replace(true) {
            return;
        }
        loop {
            let mut waiting = own.lock().unwrap_or_else(PoisonError::into_inner);
            let next = waiting.pop_front();
            drop(waiting);
            let Some(next) = next else { break };
            run(next);
        }
        is_busy.set(false);
    }));
    Mouth {
        waiting,
        window: window().0 as isize,
        number,
    }
}

/// Does it when the current message is through.
pub fn soon(then: impl FnOnce() + 'static) {
    away(|| (), |()| then());
}

/// Does `work` on a thread of its own, and hands the result to `then` on this one.
pub fn away<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    then: impl FnOnce(T) + 'static,
) {
    let then = Cell::new(Some(then));
    let number = Rc::new(Cell::new(0));
    let own = number.clone();
    let mouth = hear(move |result| {
        forget(own.get());
        if let Some(then) = then.take() {
            then(result);
        }
    });
    number.set(mouth.number);
    std::thread::spawn(move || mouth.say(work()));
}

#[cfg(test)]
mod tests {
    use ::windows::Win32::UI::WindowsAndMessaging::PostQuitMessage;

    use super::*;
    use crate::windows::window::Window;

    #[test]
    fn work_and_timers_come_back_to_this_thread() {
        let seen: Rc<RefCell<Vec<&str>>> = Rc::default();
        let note = |what: &'static str| {
            let seen = seen.clone();
            move || seen.borrow_mut().push(what)
        };
        drop(Timer::new(Duration::ZERO, note("dropped")));
        let once = Timer::new(Duration::from_millis(1), note("once"));
        let (count, again) = (Cell::new(0), note("again"));
        every(Duration::from_millis(20), move || {
            again();
            count.set(count.get() + 1);
            count.get() < 2
        });
        let end = Timer::new(Duration::from_millis(500), || {
            // SAFETY: it only takes a number.
            unsafe { PostQuitMessage(0) };
        });
        let here = std::thread::current().id();
        let done = note("away");
        away(
            || std::thread::current().id(),
            move |there| {
                assert_ne!(there, here);
                done();
            },
        );
        Window::run_all();
        drop((once, end));
        let mut seen = seen.take();
        seen.sort_unstable();
        assert_eq!(seen, ["again", "again", "away", "once"]);
        assert!(RUNS.with_borrow(HashMap::is_empty));
    }
}
