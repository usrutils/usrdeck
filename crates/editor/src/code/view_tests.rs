// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use gpui::{Modifiers, TestAppContext, VisualTestContext};

use super::*;

fn open<'a>(
    code: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<CodeField>, &'a mut VisualTestContext) {
    cx.update(|cx| crate::keymap::apply(&Default::default(), cx));
    let code = code.to_string();
    let (field, cx) = cx.add_window_view(|_, cx| CodeField::new(&code, Language::Js, cx));
    cx.update(|window, cx| {
        let focus = field.focus_handle(cx);
        window.focus(&focus, cx);
    });
    cx.simulate_resize(size(px(500.), px(300.)));
    cx.run_until_parked();
    (field, cx)
}

fn text(field: &Entity<CodeField>, cx: &VisualTestContext) -> String {
    field.read_with(cx, |field, _| field.text().to_string())
}

#[gpui::test]
fn types_indents_and_undoes(cx: &mut TestAppContext) {
    let (field, cx) = open("", cx);
    cx.simulate_input("if (a) {");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("b()");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("}");
    assert_eq!(text(&field, cx), "if (a) {\n  b()\n}");
    cx.simulate_keystrokes("ctrl-a tab");
    assert_eq!(text(&field, cx), "  if (a) {\n    b()\n  }");
    cx.simulate_keystrokes("shift-tab ctrl-z ctrl-z");
    assert_eq!(text(&field, cx), "if (a) {\n  b()\n}");
    cx.simulate_keystrokes("ctrl-shift-z ctrl-end shift-up ctrl-c delete ctrl-v");
    assert_eq!(text(&field, cx), "  if (a) {\n    b()\n  }");
}

#[gpui::test]
fn the_cursor_keeps_its_column(cx: &mut TestAppContext) {
    let (field, cx) = open("long line\nab\nlong line", cx);
    cx.simulate_keystrokes("end down down x");
    assert_eq!(text(&field, cx), "long line\nab\nlong linex");
}

#[gpui::test]
fn the_mouse_selects(cx: &mut TestAppContext) {
    let (field, cx) = open("one two\nthree", cx);
    let place = |row: f32, letter: f32, cx: &mut VisualTestContext| {
        field.read_with(cx, |field, _| {
            let x = field.bounds.left() + field.gutter() + field.letter * (letter + 0.1);
            point(x, field.bounds.top() + ROW * (row + 0.5))
        })
    };
    let (from, to) = (place(0., 4., cx), place(1., 2., cx));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::default());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    let selected = field.read_with(cx, |field, _| field.selected_text().to_string());
    assert_eq!(selected, "two\nth");
}

#[gpui::test]
fn finds_and_goes_around(cx: &mut TestAppContext) {
    let (field, cx) = open("a B b\nb", cx);
    let found = |cx: &mut VisualTestContext| field.read_with(cx, |field, _| field.found());
    field.update(cx, |field, cx| field.find("b", cx));
    assert_eq!(found(cx), (Some(0), 3));
    field.update(cx, |field, cx| field.find_next(false, cx));
    assert_eq!(found(cx), (Some(2), 3));
    field.update(cx, |field, cx| field.find_next(true, cx));
    assert_eq!(found(cx), (Some(0), 3));
}

#[gpui::test]
fn large_files_scroll_to_the_cursor(cx: &mut TestAppContext) {
    let code = "const a = 1; // something\n".repeat(20_000);
    let (field, cx) = open("", cx);
    cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
    let start = std::time::Instant::now();
    cx.simulate_keystrokes("ctrl-v x");
    assert_eq!(text(&field, cx).len(), code.len() + 1);
    // Also without optimization. It is a hundred times faster in a release.
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
    let offset = field.read_with(cx, |field, _| field.scroll.offset().y);
    assert!(offset < -ROW * 19_000., "{offset:?}");
    cx.simulate_keystrokes("ctrl-home");
    let offset = field.read_with(cx, |field, _| field.scroll.offset().y);
    assert_eq!(offset, px(0.));
}

#[gpui::test]
fn nothing_types_into_a_file_of_another_editor(cx: &mut TestAppContext) {
    let (field, cx) = open("a", cx);
    field.update(cx, |field, cx| field.set_read_only(true, cx));
    cx.simulate_input("b");
    cx.simulate_keystrokes("delete enter ctrl-x tab");
    assert_eq!(text(&field, cx), "a");
}
