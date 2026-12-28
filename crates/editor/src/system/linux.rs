// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The window draws its own frame, and the compositor decides who comes to the front.

use gpui::{
    App, Decorations, Div, MouseButton, MouseDownEvent, OperatingSystem, Stateful, Window,
    WindowControlArea, prelude::*,
};

use crate::widgets::press_stays;

pub const OS: OperatingSystem = OperatingSystem::Linux;
/// The key between Ctrl and Alt.
pub const SUPER: &str = "Super";
/// About the theme "System".
pub const THEME_OF_SYSTEM: &str = "System follows your desktop";
pub const START: &str = "Start with the session";

/// What the program writes is seen anyway.
pub fn show_text_in_terminal() {}

/// The compositor gives it to a program that the user just used. It allows one window to come to
/// the front. gpui takes it out of the environment, so ask before the first window.
pub fn permit() -> String {
    std::env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default()
}

pub fn raise(permit: Option<&str>, window: &Window) {
    if let Some(permit) = permit {
        gpui_platform_linux::raise_with(permit.into());
    }
    window.activate_window();
}

/// Some desktops insist on their own title bar.
pub fn draws_window_buttons(window: &Window) -> bool {
    matches!(window.window_decorations(), Decorations::Client { .. })
}

/// `held`: the press that a movement of the mouse makes a move of the window.
pub fn title_bar(
    bar: Stateful<Div>,
    held: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    bar.on_mouse_down(MouseButton::Left, held)
        .on_click(|event, window, _| {
            if event.click_count() == 2 {
                window.zoom_window();
            }
        })
}

/// For a control in the title bar. A press on it must not move the window.
pub fn on_title_bar(control: Stateful<Div>) -> Stateful<Div> {
    press_stays(control)
}

/// For a group of them that can be scrolled.
pub fn group_on_title_bar(group: Stateful<Div>) -> Stateful<Div> {
    group
}

pub fn window_button(button: Stateful<Div>, area: WindowControlArea) -> Stateful<Div> {
    let button = press_stays(button.window_control_area(area));
    button.on_click(move |_, window, _| match area {
        WindowControlArea::Min => window.minimize_window(),
        WindowControlArea::Max => window.zoom_window(),
        WindowControlArea::Close => window.remove_window(),
        WindowControlArea::Drag => {}
    })
}

/// The compositor draws nothing that could be dark or light.
pub fn match_theme(_window: &Window, _is_dark: bool) {}

/// Whoever started it reads the terminal, or the log of the session.
pub fn show_problem(_text: &str) {}

/// The compositor decides which window comes to the front.
pub fn let_others_come_forward() {}
