// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Search for actions, pages and profiles in one place.

use std::rc::Rc;

use gpui::{
    Context, Entity, EventEmitter, Focusable, MouseButton, ScrollHandle, SharedString,
    Subscription, Window, deferred, div, img, prelude::*, px,
};
use usrdeck_core::action::ActionInfo;

use crate::finder::loader;
use crate::icon::Icon;
use crate::input::{Input, InputEvent};
use crate::motion::drop_in;
use crate::pack::Drawn;
use crate::programs::Program;
use crate::theme::Theme;
use crate::widgets::{mono, place_icons, places_in_words, tip};

const SHOWN: usize = 50;

#[derive(Clone)]
pub enum Goal {
    Page {
        profile: String,
        page: String,
        name: String,
        of: String,
    },
    Profile {
        id: String,
        name: String,
    },
    Settings,
    Font(String),
    Program(Program),
    Action {
        info: Rc<ActionInfo>,
        icon: Drawn,
    },
}

impl Goal {
    /// The name, and what it is or where.
    fn text(&self) -> (&str, String) {
        match self {
            Self::Page { name, of, .. } => (name, format!("Page in {of}")),
            Self::Profile { name, .. } => (name, "Profile".into()),
            Self::Settings => ("Settings", "Page".into()),
            Self::Font(name) => (name, String::new()),
            Self::Program(program) => (&program.name, program.command.clone()),
            Self::Action { info, .. } => (&info.name, info.category.clone()),
        }
    }
}

/// Names that start with the search come first, then words that do, then all others.
fn rank(goal: &Goal, query: &str) -> Option<usize> {
    let (name, more) = goal.text();
    // What an action does counts as well, but it is not shown.
    let note = match goal {
        Goal::Action { info, .. } => &info.note,
        _ => "",
    };
    let all = format!("{name} {more} {note}").to_lowercase();
    let name = name.to_lowercase();
    if !query.split_whitespace().all(|word| all.contains(word)) {
        return None;
    }
    Some(if name.starts_with(query) {
        0
    } else if name.split_whitespace().any(|word| word.starts_with(query)) {
        1
    } else if name.contains(query) {
        2
    } else {
        3
    })
}

fn find(goals: &[Goal], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    let mut found: Vec<_> = goals
        .iter()
        .enumerate()
        .filter_map(|(ix, goal)| Some((rank(goal, &query)?, ix)))
        .collect();
    found.sort_unstable();
    found.truncate(SHOWN);
    found.into_iter().map(|(_, ix)| ix).collect()
}

pub struct Quick {
    goals: Vec<Goal>,
    found: Vec<usize>,
    query: String,
    chosen: usize,
    /// Somebody went to that row, so it stays the chosen one.
    is_moved: bool,
    /// More is on its way.
    pub waits: bool,
    input: Entity<Input>,
    scroll: ScrollHandle,
    _subscriptions: [Subscription; 2],
}

/// None: closed without a choice.
impl EventEmitter<Option<Goal>> for Quick {}

impl Quick {
    pub fn new(
        goals: Vec<Goal>,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| Input::new("", placeholder, cx));
        window.focus(&input.focus_handle(cx), cx);
        let subscriptions = [
            cx.observe(&input, |this, input, cx| {
                let text = input.read(cx).text().to_string();
                if text != this.query {
                    this.found = find(&this.goals, &text);
                    this.query = text;
                    (this.chosen, this.is_moved) = (0, false);
                    this.scroll.scroll_to_item(0);
                    cx.notify();
                }
            }),
            cx.subscribe(&input, |this, _, event, cx| {
                let last = this.found.len().saturating_sub(1);
                match event {
                    InputEvent::Down => this.chosen = (this.chosen + 1).min(last),
                    InputEvent::Up => this.chosen = this.chosen.saturating_sub(1),
                    InputEvent::Submit => return this.choose(this.chosen, cx),
                    InputEvent::Cancel | InputEvent::Leave => return cx.emit(None),
                }
                this.is_moved = true;
                this.scroll.scroll_to_item(this.chosen);
                cx.notify();
            }),
        ];
        Self {
            found: find(&goals, ""),
            goals,
            query: String::new(),
            chosen: 0,
            is_moved: false,
            waits: false,
            input,
            scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    /// Keeps what somebody typed and chose.
    pub fn set_goals(&mut self, goals: Vec<Goal>, waits: bool, cx: &mut Context<Self>) {
        let same = |one: &Goal, other: &Goal| one.text() == other.text();
        let found = find(&goals, &self.query);
        let old = self.found.get(self.chosen).filter(|_| self.is_moved);
        let row = old.and_then(|old| {
            let mut rows = found.iter();
            rows.position(|ix| same(&goals[*ix], &self.goals[*old]))
        });
        self.is_moved = row.is_some();
        self.chosen = row.unwrap_or_default();
        (self.goals, self.found, self.waits) = (goals, found, waits);
        cx.notify();
    }

    fn choose(&mut self, row: usize, cx: &mut Context<Self>) {
        if let Some(ix) = self.found.get(row) {
            cx.emit(Some(self.goals[*ix].clone()));
        }
    }
}

impl Render for Quick {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window);
        let rows = self.found.iter().enumerate().map(|(row, ix)| {
            let goal = &self.goals[*ix];
            let (name, more) = goal.text();
            let is_chosen = row == self.chosen;
            let color = if is_chosen { theme.accent } else { theme.muted };
            let icon = match goal {
                Goal::Page { .. } => Icon::Browsers.draw(16., color).into_any_element(),
                Goal::Profile { .. } => Icon::SquaresFour.draw(16., color).into_any_element(),
                Goal::Settings => Icon::GearSix.draw(16., color).into_any_element(),
                Goal::Font(_) => Icon::TextAa.draw(16., color).into_any_element(),
                Goal::Action { icon, .. } => icon(16., color),
                Goal::Program(program) => match &program.icon {
                    Some(path) => img(path.clone()).size(px(20.)).into_any_element(),
                    None => Icon::Browsers.draw(20., color).into_any_element(),
                },
            };
            div()
                .id(("goal", row))
                .debug_selector(|| format!("goal {row}"))
                .h(px(34.))
                .px(px(12.))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(12.))
                .rounded(px(7.))
                .cursor_pointer()
                .when(is_chosen, |line| line.bg(theme.hover))
                .child(icon)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .when(matches!(goal, Goal::Font(_)), |text| {
                            text.font_family(name.to_string())
                        })
                        .child(SharedString::from(name.to_string())),
                )
                .child(
                    div()
                        .max_w(px(260.))
                        .truncate()
                        .text_size(px(12.))
                        .text_color(theme.muted)
                        .child(more),
                )
                .children(if let Goal::Action { info, .. } = goal {
                    Some(
                        div()
                            .id("places")
                            .child(place_icons(&info.places, theme.muted))
                            .tooltip(tip(places_in_words(&info.places))),
                    )
                } else {
                    None
                })
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if this.chosen != row {
                        (this.chosen, this.is_moved) = (row, true);
                        cx.notify();
                    }
                }))
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(cx.listener(move |this, _, _, cx| this.choose(row, cx)))
        });
        let rows: Vec<_> = rows.collect();
        let is_empty = rows.is_empty();
        let list = div()
            .id("goals")
            .max_h(px(360.))
            .p(px(6.))
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(rows)
            .when(is_empty && !self.waits, |list| {
                list.child(
                    div()
                        .px(px(12.))
                        .py(px(8.))
                        .text_color(theme.muted)
                        .child("Nothing has this name."),
                )
            });
        let note = self.waits.then(|| {
            div()
                .debug_selector(|| "quick waits".into())
                .px(px(18.))
                .py(px(14.))
                .flex()
                .flex_none()
                .items_center()
                // Under the text above.
                .gap(px(14.))
                .text_color(theme.muted)
                .when(!is_empty, |note| {
                    note.border_t_1().border_color(theme.border).py(px(8.))
                })
                .child(loader(theme))
                .child("Loading programs…")
        });
        let card = div()
            .id("quick")
            .debug_selector(|| "quick".into())
            .occlude()
            .w(px(520.))
            .max_w_full()
            .flex()
            .flex_col()
            .rounded(px(12.))
            .bg(theme.raised)
            .border_1()
            .border_color(theme.border)
            .shadow_lg()
            .child(
                div()
                    .h(px(48.))
                    .px(px(18.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(12.))
                    .border_b_1()
                    .border_color(theme.border)
                    .text_size(px(14.))
                    .child(Icon::MagnifyingGlass.draw(16., theme.muted))
                    .child(self.input.clone())
                    .child(mono("Esc").text_size(px(12.)).text_color(theme.muted)),
            )
            .when(!is_empty || !self.waits, |card| card.child(list))
            .children(note);
        deferred(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .px(px(24.))
                .pt(px(90.))
                .flex()
                .flex_col()
                .items_center()
                .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(None)))
                .child(
                    div()
                        .max_w_full()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(drop_in(card, 8., "quick in")),
                ),
        )
        .with_priority(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_best_names_come_first() {
        let page = |name: &str| Goal::Page {
            profile: String::new(),
            page: String::new(),
            name: name.into(),
            of: "Clock".into(),
        };
        let goals = [page("Other"), page("Big mixer"), page("Mixer")];
        assert_eq!(find(&goals, "mix"), [2, 1]);
        assert_eq!(find(&goals, "clock big"), [1]);
        assert_eq!(find(&goals, ""), [0, 1, 2]);
    }
}
