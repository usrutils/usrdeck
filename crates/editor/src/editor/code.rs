// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Items with code of their own: how it gets to the daemon, what it may do, and what it says.

use std::collections::{BTreeSet, VecDeque};

use gpui::{AnyElement, WindowHandle};
use serde_json::{Value, json};
use usrdeck_core::action::FieldKind;
use usrdeck_core::grant::{DATA, Permission, SubjectKind, WANTS, hash_item, is_code, wants_of};
use usrdeck_core::provider::Line;

use super::code_window::CodeWindow;
use super::inspector::row;
use super::*;
use crate::theme::Theme;
use crate::widgets::{button, keyboard, reset_slot};

const LINES_KEPT: usize = 300;

/// What the pages of the items wrote. Of its own, so a page that writes a lot only draws the
/// windows with a console again.
#[derive(Default)]
pub(super) struct Console {
    lines: HashMap<String, VecDeque<Line>>,
}

impl Console {
    pub(super) fn of(&self, item: &str) -> impl DoubleEndedIterator<Item = &Line> {
        self.lines.get(item).into_iter().flatten()
    }

    fn add(&mut self, line: Line) {
        let lines = self.lines.entry(line.item.clone()).or_default();
        if lines.len() == LINES_KEPT {
            lines.pop_front();
        }
        lines.push_back(line);
    }

    pub(super) fn clear(&mut self, item: &str) {
        self.lines.remove(item);
    }
}

#[derive(Default)]
pub(super) struct Code {
    pub(super) console: Option<Entity<Console>>,
    pub(super) windows: HashMap<String, WindowHandle<CodeWindow>>,
    /// Switched on here, and to be allowed as soon as the daemon has the code that asks for it.
    wishes: HashMap<String, BTreeSet<Permission>>,
}

/// The names in the settings. Whatever is no list counts as none.
fn set_wants(settings: &mut Value, wants: &[Permission]) {
    if !settings.is_object() {
        *settings = json!({});
    }
    if wants.is_empty() {
        if let Some(settings) = settings.as_object_mut() {
            settings.remove(WANTS);
        }
    } else {
        settings[WANTS] = json!(wants);
    }
}

impl Editor {
    pub(super) fn console(&mut self, cx: &mut Context<Self>) -> Entity<Console> {
        let console = self.own_code.console.take();
        let console = console.unwrap_or_else(|| cx.new(|_| Console::default()));
        self.own_code.console.insert(console).clone()
    }

    pub(super) fn hear_line(&mut self, line: Line, cx: &mut Context<Self>) {
        self.console(cx).update(cx, |console, cx| {
            console.add(line);
            cx.notify();
        });
    }

    fn has_code(&self, item: &Item) -> bool {
        self.info(&item.action).is_some_and(is_code)
    }

    /// The daemon keeps what is allowed only when it hears that the user changed the code here.
    /// Has to come before the profile itself.
    pub(super) fn send_code(&mut self, profile: &Profile, cx: &mut Context<Self>) {
        let Some(before) = self.document.saved(&profile.id) else {
            return;
        };
        let mut before = Profile::clone(before);
        let mut changed = Vec::new();
        for test in crate::document::tests(profile) {
            let is_code = self.has_code(&crate::document::item_of_test(test));
            let pages = before.all_pages_mut();
            let mut old = pages
                .flat_map(|page| &mut page.blocks)
                .flat_map(usrdeck_core::block::Block::tests_mut);
            let old = old.find(|old| old.id == test.id);
            if let Some(old) = old.filter(|old| is_code && old.settings != test.settings) {
                old.settings = test.settings.clone();
                changed.push((test.id.clone(), test.settings.clone()));
            }
        }
        for page in profile.all_pages() {
            for item in page.items().flat_map(Item::with_extras) {
                if !self.has_code(item) {
                    continue;
                }
                let mut pages = before.all_pages_mut();
                let old = pages.find_map(|page| page.find_mut(&item.id));
                if let Some(old) = old.filter(|old| old.settings != item.settings) {
                    let mut settings = item.settings.clone();
                    let is_same = old.settings.get(DATA) == settings.get(DATA);
                    old.settings = item.settings.clone();
                    // The page may have changed its own data since.
                    if is_same && let Some(settings) = settings.as_object_mut() {
                        settings.remove(DATA);
                    }
                    if !settings.is_object() {
                        settings = json!({});
                    }
                    changed.push((item.id.clone(), settings));
                }
            }
        }
        if changed.is_empty() {
            return;
        }
        let console = self.console(cx);
        for (item, settings) in changed {
            // The page starts again.
            console.update(cx, |console, cx| {
                console.clear(&item);
                cx.notify();
            });
            self.link.send(Call::SaveCode { item, settings });
        }
        self.document.sent(Arc::new(before));
    }

    pub(super) fn hear_code(&mut self, code: Vec<CodeState>) {
        self.code = code;
        for item in self.own_code.wishes.keys().cloned().collect::<Vec<_>>() {
            self.grant_wishes(&item);
        }
    }

    fn grant_wishes(&mut self, item: &str) {
        let Some(state) = self.code_state(SubjectKind::Item, item).cloned() else {
            return;
        };
        let is_seen = self
            .document
            .item(item)
            .is_some_and(|own| hash_item(item, &own.settings) == state.hash);
        let Some(wishes) = self.own_code.wishes.get(item) else {
            return;
        };
        // Not there yet, or already other code.
        if !is_seen || !wishes.iter().all(|wish| state.wants.contains(wish)) {
            return;
        }
        let mut permissions: BTreeSet<_> = state.granted.into_iter().flatten().collect();
        permissions.extend(self.own_code.wishes.remove(item).unwrap_or_default());
        self.link.send(Call::Grant {
            kind: SubjectKind::Item,
            subject: item.into(),
            hash: state.hash,
            permissions: permissions.into_iter().collect(),
        });
    }

    /// One permission of code that runs. The user has seen what it means.
    pub(super) fn set_permission(
        &mut self,
        item: &str,
        permission: &Permission,
        on: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(own) = self.document.item(item) else {
            return;
        };
        let mut wants = wants_of(&own.settings);
        wants.retain(|want| want != permission);
        if on {
            wants.push(permission.clone());
            wants.sort();
        }
        let runs = self
            .code_state(SubjectKind::Item, item)
            .is_some_and(|state| state.granted.is_some());
        let wishes = self.own_code.wishes.entry(item.into()).or_default();
        if on && runs {
            wishes.insert(permission.clone());
        } else {
            wishes.remove(permission);
        }
        if wishes.is_empty() {
            self.own_code.wishes.remove(item);
        }
        let changed = self.document.change_item(None, item, |item| {
            set_wants(&mut item.settings, &wants);
        });
        if changed {
            self.changed(cx);
            self.save_now(cx);
        } else {
            // The code asks for it already, and only the yes was missing.
            self.grant_wishes(item);
        }
        cx.notify();
    }

    /// Texts by the key of their field. An empty one is saved, since a missing one means the
    /// example.
    pub(super) fn set_code(
        &mut self,
        item: &str,
        texts: &[(String, String)],
        cx: &mut Context<Self>,
    ) {
        let field = format!("code {item}");
        let changed = self.document.change_item(Some(&field), item, |item| {
            if !item.settings.is_object() {
                item.settings = json!({});
            }
            for (key, text) in texts {
                item.settings[key] = json!(text);
            }
        });
        if changed {
            self.changed(cx);
        }
    }

    pub(super) fn open_code(&mut self, item: &str, cx: &mut Context<Self>) {
        let known = self.own_code.windows.get(item).copied();
        if let Some(window) = known {
            let raised = window.update(cx, |_, window, _| window.activate_window());
            if raised.is_ok() {
                return;
            }
        }
        let editor = cx.entity();
        let options = CodeWindow::options(cx);
        let id = item.to_string();
        let window = cx.open_window(options, {
            let id = id.clone();
            move |window, cx| cx.new(|cx| CodeWindow::new(editor, id, window, cx))
        });
        cx.spawn(async move |this, cx| {
            let window = window.await;
            this.update(cx, |this, cx| match window {
                Ok(window) => _ = this.own_code.windows.insert(id, window),
                Err(error) => this.tell_problem(format!("Cannot open a window: {error}"), cx),
            })
            .ok();
        })
        .detach();
    }

    /// All code in place of its text fields.
    pub(super) fn code_row(
        &self,
        item: &Item,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let info = self.info(&item.action)?;
        let fields = info.fields.iter();
        let fields = fields.filter(|field| matches!(field.kind, FieldKind::Code { .. }));
        let keys: Vec<String> = fields.clone().map(|field| field.key.clone()).collect();
        if keys.is_empty() {
            return None;
        }
        let is_own = fields.into_iter().any(|field| {
            let own = item.settings.get(&field.key);
            own.is_some_and(|own| *own != field.default)
        });
        let (open, reset) = (item.id.clone(), item.id.clone());
        let edit = keyboard(button("Edit code…", theme), theme)
            .on_click(cx.listener(move |this, _, _, cx| this.open_code(&open, cx)));
        let reset = reset_slot(
            format!("reset code {}", item.id),
            is_own.then(|| "the example".into()),
            theme,
            cx.listener(move |this, _, _, cx| {
                this.document.end_field();
                this.document.change_item(None, &reset, |item| {
                    if let Some(settings) = item.settings.as_object_mut() {
                        settings.retain(|key, _| !keys.contains(key));
                    }
                });
                this.changed(cx);
            }),
        );
        let what = if self.is_test(&item.id) {
            "JavaScript"
        } else {
            "HTML, CSS and JavaScript"
        };
        let row = row("Code", what, theme);
        Some(row.child(edit).child(reset).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wants_are_names() {
        let mut settings = Value::Null;
        set_wants(&mut settings, &[Permission::Network("a.org".into())]);
        assert_eq!(settings, json!({"wants": ["network:a.org"]}));
        set_wants(&mut settings, &[]);
        assert_eq!(settings, json!({}));
    }
}
