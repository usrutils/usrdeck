// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Clicks and keys on the page with shortcuts, in the real window.

use gpui::TestAppContext;

use super::*;
use crate::editor::tests::{Test, open as open_editor};

fn open(cx: &mut TestAppContext) -> Test<'_> {
    let mut test = open_editor(cx);
    // Tall enough to show every row.
    test.cx.simulate_resize(gpui::size(px(1180.), px(3200.)));
    show(&mut test);
    test
}

fn show(test: &mut Test<'_>) {
    test.keys("ctrl-,");
    test.click("settings Shortcuts");
}

fn press(test: &mut Test<'_>, keys: &str) {
    test.keys(keys);
    test.cx.executor().advance_clock(SEQUENCE);
    test.cx.run_until_parked();
}

fn keys(test: &mut Test<'_>, id: &str) -> Vec<String> {
    let page = test.shortcuts();
    page.read_with(test.cx, |page, _| {
        keymap::keys_of(&page.keymap, keymap::command(id).unwrap())
    })
}

fn shown(test: &mut Test<'_>) -> Vec<&'static str> {
    let page = test.shortcuts();
    page.read_with(test.cx, |page, _| {
        let shown = COMMANDS.iter().filter(|command| page.is_shown(command));
        shown.map(|command| command.id).collect()
    })
}

fn pages(test: &mut Test<'_>) -> usize {
    test.pages()
}

#[gpui::test]
fn new_keys_work_at_once_and_are_saved(cx: &mut TestAppContext) {
    let mut test = open(cx);
    let before = pages(&mut test);
    test.click("add new-page");
    assert!(test.is_drawn("recording"));
    // It would close the settings, but now it belongs to another command.
    press(&mut test, "ctrl-,");
    assert!(test.is_drawn("conflict"));
    press(&mut test, "escape");
    assert!(!test.is_drawn("recording cap") && test.is_drawn("search"));
    test.click("add new-page");
    press(&mut test, "ctrl-shift-n");
    assert_eq!(keys(&mut test, "new-page"), ["ctrl-t", "ctrl-shift-n"]);
    assert_eq!(pages(&mut test), before);
    assert!(test.is_drawn("changed new-page"));
    assert_eq!(
        test.saved_settings().keys,
        toml_edit::de::from_str("new-page = [\"ctrl-t\", \"ctrl-shift-n\"]").unwrap()
    );
    press(&mut test, "ctrl-shift-n");
    assert_eq!(pages(&mut test), before + 1);

    // A sequence instead of the first one.
    show(&mut test);
    test.click("key new-page 0");
    press(&mut test, "g n");
    press(&mut test, "ctrl-t");
    assert_eq!(pages(&mut test), before + 1);
    press(&mut test, "g n");
    assert_eq!(pages(&mut test), before + 2);

    show(&mut test);
    test.click("reset new-page");
    assert!(!test.is_drawn("changed new-page"));
    assert!(test.saved_settings().keys.is_empty());
    press(&mut test, "ctrl-t");
    assert_eq!(pages(&mut test), before + 3);
}

#[gpui::test]
fn letters_are_text_in_a_field(cx: &mut TestAppContext) {
    let mut test = open(cx);
    let before = pages(&mut test);
    test.click("add new-page");
    press(&mut test, "p");
    test.click("search");
    test.keys("p a g");
    assert_eq!(pages(&mut test), before);
    let found = [
        "search",
        "new-page",
        "next-page",
        "previous-page",
        "rename-page",
        "code-next",
        "code-previous",
    ];
    assert_eq!(shown(&mut test), found);
    test.keys("escape");
    assert_eq!(shown(&mut test).len(), COMMANDS.len());
    test.click("settings Shortcuts");
    test.keys("p");
    assert_eq!(pages(&mut test), before + 1);
}

#[gpui::test]
fn conflicts_ask_first(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.click("add undo");
    press(&mut test, "ctrl-d");
    assert!(test.is_drawn("conflict"));
    test.click("Cancel");
    assert_eq!(keys(&mut test, "undo"), ["ctrl-z"]);
    test.click("add undo");
    press(&mut test, "ctrl-d");
    test.click("Use here");
    assert_eq!(keys(&mut test, "undo"), ["ctrl-z", "ctrl-d"]);
    assert!(keys(&mut test, "duplicate").is_empty());

    // Another window, so it is no conflict.
    test.click("add redo");
    press(&mut test, "ctrl-s");
    assert!(!test.is_drawn("conflict"));
    assert_eq!(keys(&mut test, "redo").len(), 3);
    test.click("Reset all");
    assert!(test.saved_settings().keys.is_empty());
}

#[gpui::test]
fn removes_and_uses_special_keys(cx: &mut TestAppContext) {
    let mut test = open(cx);
    // It is only there while the mouse is over the key.
    let at = test.at("key redo 1");
    test.cx
        .simulate_mouse_move(at, None, gpui::Modifiers::default());
    test.click("remove redo 1");
    assert_eq!(keys(&mut test, "redo"), ["ctrl-shift-z"]);
    test.click("key redo 0");
    press(&mut test, "backspace");
    assert!(keys(&mut test, "redo").is_empty());
    test.click("add redo");
    test.click("Use Esc");
    test.click("Use here");
    assert_eq!(keys(&mut test, "redo"), ["escape"]);
    assert!(keys(&mut test, "select-none").is_empty());
    // Recording ends with a click beside it, also on another page.
    test.click("add redo");
    test.click("settings About");
    press(&mut test, "ctrl-shift-k");
    assert_eq!(keys(&mut test, "redo"), ["escape"]);
}

#[gpui::test]
fn finds_by_keys(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.click("search");
    test.cx.simulate_input("ctrl+d");
    assert_eq!(shown(&mut test), ["duplicate"]);
    test.click("Find by keys");
    assert_eq!(shown(&mut test).len(), COMMANDS.len());
    test.keys("ctrl-f");
    assert_eq!(shown(&mut test), ["find-action", "code-find"]);
    test.keys("f9");
    assert!(test.is_drawn("nothing found"));
    test.click("Find by keys");
    assert_eq!(shown(&mut test).len(), COMMANDS.len());
}

#[gpui::test]
fn a_file_with_mistakes(cx: &mut TestAppContext) {
    let mut test = open(cx);
    let page = test.shortcuts();
    page.update(test.cx, |page, cx| {
        let text = "undo = [\"entr\"]\nredo = 3\nfly = [\"f1\"]";
        page.keymap = toml_edit::de::from_str(text).unwrap();
        cx.notify();
    });
    test.cx.run_until_parked();
    assert!(test.is_drawn("problem undo") && test.is_drawn("problem redo"));
    assert!(test.is_drawn("unknown commands"));
    assert_eq!(keys(&mut test, "undo"), ["ctrl-z"]);
    test.click("reset undo");
    assert!(!test.is_drawn("problem undo"));
    test.click("Reset all");
    let left: Vec<_> = test.saved_settings().keys.into_keys().collect();
    assert_eq!(left, ["fly"]);
}
