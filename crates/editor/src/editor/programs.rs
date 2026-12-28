// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The search for an installed program. It opens at once, and the programs follow.

use std::sync::Arc;
use std::time::Duration;

use async_channel::Sender;
use gpui::{Context, WeakEntity, Window, prelude::*};

use super::Editor;
use crate::programs::{self, Program};
use crate::quick::{Goal, Quick};

/// The window and the pictures of the deck come first.
const AFTER_START: Duration = Duration::from_secs(2);

type Source = Arc<dyn Fn(Sender<Vec<Program>>) + Send + Sync>;

pub(super) struct Programs {
    /// None: not known yet.
    list: Option<Vec<Program>>,
    /// Names or icons are still on their way.
    is_loading: bool,
    /// All were there once. Later loads only look for changes, so nobody waits for them.
    is_complete: bool,
    /// The search that is open, and whether it wants only programs with an icon.
    shown: Option<(WeakEntity<Quick>, bool)>,
    /// Sends the list again when it knows more.
    pub(super) source: Source,
}

impl Default for Programs {
    fn default() -> Self {
        Self {
            list: None,
            is_loading: false,
            is_complete: false,
            shown: None,
            source: Arc::new(|sender| {
                programs::load(|list| {
                    sender.try_send(list).ok();
                });
            }),
        }
    }
}

impl Programs {
    /// The rows, and whether to say that there will be more.
    fn goals(&self, with_icon: bool) -> (Vec<Goal>, bool) {
        let all = self.list.iter().flatten();
        let fitting = all.filter(|program| !with_icon || program.icon.is_some());
        let goals = fitting.cloned().map(Goal::Program).collect();
        let waits = !self.is_complete && (with_icon || self.list.is_none());
        (goals, waits)
    }
}

impl Editor {
    /// So that the first search does not have to wait.
    pub fn load_programs_soon(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AFTER_START).await;
            this.update(cx, |this, cx| {
                if this.programs.list.is_none() {
                    this.load_programs(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn load_programs(&mut self, cx: &mut Context<Self>) {
        if self.programs.is_loading {
            return;
        }
        self.programs.is_loading = true;
        let (sender, lists) = async_channel::unbounded();
        let source = self.programs.source.clone();
        cx.background_spawn(async move { source(sender) }).detach();
        cx.spawn(async move |this, cx| {
            while let Ok(list) = lists.recv().await {
                let told = this.update(cx, |this, cx| {
                    this.programs.list = Some(list);
                    this.show_programs(cx);
                });
                if told.is_err() {
                    return;
                }
            }
            this.update(cx, |this, cx| {
                (this.programs.is_loading, this.programs.is_complete) = (false, true);
                this.show_programs(cx);
            })
            .ok();
        })
        .detach();
    }

    fn show_programs(&self, cx: &mut Context<Self>) {
        let Some((quick, with_icon)) = &self.programs.shown else {
            return;
        };
        let (goals, waits) = self.programs.goals(*with_icon);
        quick
            .update(cx, |quick, cx| quick.set_goals(goals, waits, cx))
            .ok();
    }

    /// Shows the installed programs. `with_icon`: only those that have one.
    pub(super) fn pick_program(
        &mut self,
        with_icon: bool,
        take: impl Fn(&mut Self, &Program, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_popups(window, cx);
        // Also when there is a list, because programs come and go.
        self.load_programs(cx);
        let (goals, waits) = self.programs.goals(with_icon);
        let quick = cx.new(|cx| {
            let mut quick = Quick::new(goals, "Programs", window, cx);
            quick.waits = waits;
            quick
        });
        self.popup = vec![cx.subscribe_in(
            &quick,
            window,
            move |this, _, goal: &Option<Goal>, window, cx| {
                this.close_popups(window, cx);
                if let Some(Goal::Program(program)) = goal {
                    take(this, program, cx);
                }
                cx.notify();
            },
        )];
        self.programs.shown = Some((quick.downgrade(), with_icon));
        self.quick = Some(quick);
        cx.notify();
    }
}
