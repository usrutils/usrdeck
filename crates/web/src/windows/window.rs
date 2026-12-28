// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Plain windows, each with one page that fills it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Once;

use ::windows::Win32::Foundation::{HMODULE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use ::windows::Win32::Graphics::Gdi::{
    COLOR_WINDOW, GetMonitorInfoW, HBRUSH, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use ::windows::Win32::System::LibraryLoader::GetModuleHandleW;
use ::windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use ::windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect,
    GetMessageW, GetSystemMetrics, GetWindowRect, HICON, IDC_ARROW, IMAGE_ICON, IsIconic,
    LR_SHARED, LoadCursorW, LoadImageW, MSG, PostMessageW, PostQuitMessage, RegisterClassExW,
    SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, SW_RESTORE, SW_SHOWNOACTIVATE, SW_SHOWNORMAL,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SYSTEM_METRICS_INDEX, SetForegroundWindow,
    SetWindowPos, ShowWindow, TranslateMessage, WINDOW_EX_STYLE, WM_APP, WM_CLOSE, WM_DESTROY,
    WM_DPICHANGED, WM_MOVE, WM_SETFOCUS, WM_SIZE, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_OVERLAPPEDWINDOW, WS_POPUP,
};
use ::windows::core::{HSTRING, PCWSTR, Result, w};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC, ICoreWebView2Controller,
};

const CLASS: PCWSTR = w!("usrdeck-web");
const PRESENT: u32 = WM_APP + 1;

thread_local! {
    /// The pages of the open windows. All windows belong to the first thread.
    static PAGES: RefCell<HashMap<isize, ICoreWebView2Controller>> = RefCell::default();
    static MAIN: Cell<Option<isize>> = const { Cell::new(None) };
}

#[derive(Clone, Copy)]
pub struct Window(pub HWND);

/// A window that nobody sees or reaches, for a page that is only drawn into pictures. It goes when
/// it is dropped.
pub struct Hidden(pub HWND);

/// To the left of all screens. Windows itself puts closed windows there.
const OUTSIDE: i32 = -32000;

impl Hidden {
    pub fn open() -> Result<Self> {
        register();
        // SAFETY: the class is there, and the other values are our own.
        unsafe {
            let window = CreateWindowExW(
                // Not in the taskbar, and it never takes the keyboard from anybody.
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                CLASS,
                w!(""),
                WS_POPUP,
                OUTSIDE,
                OUTSIDE,
                1,
                1,
                None,
                None,
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?;
            // The engine draws nothing for a window that is not open.
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            Ok(Self(window))
        }
    }

    pub fn resize(&self, width: u32, height: u32) {
        let how = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
        let (width, height) = (width as i32, height as i32);
        // SAFETY: the window is ours.
        if let Err(error) = unsafe { SetWindowPos(self.0, None, 0, 0, width, height, how) } {
            eprintln!("a page keeps its size: {error}");
        }
    }

    pub fn inside(&self) -> RECT {
        Window(self.0).inside()
    }
}

impl Drop for Hidden {
    fn drop(&mut self) {
        // SAFETY: the window belongs to this thread.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// Speaks to a window from another thread.
pub struct Remote(isize);

impl Remote {
    fn post(&self, message: u32) {
        let window = HWND(self.0 as *mut _);
        // SAFETY: only a number goes in. A window that is gone is an error here.
        let _ = unsafe { PostMessageW(Some(window), message, WPARAM(0), LPARAM(0)) };
    }

    pub fn present(&self) {
        self.post(PRESENT);
    }

    pub fn close(&self) {
        self.post(WM_CLOSE);
    }
}

impl Window {
    /// `size` is the one of the page, in pixels of a usual screen. With `is_main`, everything ends
    /// when this window is closed.
    pub fn open(title: &str, (width, height): (i32, i32), is_main: bool) -> Result<Self> {
        register();
        let title = HSTRING::from(title);
        // SAFETY: the texts live longer than the call, and the class is there. All other calls
        // get the new window or values of our own.
        unsafe {
            let window = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                CLASS,
                &title,
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                width,
                height,
                None,
                None,
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?;
            // Only the window knows how dense its screen is.
            let dots = GetDpiForWindow(window);
            let scale = |size: i32| size * dots as i32 / 96;
            let mut area = RECT {
                right: scale(width),
                bottom: scale(height),
                ..RECT::default()
            };
            let style = WS_OVERLAPPEDWINDOW;
            AdjustWindowRectExForDpi(&mut area, style, false, WINDOW_EX_STYLE::default(), dots)?;
            let mut place = RECT::default();
            GetWindowRect(window, &mut place)?;
            let size = (area.right - area.left, area.bottom - area.top);
            let (x, y, width, height) = inside(room_at(window), (place.left, place.top), size);
            let how = SWP_NOZORDER | SWP_NOACTIVATE;
            SetWindowPos(window, None, x, y, width, height, how)?;
            if is_main {
                MAIN.set(Some(window.0 as isize));
            }
            let _ = ShowWindow(window, SW_SHOWNORMAL);
            let _ = SetForegroundWindow(window);
            Ok(Self(window))
        }
    }

    pub fn remote(self) -> Remote {
        Remote(self.0.0 as isize)
    }

    /// The page fills the window from now on.
    pub fn fill(self, page: ICoreWebView2Controller) -> Result<()> {
        // SAFETY: the page belongs to this thread.
        unsafe {
            page.SetBounds(self.inside())?;
            page.SetIsVisible(true)?;
            let _ = page.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        }
        PAGES.with_borrow_mut(|pages| pages.insert(self.0.0 as isize, page));
        Ok(())
    }

    fn inside(self) -> RECT {
        let mut area = RECT::default();
        // SAFETY: the area lives longer than the call.
        let _ = unsafe { GetClientRect(self.0, &mut area) };
        area
    }

    pub fn close(self) {
        self.remote().close();
    }

    /// Until the main window is closed, or something else posts the end.
    pub fn run_all() {
        let mut message = MSG::default();
        // SAFETY: the message lives longer than the calls.
        unsafe {
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}

/// The screen of a window without the taskbar.
fn room_at(window: HWND) -> RECT {
    let mut screen = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..MONITORINFO::default()
    };
    // SAFETY: the window is ours, and the size says how much may be written.
    let is_known = unsafe {
        GetMonitorInfoW(
            MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST),
            &mut screen,
        )
    };
    if !is_known.as_bool() {
        eprintln!("the size of the screen is not known");
    }
    screen.rcWork
}

/// Moves a window so that all of it is there, and makes it smaller only if it has to be: the place
/// and the size.
fn inside(room: RECT, (x, y): (i32, i32), (width, height): (i32, i32)) -> (i32, i32, i32, i32) {
    let fit = |start: i32, end: i32, at: i32, size: i32| {
        if end <= start {
            return (at, size);
        }
        let size = size.min(end - start);
        (at.clamp(start, end - size), size)
    };
    let (x, width) = fit(room.left, room.right, x, width);
    let (y, height) = fit(room.top, room.bottom, y, height);
    (x, y, width, height)
}

/// Icon 1 of the program, in the size that the taskbar or the title bar wants.
///
/// SAFETY: the module has to be this program.
unsafe fn icon(
    module: HMODULE,
    width: SYSTEM_METRICS_INDEX,
    height: SYSTEM_METRICS_INDEX,
) -> HICON {
    // SAFETY: the number stands for a name. A program without icons gives an error.
    let icon = unsafe {
        LoadImageW(
            Some(module.into()),
            PCWSTR(1 as _),
            IMAGE_ICON,
            GetSystemMetrics(width),
            GetSystemMetrics(height),
            LR_SHARED,
        )
    };
    icon.map(|icon| HICON(icon.0)).unwrap_or_default()
}

fn register() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // SAFETY: the class name is a constant, and the function below fits.
        unsafe {
            let module = GetModuleHandleW(None).unwrap_or_default();
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(handle),
                hInstance: module.into(),
                hIcon: icon(module, SM_CXICON, SM_CYICON),
                hIconSm: icon(module, SM_CXSMICON, SM_CYSMICON),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                // Windows wants the number of the color plus one.
                hbrBackground: HBRUSH((COLOR_WINDOW.0 + 1) as usize as *mut _),
                lpszClassName: CLASS,
                ..WNDCLASSEXW::default()
            };
            RegisterClassExW(&class);
        }
    });
}

/// Without keeping the list open: the page may cause the next message at once. A window can also go
/// when the lists are gone already, and a panic in its function would end the process.
fn page(window: HWND) -> Option<ICoreWebView2Controller> {
    let page = PAGES.try_with(|pages| pages.try_borrow().ok()?.get(&(window.0 as isize)).cloned());
    page.ok().flatten()
}

/// SAFETY: Windows calls it for our windows, on their thread.
unsafe extern "system" fn handle(
    window: HWND,
    message: u32,
    word: WPARAM,
    long: LPARAM,
) -> LRESULT {
    // SAFETY: the window is ours. What `long` points to is written in the documentation of
    // WM_DPICHANGED.
    unsafe {
        match message {
            WM_SIZE => {
                if let Some(page) = page(window) {
                    let _ = page.SetBounds(Window(window).inside());
                }
            }
            WM_MOVE => {
                if let Some(page) = page(window) {
                    let _ = page.NotifyParentWindowPositionChanged();
                }
            }
            WM_SETFOCUS => {
                if let Some(page) = page(window) {
                    let _ = page.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
                }
            }
            WM_DPICHANGED => {
                let area = *(long.0 as *const RECT);
                let _ = SetWindowPos(
                    window,
                    None,
                    area.left,
                    area.top,
                    area.right - area.left,
                    area.bottom - area.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            PRESENT => {
                if IsIconic(window).as_bool() {
                    let _ = ShowWindow(window, SW_RESTORE);
                }
                let _ = SetForegroundWindow(window);
            }
            WM_CLOSE => {
                let _ = DestroyWindow(window);
            }
            WM_DESTROY => {
                let own = PAGES
                    .try_with(|pages| pages.try_borrow_mut().ok()?.remove(&(window.0 as isize)));
                if let Ok(Some(page)) = own {
                    let _ = page.Close();
                }
                if MAIN.try_with(Cell::get) == Ok(Some(window.0 as isize)) {
                    PostQuitMessage(0);
                }
            }
            _ => return DefWindowProcW(window, message, word, long),
        }
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_stays_on_its_screen() {
        // The second screen is to the left of the first one, and the taskbar is at the top.
        let room = RECT {
            left: -1280,
            top: 40,
            right: 0,
            bottom: 800,
        };
        assert_eq!(inside(room, (-900, 100), (500, 600)), (-900, 100, 500, 600));
        assert_eq!(inside(room, (-900, 300), (500, 650)), (-900, 150, 500, 650));
        assert_eq!(
            inside(room, (-1300, 0), (2000, 900)),
            (-1280, 40, 1280, 760)
        );
        assert_eq!(inside(RECT::default(), (5, 6), (7, 8)), (5, 6, 7, 8));
    }
}
