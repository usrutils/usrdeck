// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! With WebView2, which is a part of Windows 11.

mod engine;
mod fetch;
mod files;
mod main_thread;
mod memory;
mod offscreen;
mod page;
mod view;
mod window;

use std::cell::RefCell;
use std::io::BufRead;
use std::process::ExitCode;
use std::rc::Rc;
use std::thread;
use std::time::Duration;

use ::windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use ::windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    MB_ICONWARNING, MB_OK, MessageBoxW, PostQuitMessage,
};
use ::windows::core::HSTRING;
use serde_json::{Map, Value};

pub use self::main_thread::{every, leave};
pub use self::offscreen::Offscreen;
pub use self::view::{Room, Shared, View};
use self::window::Window;
use crate::widget::Widgets;
use crate::{PageStart, Start};

const MISSING: &str = "This needs the WebView2 Runtime from Microsoft, which is a part of Windows 11. \
    It is missing on this computer. You get it from Microsoft: \
    https://developer.microsoft.com/microsoft-edge/webview2/";
/// Between two looks for pages that nobody needs.
const CLEAN: Duration = Duration::from_secs(30);

/// `input` has the lines after the first one.
pub fn run(start: Start, input: impl BufRead + Send + 'static) -> ExitCode {
    // SAFETY: nothing else runs in this process yet. COM stays until the end of the process.
    let result = unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()
    };
    if let Err(error) = result {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    if !engine::is_installed() {
        eprintln!("{MISSING}");
        // Somebody waits for this window. For all others, usrdeckd says it.
        if let Start::Settings(start) = &start {
            let (text, title) = (HSTRING::from(MISSING), HSTRING::from(&start.title));
            // SAFETY: both texts live longer than the call.
            unsafe { MessageBoxW(None, &text, &title, MB_OK | MB_ICONWARNING) };
        }
        return ExitCode::FAILURE;
    }
    let code = run_until_the_end(start, input);
    // Closing a window calls into our lists again, which are gone when the thread ends.
    main_thread::clear();
    page::clear();
    engine::clear();
    code
}

fn run_until_the_end(start: Start, input: impl BufRead + Send + 'static) -> ExitCode {
    let storage = usrdeck_core::paths::state().join("web");
    match start {
        Start::Widget(start) => run_widgets(Widgets::folder(start, storage), input),
        Start::Custom(start) => run_widgets(Widgets::code(start, storage), input),
        Start::Plugin(start) => return run_plugin(&start, input),
        Start::Settings(start) => return run_settings(&start, input),
    }
    ExitCode::SUCCESS
}

/// Hands the lines to `then` on this thread, and ends with the last one.
fn follow(input: impl BufRead + Send + 'static, then: impl Fn(&str) + 'static) {
    let mouth = main_thread::hear(move |line: Option<String>| match line {
        Some(line) => then(&line),
        // SAFETY: it only takes a number.
        None => unsafe { PostQuitMessage(0) },
    });
    thread::spawn(move || {
        for line in input.lines() {
            let Ok(line) = line else { break };
            mouth.say(Some(line));
        }
        mouth.say(None);
    });
}

fn run_widgets(widgets: Widgets, input: impl BufRead + Send + 'static) {
    let widgets = Rc::new(RefCell::new(widgets));
    let old = widgets.clone();
    every(CLEAN, move || {
        if let Ok(mut widgets) = old.try_borrow_mut() {
            widgets.close_old();
        }
        true
    });
    follow(input, move |line| match serde_json::from_str(line) {
        Ok(message) => widgets.borrow_mut().tell(message),
        Err(error) => eprintln!("not a message: {error}"),
    });
    Window::run_all();
}

fn run_plugin(start: &PageStart, input: impl BufRead + Send + 'static) -> ExitCode {
    let window = match page::open_plugin(start) {
        Ok(window) => window,
        Err(error) => {
            eprintln!("the page does not open: {error}");
            return ExitCode::FAILURE;
        }
    };
    follow(input, |_| {});
    Window::run_all();
    drop(window);
    ExitCode::SUCCESS
}

fn run_settings(start: &PageStart, input: impl BufRead + Send + 'static) -> ExitCode {
    let window = match page::open(start) {
        Ok(window) => window,
        Err(error) => {
            eprintln!("the window does not open: {error}");
            return ExitCode::FAILURE;
        }
    };
    let remote = window.remote();
    thread::spawn(move || {
        // The only thing to say is that the window should come to the front.
        for line in input.lines() {
            if line.is_err() {
                break;
            }
            remote.present();
        }
        remote.close();
    });
    Window::run_all();
    ExitCode::SUCCESS
}

/// `usrdeck.fetch`: `then` gets the answer to one request of a page.
pub fn answer(
    message: Map<String, Value>,
    servers: Vec<String>,
    then: impl FnOnce(Result<Value, String>) + 'static,
) {
    main_thread::away(move || fetch::answer(&message, &servers), then);
}
