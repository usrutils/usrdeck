// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Keyboard shortcuts.

use gpui::{App, KeyBinding, actions};

actions!(
    usrdeck,
    [
        Undo,
        Redo,
        Copy,
        Cut,
        Paste,
        Duplicate,
        Delete,
        SelectAll,
        SelectNone,
        GoLeft,
        GoRight,
        GoUp,
        GoDown,
        ExtendLeft,
        ExtendRight,
        ExtendUp,
        ExtendDown,
        MoveLeft,
        MoveRight,
        MoveUp,
        MoveDown,
        Narrower,
        Wider,
        EditItem,
        OpenItemMenu,
        FindAction,
        QuickSearch,
        NewPage,
        NextPage,
        PreviousPage,
        RenamePage,
        ToggleSettings,
        CloseWindow,
        SaveCode,
    ]
);

/// What the settings page lists.
pub const HELP: &[(&str, &str)] = &[
    ("Search actions, pages and profiles", "Ctrl+K"),
    ("Find an action for the selected place", "Ctrl+F or Enter"),
    ("Undo, redo", "Ctrl+Z, Ctrl+Shift+Z"),
    ("Copy, cut, paste", "Ctrl+C, Ctrl+X, Ctrl+V"),
    ("Duplicate", "Ctrl+D"),
    ("Delete", "Delete"),
    ("Select more", "Shift+arrows, Ctrl+click"),
    ("Move what is selected", "Alt+arrows"),
    ("Change the width of a widget", "Alt+Shift+left, right"),
    ("Copy instead of move", "Ctrl while dragging"),
    ("Place without snapping", "Shift while dragging"),
    ("Next, previous page", "Ctrl+Tab, Ctrl+Shift+Tab"),
    ("New page", "Ctrl+T"),
    ("Rename the page", "F2"),
    ("Settings", "Ctrl+,"),
];

pub fn bind(cx: &mut App) {
    let everywhere = Some("Editor");
    let deck = Some("Deck");
    let code = Some("CodeWindow");
    cx.bind_keys([
        KeyBinding::new("ctrl-z", Undo, everywhere),
        KeyBinding::new("ctrl-shift-z", Redo, everywhere),
        KeyBinding::new("ctrl-y", Redo, everywhere),
        KeyBinding::new("ctrl-f", FindAction, everywhere),
        KeyBinding::new("ctrl-k", QuickSearch, everywhere),
        KeyBinding::new("ctrl-t", NewPage, everywhere),
        KeyBinding::new("ctrl-tab", NextPage, everywhere),
        KeyBinding::new("ctrl-shift-tab", PreviousPage, everywhere),
        KeyBinding::new("ctrl-pagedown", NextPage, everywhere),
        KeyBinding::new("ctrl-pageup", PreviousPage, everywhere),
        KeyBinding::new("f2", RenamePage, everywhere),
        KeyBinding::new("ctrl-,", ToggleSettings, everywhere),
        KeyBinding::new("ctrl-w", CloseWindow, everywhere),
        KeyBinding::new("ctrl-q", CloseWindow, everywhere),
        KeyBinding::new("escape", SelectNone, everywhere),
        KeyBinding::new("ctrl-s", SaveCode, code),
        KeyBinding::new("ctrl-f", FindAction, code),
        KeyBinding::new("ctrl-tab", NextPage, code),
        KeyBinding::new("ctrl-shift-tab", PreviousPage, code),
        KeyBinding::new("ctrl-w", CloseWindow, code),
        KeyBinding::new("ctrl-q", CloseWindow, code),
        KeyBinding::new("ctrl-c", Copy, deck),
        KeyBinding::new("ctrl-x", Cut, deck),
        KeyBinding::new("ctrl-v", Paste, deck),
        KeyBinding::new("ctrl-d", Duplicate, deck),
        KeyBinding::new("delete", Delete, deck),
        KeyBinding::new("backspace", Delete, deck),
        KeyBinding::new("ctrl-a", SelectAll, deck),
        KeyBinding::new("left", GoLeft, deck),
        KeyBinding::new("right", GoRight, deck),
        KeyBinding::new("up", GoUp, deck),
        KeyBinding::new("down", GoDown, deck),
        KeyBinding::new("shift-left", ExtendLeft, deck),
        KeyBinding::new("shift-right", ExtendRight, deck),
        KeyBinding::new("shift-up", ExtendUp, deck),
        KeyBinding::new("shift-down", ExtendDown, deck),
        KeyBinding::new("alt-left", MoveLeft, deck),
        KeyBinding::new("alt-right", MoveRight, deck),
        KeyBinding::new("alt-up", MoveUp, deck),
        KeyBinding::new("alt-down", MoveDown, deck),
        KeyBinding::new("alt-shift-left", Narrower, deck),
        KeyBinding::new("alt-shift-right", Wider, deck),
        KeyBinding::new("enter", EditItem, deck),
        KeyBinding::new("shift-f10", OpenItemMenu, deck),
        KeyBinding::new("menu", OpenItemMenu, deck),
    ]);
    // Later ones win, so a field and an open menu keep their own keys.
    cx.bind_keys(crate::input::keys());
    cx.bind_keys(crate::code::keys());
    cx.bind_keys(crate::menu::keys());
}
