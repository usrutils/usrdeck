// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! With WebView2, which is a part of Windows 11.

mod files;
mod page;
mod window;

use std::io::BufRead;
use std::process::ExitCode;
use std::thread;

use ::windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use ::windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use ::windows::Win32::UI::WindowsAndMessaging::{MB_ICONWARNING, MB_OK, MessageBoxW};
use ::windows::core::HSTRING;

use crate::Start;
use window::Window;

const MISSING: &str = "This window needs the WebView2 Runtime from Microsoft, which is a part of \
    Windows 11. It is missing on this computer. You get it from Microsoft: \
    https://developer.microsoft.com/microsoft-edge/webview2/";

/// `input` has the lines after the first one.
pub fn run(start: Start, input: impl BufRead + Send + 'static) -> ExitCode {
    let Start::Settings(start) = start;
    // SAFETY: nothing else runs in this process yet. COM stays until the end of the process.
    let result = unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()
    };
    if let Err(error) = result {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    if !page::is_installed() {
        eprintln!("{MISSING}");
        let (text, title) = (HSTRING::from(MISSING), HSTRING::from(&start.title));
        // SAFETY: both texts live longer than the call.
        unsafe { MessageBoxW(None, &text, &title, MB_OK | MB_ICONWARNING) };
        return ExitCode::FAILURE;
    }
    let window = match page::open(&start) {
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
