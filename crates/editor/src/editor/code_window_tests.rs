// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The window for code beside the main one, with a fake daemon.

use gpui::{Modifiers, TestAppContext, VisualTestContext, WindowHandle};
use serde_json::{Value, json};
use usrdeck_core::grant::hash_item;

use super::*;
use crate::editor::tests::{Test, actions, field, item, open, profile};

/// Key 0 is a widget with code.
fn start(cx: &mut TestAppContext) -> (Test<'_>, Code) {
    let mut test = open(cx);
    let mut custom = actions().remove(0);
    custom.id = "builtin/custom".into();
    custom.name = "Custom".into();
    custom.fields = [("html", "HTML"), ("css", "CSS"), ("js", "JavaScript")]
        .map(|(key, label)| {
            let language = key.to_string();
            let mut code = field(
                key,
                json!(format!("{key} example")),
                FieldKind::Code { language },
            );
            code.label = label.into();
            code
        })
        .into();
    let mut all = actions();
    all.push(custom);
    test.tell(News::Actions(all));
    let mut with_code = profile();
    with_code.pages[0].keys.insert(0, item("a", "custom"));
    test.tell(News::Profile(Box::new(with_code)));
    test.cx.simulate_resize(size(px(1180.), px(1500.)));
    test.click("key 0");
    test.click("button Edit code…");
    let window = test
        .editor
        .read_with(test.cx, |this, _| this.own_code.windows["a"]);
    let code = Code {
        cx: VisualTestContext::from_window(window.into(), test.cx),
        window,
    };
    code.cx.simulate_resize(size(px(900.), px(1100.)));
    code.cx.run_until_parked();
    test.calls();
    (test, code)
}

struct Code {
    cx: VisualTestContext,
    window: WindowHandle<CodeWindow>,
}

impl Code {
    fn click(&mut self, name: &str) {
        let name: &'static str = Box::leak(name.to_string().into_boxed_str());
        let at = self
            .cx
            .debug_bounds(name)
            .unwrap_or_else(|| panic!("{name} is not drawn"));
        self.cx.simulate_click(at.center(), Modifiers::default());
        self.cx.run_until_parked();
    }

    fn is_drawn(&mut self, name: &'static str) -> bool {
        self.cx.debug_bounds(name).is_some()
    }

    fn texts(&mut self) -> Vec<String> {
        let texts = self.window.read_with(&self.cx, |this, cx| {
            let parts = this.parts.iter();
            parts
                .map(|part| part.field.read(cx).text().to_string())
                .collect()
        });
        texts.unwrap()
    }

    fn wait(&mut self, time: Duration) {
        self.cx.executor().advance_clock(time);
        self.cx.run_until_parked();
    }
}

fn settings(test: &mut Test) -> Value {
    test.editor.read_with(test.cx, |this, _| {
        this.document.item("a").unwrap().settings.clone()
    })
}

fn state(settings: &Value, wants: &[Permission], granted: Option<&[Permission]>) -> CodeState {
    CodeState {
        subject: "a".into(),
        kind: SubjectKind::Item,
        name: "Custom".into(),
        profile: Some("one".into()),
        hash: hash_item("a", settings),
        wants: wants.into(),
        granted: granted.map(Into::into),
    }
}

fn saved_code(calls: &[Call]) -> Vec<Value> {
    let saves = calls.iter().filter_map(|call| match call {
        Call::SaveCode { item, settings } if item == "a" => Some(settings.clone()),
        _ => None,
    });
    saves.collect()
}

fn grants(calls: &[Call]) -> Vec<(String, Vec<Permission>)> {
    let grants = calls.iter().filter_map(|call| match call {
        Call::Grant {
            hash, permissions, ..
        } => Some((hash.clone(), permissions.clone())),
        _ => None,
    });
    grants.collect()
}

#[gpui::test]
fn typing_is_applied_after_a_pause(cx: &mut TestAppContext) {
    let (mut test, mut code) = start(cx);
    assert_eq!(code.texts(), ["html example", "css example", "js example"]);
    code.cx.simulate_input("ab");
    assert_eq!(settings(&mut test), json!({}));
    code.wait(APPLY_AFTER);
    let expected = json!({"html": "abhtml example"});
    assert_eq!(settings(&mut test), expected);
    let calls = test.calls();
    // What is allowed stays only when this comes before the profile.
    assert_eq!(saved_code(&calls), std::slice::from_ref(&expected));
    let code_at = calls
        .iter()
        .position(|call| matches!(call, Call::SaveCode { .. }));
    let save_at = calls
        .iter()
        .position(|call| matches!(call, Call::SaveProfile(_)));
    assert!(code_at < save_at);

    // An empty text is no missing one.
    code.cx.simulate_keystrokes("ctrl-tab ctrl-a delete ctrl-s");
    code.cx.run_until_parked();
    assert_eq!(settings(&mut test)["css"], json!(""));

    // Undo in the main window reaches this one, and can be undone here as well.
    test.click("deck");
    test.keys("ctrl-z");
    assert_eq!(code.texts()[1], "css example");
}

#[gpui::test]
fn applies_only_on_demand(cx: &mut TestAppContext) {
    let (mut test, mut code) = start(cx);
    code.click("apply while typing");
    code.click("code");
    code.cx.simulate_input("x");
    code.wait(APPLY_AFTER * 2);
    assert_eq!(settings(&mut test), json!({}));
    code.click("button Apply");
    assert!(settings(&mut test)["html"].as_str().unwrap().contains('x'));
}

#[gpui::test]
fn what_is_typed_survives_the_end(cx: &mut TestAppContext) {
    let (mut test, mut code) = start(cx);
    code.cx.simulate_input("last ");
    test.keys("ctrl-w");
    let calls = test.calls_now();
    assert_eq!(saved_code(&calls), [json!({"html": "last html example"})]);
}

#[gpui::test]
fn too_much_code_is_not_saved(cx: &mut TestAppContext) {
    let (mut test, mut code) = start(cx);
    let large = "x".repeat(MOST_BYTES + 1);
    code.cx.write_to_clipboard(ClipboardItem::new_string(large));
    code.cx.simulate_keystrokes("ctrl-v ctrl-s");
    code.cx.run_until_parked();
    assert_eq!(settings(&mut test), json!({}));
    code.cx.simulate_keystrokes("ctrl-z x ctrl-s");
    code.cx.run_until_parked();
    assert_eq!(settings(&mut test), json!({"html": "xhtml example"}));
}

#[gpui::test]
fn permissions_are_granted_with_the_new_code(cx: &mut TestAppContext) {
    let (mut test, mut code) = start(cx);
    test.tell(News::Code(vec![state(&json!({}), &[], Some(&[]))]));
    code.click("choice Permissions");
    code.click("allow system");
    let wanted = json!({"wants": ["system"]});
    assert_eq!(settings(&mut test), wanted);
    let calls = test.calls();
    assert_eq!(saved_code(&calls), std::slice::from_ref(&wanted));
    // The daemon has not seen the wish yet.
    assert_eq!(grants(&calls), []);
    test.tell(News::Code(vec![state(&json!({}), &[], Some(&[]))]));
    assert_eq!(grants(&test.calls()), []);
    let system = [Permission::System];
    test.tell(News::Code(vec![state(&wanted, &system, Some(&[]))]));
    let expected = (hash_item("a", &wanted), system.to_vec());
    assert_eq!(grants(&test.calls()), [expected]);

    // This one gives everything away, so there is a question first.
    test.tell(News::Code(vec![state(&wanted, &system, Some(&system))]));
    code.click("allow commands");
    assert_eq!(settings(&mut test), wanted);
    code.click("button Cancel");
    assert!(!code.is_drawn("button Switch it on"));
    code.click("allow commands");
    code.click("button Switch it on");
    assert_eq!(settings(&mut test)["wants"], json!(["system", "commands"]));

    code.click("allow system");
    assert_eq!(settings(&mut test)["wants"], json!(["commands"]));
}

#[gpui::test]
fn servers_are_asked_about(cx: &mut TestAppContext) {
    let (mut test, mut code) = start(cx);
    test.tell(News::Code(vec![state(&json!({}), &[], Some(&[]))]));
    code.click("choice Permissions");
    code.click("server");
    code.cx.simulate_input("not a server");
    code.cx.simulate_keystrokes("enter");
    assert!(!code.is_drawn("button Switch it on"));
    code.cx.simulate_keystrokes("ctrl-a");
    code.cx.simulate_input("https://API.example.org/v1");
    code.cx.simulate_keystrokes("enter");
    assert_eq!(settings(&mut test), json!({}));
    code.click("button Switch it on");
    assert_eq!(
        settings(&mut test)["wants"],
        json!(["network:api.example.org"])
    );
}

#[gpui::test]
fn code_of_others_waits_for_a_yes(cx: &mut TestAppContext) {
    let (mut test, mut code) = start(cx);
    let commands = [Permission::Commands];
    let theirs = json!({"js": "bad()", "wants": ["commands"]});
    let theirs = state(&theirs, &commands, None);
    test.tell(News::Code(vec![theirs.clone()]));
    // Typing is no yes, and a switch neither.
    code.cx.simulate_input("x");
    code.click("choice Permissions");
    code.click("allow system");
    test.tell(News::Code(vec![theirs.clone()]));
    assert_eq!(grants(&test.calls()), []);
    code.click("button Run it");
    // It runs, but gets nothing without a look at the permissions.
    assert_eq!(grants(&test.calls()), [(theirs.hash, Vec::new())]);
}

#[gpui::test]
fn the_console_leads_to_the_line(cx: &mut TestAppContext) {
    let (mut test, mut code) = start(cx);
    code.cx
        .simulate_keystrokes("ctrl-tab ctrl-tab end enter enter ctrl-s");
    let line = |level, text: &str, line| Line {
        item: "a".into(),
        level,
        text: text.into(),
        line,
        column: Some(1),
    };
    test.tell(News::Console(line(Level::Log, "hello", None)));
    test.tell(News::Console(line(
        Level::Error,
        "x is not defined",
        Some(3),
    )));
    code.cx.simulate_keystrokes("ctrl-home ctrl-tab");
    code.click("console 1");
    code.cx.simulate_input("y");
    assert_eq!(code.texts()[2], "js example\n\ny");
    test.tell(News::Console(line(
        Level::Error,
        "style.css: no such property",
        Some(1),
    )));
    code.click("console 2");
    let open = code.window.read_with(&code.cx, |this, _| this.open);
    assert_eq!(open.unwrap(), 1);
    // The page starts again with new code.
    code.wait(APPLY_AFTER);
    test.calls();
    code.cx.run_until_parked();
    assert!(!code.is_drawn("console 0"));
}

#[gpui::test]
fn finds_in_the_open_part(cx: &mut TestAppContext) {
    let (_test, mut code) = start(cx);
    code.cx.simulate_keystrokes("ctrl-f");
    code.cx.simulate_input("ex");
    let chosen = |code: &mut Code| {
        let chosen = code.window.read_with(&code.cx, |this, cx| {
            let field = this.parts[this.open].field.read(cx);
            (field.selected_text().to_string(), field.found())
        });
        chosen.unwrap()
    };
    assert_eq!(chosen(&mut code), ("ex".into(), (Some(0), 1)));
    code.cx.simulate_keystrokes("escape");
    code.cx.simulate_input("y");
    assert_eq!(code.texts()[0], "html yample");
}

#[gpui::test]
fn deleted_items_say_so(cx: &mut TestAppContext) {
    let (mut test, code) = start(cx);
    test.click("key 0");
    test.keys("delete");
    let gone = |code: &Code| {
        code.window
            .read_with(&code.cx, |this, _| this.is_gone)
            .unwrap()
    };
    assert!(gone(&code));
    test.keys("ctrl-z");
    code.cx.run_until_parked();
    assert!(!gone(&code));
}

#[gpui::test]
fn takes_changes_of_another_editor(cx: &mut TestAppContext) {
    let (mut test, mut code) = start(cx);
    let folder = std::env::temp_dir().join(format!("usrdeck-else-{}", spot::new_id()));
    code.window
        .update(&mut code.cx, |this, _, cx| {
            this.start_elsewhere_in(folder.clone(), cx)
        })
        .unwrap();
    code.cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(folder.join("style.css")).unwrap(),
        "css example"
    );
    code.cx.simulate_input("x");
    assert_eq!(code.texts()[0], "html example");
    std::fs::write(folder.join("style.css"), "p {}").unwrap();
    code.wait(LOOK_AGAIN);
    assert_eq!(settings(&mut test), json!({"css": "p {}"}));
    std::fs::write(folder.join("script.js"), "last()").unwrap();
    code.click("button Edit here again");
    code.wait(LOOK_AGAIN);
    assert_eq!(settings(&mut test)["js"], json!("last()"));
    assert!(!folder.exists());
    code.cx.simulate_input("x");
    assert_eq!(code.texts()[0], "xhtml example");
}

/// The window for code draws parts of the editor. GPUI took it for the window of the editor, and
/// after it was closed, nothing from the deck was heard any more.
#[gpui::test]
fn the_deck_is_still_heard_after_the_window_is_closed(cx: &mut TestAppContext) {
    let (mut test, mut code) = start(cx);
    code.click("choice Permissions");
    code.window
        .update(&mut code.cx, |_, window, _| window.remove_window())
        .unwrap();
    code.cx.run_until_parked();
    let count = |test: &mut Test| test.editor.read_with(test.cx, |this, _| this.fonts.len());
    assert_eq!(count(&mut test), 0);
    test.tell(News::Fonts(vec!["One".into()]));
    assert_eq!(count(&mut test), 1);
    test.tell(News::Fonts(vec!["One".into(), "Two".into()]));
    assert_eq!(count(&mut test), 2);
}

#[gpui::test]
fn the_list_of_programs_opens_after_the_window_is_closed(cx: &mut TestAppContext) {
    let (test, mut code) = start(cx);
    code.click("choice Permissions");
    test.cx.update(|window, cx| {
        test.editor.update(cx, |this, cx| {
            this.programs.source = std::sync::Arc::new(|_| {});
            this.pick_program(false, |_, _, _| {}, window, cx);
        });
    });
    code.window
        .update(&mut code.cx, |_, window, _| window.remove_window())
        .unwrap();
    code.cx.run_until_parked();
    let is_open = test
        .editor
        .read_with(test.cx, |this, _| this.quick.is_some());
    assert!(is_open);
}

#[gpui::test]
fn says_when_the_connection_has_ended(cx: &mut TestAppContext) {
    let (mut test, _code) = start(cx);
    test.end_news();
    let is_offline = test.editor.read_with(test.cx, |this, _| {
        matches!(this.connection, Connection::Offline(_))
    });
    assert!(is_offline);
}
