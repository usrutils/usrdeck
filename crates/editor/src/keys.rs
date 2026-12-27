// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Every command that has a shortcut. This one table feeds the bindings, the settings page, the
//! menus and the docs. The keys inside of text fields and menus are fixed and not here.

use gpui::{Action, actions};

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

/// Where a command works.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Everywhere in the main window.
    Main,
    /// While the deck has the focus.
    Deck,
    /// In the windows for code.
    Code,
    Both,
}

impl Place {
    pub fn context(self) -> &'static str {
        match self {
            Self::Main => "Editor",
            Self::Deck => "Deck",
            Self::Code => "CodeWindow",
            Self::Both => "(Editor || CodeWindow)",
        }
    }

    /// Whether the same key could mean two things.
    pub fn meets(self, other: Self) -> bool {
        self == Self::Both || other == Self::Both || (self == Self::Code) == (other == Self::Code)
    }
}

pub struct Command {
    /// Name in the settings file.
    pub id: &'static str,
    /// Name in the interface.
    pub name: &'static str,
    pub group: &'static str,
    pub place: Place,
    pub action: fn() -> Box<dyn Action>,
    pub keys: &'static [&'static str],
}

macro_rules! commands {
    ($($group:literal $place:ident {
        $($action:ident $id:literal $name:literal [$($key:literal),*]),+ $(,)?
    })+) => {
        pub const COMMANDS: &[Command] = &[$($(Command {
            id: $id,
            name: $name,
            group: $group,
            place: Place::$place,
            action: || Box::new($action),
            keys: &[$($key),*],
        }),+),+];
    };
}

commands! {
    "Find" Main {
        QuickSearch "search" "Search actions, pages and profiles" ["ctrl-k"],
        FindAction "find-action" "Find an action for the selected place" ["ctrl-f"],
    }
    "Pages" Main {
        NewPage "new-page" "New page" ["ctrl-t"],
        NextPage "next-page" "Next page" ["ctrl-tab", "ctrl-pagedown"],
        PreviousPage "previous-page" "Previous page" ["ctrl-shift-tab", "ctrl-pageup"],
        RenamePage "rename-page" "Rename the page" ["f2"],
    }
    "Edit" Main {
        Undo "undo" "Undo" ["ctrl-z"],
        Redo "redo" "Redo" ["ctrl-shift-z", "ctrl-y"],
    }
    "Edit" Deck {
        EditItem "edit-item" "Edit the selected item" ["enter"],
        OpenItemMenu "item-menu" "Open the menu of the item" ["shift-f10", "menu"],
        Copy "copy" "Copy" ["ctrl-c"],
        Cut "cut" "Cut" ["ctrl-x"],
        Paste "paste" "Paste" ["ctrl-v"],
        Duplicate "duplicate" "Duplicate" ["ctrl-d"],
        Delete "delete" "Delete" ["delete", "backspace"],
    }
    "Select" Deck {
        GoLeft "select-left" "Select left" ["left"],
        GoRight "select-right" "Select right" ["right"],
        GoUp "select-up" "Select up" ["up"],
        GoDown "select-down" "Select down" ["down"],
        ExtendLeft "extend-left" "Extend selection left" ["shift-left"],
        ExtendRight "extend-right" "Extend selection right" ["shift-right"],
        ExtendUp "extend-up" "Extend selection up" ["shift-up"],
        ExtendDown "extend-down" "Extend selection down" ["shift-down"],
        SelectAll "select-all" "Select all" ["ctrl-a"],
    }
    "Select" Main {
        SelectNone "select-none" "Select nothing, or go back" ["escape"],
    }
    "Move" Deck {
        MoveLeft "move-left" "Move left" ["alt-left"],
        MoveRight "move-right" "Move right" ["alt-right"],
        MoveUp "move-up" "Move up" ["alt-up"],
        MoveDown "move-down" "Move down" ["alt-down"],
        Narrower "narrower" "Make a widget narrower" ["alt-shift-left"],
        Wider "wider" "Make a widget wider" ["alt-shift-right"],
    }
    "Window" Main {
        ToggleSettings "settings" "Open or close the settings" ["ctrl-,"],
    }
    "Window" Both {
        CloseWindow "close-window" "Close the window" ["ctrl-w", "ctrl-q"],
    }
    "Window for code" Code {
        SaveCode "code-apply" "Apply the code" ["ctrl-s"],
        FindAction "code-find" "Find in the code" ["ctrl-f"],
        NextPage "code-next" "Next part" ["ctrl-tab", "ctrl-pagedown"],
        PreviousPage "code-previous" "Previous part" ["ctrl-shift-tab", "ctrl-pageup"],
    }
}

/// These have no button, so they are the same for everybody.
pub const MOUSE: &[(&str, &str)] = &[
    ("Select more", "Ctrl+click, Shift+click"),
    ("Copy instead of move", "Ctrl while dragging"),
    ("Place without snapping", "Shift while dragging"),
];
