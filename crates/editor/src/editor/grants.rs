// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Code of others runs only after the user allowed it, and gets only what the user allowed.

use std::collections::BTreeSet;

use gpui::{Div, div};
use usrdeck_core::grant::{CodeState, Permission, SubjectKind};

use super::*;
use crate::theme::Theme;
use crate::widgets::{action_button, button, keyboard, switch};

pub(super) struct Choice {
    subject: String,
    /// Of the code that the user saw. Other code has to be asked about again.
    hash: String,
    ticked: BTreeSet<Permission>,
}

/// What is ticked at first: nothing that gives away the whole account.
fn at_first(state: &CodeState) -> BTreeSet<Permission> {
    match &state.granted {
        Some(granted) => granted.iter().cloned().collect(),
        None => {
            let wants = state.wants.iter();
            wants
                .filter(|permission| !permission.is_dangerous())
                .cloned()
                .collect()
        }
    }
}

impl Editor {
    pub(super) fn code_state(&self, kind: SubjectKind, subject: &str) -> Option<&CodeState> {
        let mut states = self.code.iter();
        states.find(|state| state.kind == kind && state.subject == subject)
    }

    /// Their ids are different from each other.
    pub(super) fn kind_of(&self, subject: &str) -> SubjectKind {
        match self.document.routine(subject) {
            Some(_) => SubjectKind::Routine,
            None => SubjectKind::Item,
        }
    }

    fn ticked(&self, state: &CodeState) -> BTreeSet<Permission> {
        let choice = self.grant_choice.as_ref();
        let choice =
            choice.filter(|choice| choice.subject == state.subject && choice.hash == state.hash);
        choice.map_or_else(|| at_first(state), |choice| choice.ticked.clone())
    }

    fn tick(&mut self, state: &CodeState, permission: &Permission, cx: &mut Context<Self>) {
        let mut ticked = self.ticked(state);
        if !ticked.remove(permission) {
            ticked.insert(permission.clone());
        }
        self.grant_choice = Some(Choice {
            subject: state.subject.clone(),
            hash: state.hash.clone(),
            ticked,
        });
        cx.notify();
    }

    fn allow(&mut self, state: &CodeState, cx: &mut Context<Self>) {
        let permissions = self.ticked(state).into_iter().collect();
        self.grant_choice = None;
        self.link.send(Call::Grant {
            kind: state.kind,
            subject: state.subject.clone(),
            hash: state.hash.clone(),
            permissions,
        });
        cx.notify();
    }

    /// The question about the code of an item, as long as something in it is not allowed.
    pub(super) fn item_grants(
        &self,
        item: &Item,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let state = self.code_state(self.kind_of(&item.id), &item.id)?;
        let granted = state.granted.as_ref();
        if granted.is_some_and(|granted| granted.len() == state.wants.len()) {
            return None;
        }
        let text = if granted.is_none() && state.kind == SubjectKind::Routine {
            "The script does not run until you allow it."
        } else if granted.is_none() && self.is_test(&item.id) {
            "This condition has its own code. It does not run until you allow it."
        } else if granted.is_none() {
            "This item brings its own code. It does not run until you allow it."
        } else {
            "The code runs, but without something that it asks for."
        };
        Some(self.grant_box(state, text, theme, cx))
    }

    pub(super) fn grant_box(
        &self,
        state: &CodeState,
        text: &'static str,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let ticked = self.ticked(state);
        let wants = state.wants.iter().map(|permission| {
            let is_on = ticked.contains(permission);
            let (all, one) = (state.clone(), permission.clone());
            let toggle = switch(format!("allow {permission}"), is_on, theme);
            let toggle = keyboard(toggle, theme)
                .on_click(cx.listener(move |this, _, _, cx| this.tick(&all, &one, cx)));
            let warning = permission.is_dangerous().then(|| {
                div()
                    .text_size(px(12.))
                    .text_color(theme.danger)
                    .child("Only allow this when you trust who wrote it.")
            });
            div()
                .flex()
                .items_center()
                .gap(px(14.))
                .child(toggle)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(permission.text())
                        .children(warning),
                )
        });
        let wants: Vec<_> = wants.collect();
        let is_item = state.kind != SubjectKind::Plugin;
        let is_new = state.granted.is_none();
        let is_changed = is_new || at_first(state) != ticked;
        let name = match (is_item, is_new) {
            (true, true) if state.kind == SubjectKind::Routine => "Allow",
            (true, true) => "Run it",
            (false, true) => "Allow",
            _ => "Save",
        };
        let all = state.clone();
        let allow = action_button(name, true, is_changed, theme).when(is_changed, |button| {
            button.on_click(cx.listener(move |this, _, _, cx| this.allow(&all, cx)))
        });
        let (kind, subject) = (state.kind, state.subject.clone());
        let stop = (!is_new).then(|| {
            let stop = button(
                if is_item {
                    "Stop the code"
                } else {
                    "Take all away"
                },
                theme,
            );
            keyboard(stop, theme).on_click(cx.listener(move |this, _, _, _| {
                let subject = subject.clone();
                this.link.send(Call::Revoke { kind, subject });
            }))
        });
        div()
            .debug_selector(|| format!("grants {}", state.subject))
            .max_w(px(620.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(text)
            .children(wants)
            .child(div().flex().gap(px(8.)).child(allow).children(stop))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_dangerous_is_ticked_at_first() {
        let mut state = CodeState {
            subject: "a".into(),
            kind: SubjectKind::Item,
            name: "A".into(),
            profile: None,
            hash: "1".into(),
            wants: vec![
                Permission::System,
                Permission::Profiles,
                Permission::Commands,
            ],
            granted: None,
        };
        assert_eq!(at_first(&state), [Permission::System].into());
        state.granted = Some(vec![Permission::Commands]);
        assert_eq!(at_first(&state), [Permission::Commands].into());
    }
}
