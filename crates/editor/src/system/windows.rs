// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Windows moves, resizes and snaps the window by itself when it knows what is where in the title
//! bar. It also draws the shadow and the corners.

use std::cell::Cell;

use gpui::{
    App, Div, MouseDownEvent, OperatingSystem, Stateful, Window, WindowAppearance,
    WindowControlArea, prelude::*,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, MB_ICONERROR, MB_OK, MessageBoxW,
};
use windows::core::{BOOL, HSTRING, w};

use crate::widgets::press_stays;

pub const OS: OperatingSystem = OperatingSystem::Windows;
/// The key between Ctrl and Alt.
pub const SUPER: &str = "Win";
/// About the theme "System".
pub const THEME_OF_SYSTEM: &str = "System follows Windows";
pub const START: &str = "Start with Windows";

/// A program with windows has no console, not even when it is started in one.
pub fn show_text_in_terminal() {
    usrdeck_core::process::windows::use_console();
}

/// The user just started this program, so Windows lets it decide who comes to the front. The first
/// one must be allowed to before it is asked. Nothing has to be sent for that.
pub fn permit() -> String {
    // SAFETY: there are no pointers. If it fails, the button in the taskbar flashes instead.
    unsafe { AllowSetForegroundWindow(ASFW_ANY) }.ok();
    String::new()
}

pub fn raise(_permit: Option<&str>, window: &Window) {
    window.activate_window();
}

pub fn draws_window_buttons(_window: &Window) -> bool {
    true
}

/// Windows takes the press, also for a double click and for the menu of the window.
pub fn title_bar(
    bar: Stateful<Div>,
    _held: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    bar.window_control_area(WindowControlArea::Drag)
}

/// For a control in the title bar. What lies behind it does not count for Windows then.
pub fn on_title_bar(control: Stateful<Div>) -> Stateful<Div> {
    press_stays(control).occlude()
}

/// For a group of them that can be scrolled. The controls in it only need `press_stays`, or the
/// wheel would not reach the group.
pub fn group_on_title_bar(group: Stateful<Div>) -> Stateful<Div> {
    group.occlude()
}

/// Windows does what the button is for. On the one in the middle it also shows the layouts.
pub fn window_button(button: Stateful<Div>, area: WindowControlArea) -> Stateful<Div> {
    button.occlude().window_control_area(area)
}

/// Nobody would see it otherwise, since there is no terminal.
pub fn show_problem(text: &str) {
    // SAFETY: the texts live longer than the call, which waits until the box is closed.
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            w!("usrdeck"),
            MB_OK | MB_ICONERROR,
        )
    };
}

thread_local! {
    /// Window, theme and appearance of the system for which it was set last.
    static MATCHED: Cell<Option<(isize, bool, WindowAppearance)>> = const { Cell::new(None) };
}

/// The border that Windows 10 draws has the color of the theme of usrdeck, not of the system.
pub fn match_theme(window: &Window, is_dark: bool) {
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let id = handle.hwnd.get();
    // gpui sets it again when the system changes.
    let wanted = Some((id, is_dark, window.appearance()));
    if MATCHED.replace(wanted) == wanted {
        return;
    }
    let value = BOOL::from(is_dark);
    // SAFETY: the window lives as long as `window`, and the value is read before this returns.
    let result = unsafe {
        DwmSetWindowAttribute(
            HWND(id as *mut _),
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const value).cast(),
            size_of::<BOOL>() as u32,
        )
    };
    if let Err(error) = result {
        eprintln!("usrdeck: cannot set the color of the window border: {error}");
    }
}

/// Windows lets only the program in front do it. usrdeckd opens a window for this one now.
pub fn let_others_come_forward() {
    // SAFETY: it only takes a number.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}
