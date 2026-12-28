// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The list of actions on the right.

use gpui::{Div, MouseButton, Stateful, div};

use super::drag::{Dragged, Ghost};
use super::which::Goes;
use super::*;
use crate::icon::Icon;
use crate::theme::Theme;
use crate::widgets::{chevron, keyboard, place_icons, places_in_words, tip};

pub(super) const WIDTH: f32 = 272.;
/// The tile that hangs on the mouse.
const TILE: f32 = 64.;

/// One line of the list.
pub(super) enum Line {
    Category { name: String, open: bool },
    Action(usize),
}

/// Whether all words of the search are in the name, the category or the note.
fn found(info: &ActionInfo, query: &str) -> bool {
    let text = format!("{} {} {}", info.name, info.category, info.note).to_lowercase();
    query.split_whitespace().all(|word| text.contains(word))
}

impl Editor {
    /// Categories in the order in which the daemon names them. A search opens all of them.
    pub(super) fn lines(&self) -> Vec<Line> {
        let query = self.query.to_lowercase();
        let mut categories: Vec<(&str, Vec<usize>)> = Vec::new();
        for (ix, info) in self.actions.iter().enumerate() {
            if !found(info, &query) {
                continue;
            }
            match categories
                .iter_mut()
                .find(|(name, _)| *name == info.category)
            {
                Some((_, actions)) => actions.push(ix),
                None => categories.push((&info.category, vec![ix])),
            }
        }
        let mut lines = Vec::new();
        for (name, actions) in categories {
            let open = !query.is_empty() || !self.closed_categories.iter().any(|c| c == name);
            lines.push(Line::Category {
                name: name.into(),
                open,
            });
            if open {
                lines.extend(actions.into_iter().map(Line::Action));
            }
        }
        lines
    }

    /// The lines with actions, as places in the list.
    fn choices(&self) -> Vec<(usize, usize)> {
        let lines = self.lines().into_iter().enumerate();
        lines
            .filter_map(|(line, content)| match content {
                Line::Action(action) => Some((line, action)),
                Line::Category { .. } => None,
            })
            .collect()
    }

    pub(super) fn search_typed(&mut self, cx: &mut Context<Self>) {
        let text = self.search.read(cx).text().trim().to_string();
        if text != self.query {
            self.query = text;
            self.list_cursor = 0;
            self.list_scroll.scroll_to_item(0);
            cx.notify();
        }
    }

    pub(super) fn search_event(
        &mut self,
        _: &Entity<Input>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let choices = self.choices();
        match event {
            InputEvent::Down => {
                self.list_cursor = (self.list_cursor + 1).min(choices.len().saturating_sub(1));
            }
            InputEvent::Up => self.list_cursor = self.list_cursor.saturating_sub(1),
            InputEvent::Submit => {
                if let Some((_, action)) = choices.get(self.list_cursor) {
                    let info = self.actions[*action].clone();
                    self.add_and_ask(&info, Goes::Spot(None), self.place_of_menu(), window, cx);
                }
                return;
            }
            InputEvent::Cancel => {
                self.search.update(cx, |search, cx| search.set_text("", cx));
                window.focus(&self.deck_focus, cx);
            }
            InputEvent::Leave => {}
        }
        if let Some((line, _)) = choices.get(self.list_cursor) {
            self.list_scroll.scroll_to_item(*line);
        }
        cx.notify();
    }

    pub(super) fn actions_list(
        &self,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let is_searching = self.search.focus_handle(cx).is_focused(window);
        let chosen = self
            .choices()
            .get(self.list_cursor)
            .map(|(line, _)| *line)
            .filter(|_| is_searching);
        let place = (!self.selected.is_empty()).then(|| self.cursor().place());
        let lines = self.lines();
        let is_empty = lines.is_empty() && self.connection == Connection::Online;
        let rows: Vec<_> = lines
            .into_iter()
            .enumerate()
            .map(|(ix, line)| match line {
                Line::Category { name, open } => self.category(ix, name, open, theme, cx),
                Line::Action(action) => {
                    let info = Rc::new(self.actions[action].clone());
                    self.action_row(info, chosen == Some(ix), place, theme, cx)
                }
            })
            .collect();
        div()
            .w(px(WIDTH))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("search box")
                    .debug_selector(|| "search".into())
                    .mx(px(10.))
                    .mb(px(8.))
                    .h(px(36.))
                    .px(px(10.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(9.))
                    .bg(theme.panel)
                    .border_1()
                    .border_color(if is_searching {
                        theme.accent
                    } else {
                        theme.border
                    })
                    .cursor_text()
                    .child(Icon::MagnifyingGlass.draw(15., theme.muted))
                    .child(self.search.clone())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.find_action(&FindAction, window, cx);
                    })),
            )
            .child(
                div()
                    .id("actions")
                    .debug_selector(|| "actions".into())
                    .flex_1()
                    .min_h_0()
                    .px(px(10.))
                    .pb(px(12.))
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&self.list_scroll)
                    .children(rows)
                    .when(is_empty, |list| {
                        list.child(
                            div()
                                .px(px(10.))
                                .py(px(8.))
                                .text_color(theme.muted)
                                .child("No action has this name."),
                        )
                    }),
            )
    }

    fn category(
        &self,
        ix: usize,
        name: String,
        open: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let title = SharedString::from(name.clone());
        let row = div()
            .id(SharedString::from(format!("category {name}")))
            .debug_selector(|| format!("category {name}"))
            .h(px(32.))
            .when(ix > 0, |row| row.mt(px(8.)))
            .px(px(10.))
            .flex()
            .flex_none()
            .items_center()
            .rounded(px(8.))
            .bg(theme.frame)
            .text_color(theme.muted)
            .cursor_pointer()
            .hover(|row| row.text_color(theme.text))
            .child(div().flex_1().min_w_0().truncate().child(title))
            .child(chevron("open", open, 11., theme.muted))
            .on_click(cx.listener(move |this, _, _, cx| {
                let closed = &mut this.closed_categories;
                match closed.iter().position(|other| *other == name) {
                    Some(ix) => {
                        closed.remove(ix);
                    }
                    None => closed.push(name.clone()),
                }
                cx.notify();
            }));
        keyboard(row, theme)
    }

    fn action_row(
        &self,
        info: Rc<ActionInfo>,
        chosen: bool,
        place: Option<Place>,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let fits = place.is_none_or(|place| info.places.contains(&place));
        let icon = self.icons.get(&info.icon);
        let color = if fits { theme.text } else { theme.muted };
        let ghost_icon = icon.clone();
        let this = cx.weak_entity();
        let added = Rc::clone(&info);
        let places = places_in_words(&info.places);
        let note = if info.note.is_empty() {
            places.to_string()
        } else {
            format!("{}. {places}", info.note.trim_end_matches('.'))
        };
        let marks = place_icons(
            &info.places,
            theme.muted.alpha(if fits { 0.8 } else { 0.45 }),
        );
        let row = div()
            .id(SharedString::from(format!("action {}", info.id)))
            .debug_selector(|| format!("action {}", info.id))
            .h(px(34.))
            .px(px(10.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .rounded(px(8.))
            .bg(if chosen { theme.hover } else { theme.frame })
            .text_color(color)
            .cursor_grab()
            .hover(|row| row.bg(theme.raised))
            .child(icon(17., if chosen { theme.accent } else { theme.muted }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(SharedString::from(info.name.clone())),
            )
            .child(marks)
            .tooltip(tip(note))
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                // The deck keeps the focus, so the selected place stays visible.
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(
                cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    // The first click of two may only be the start of a drag.
                    if event.click_count() == 2 || event.is_keyboard() {
                        let at = event.position();
                        this.add_and_ask(&added, Goes::Spot(None), at, window, cx);
                    }
                }),
            )
            .on_drag(Dragged::Action(info), move |_, at, _, cx| {
                this.update(cx, |this, cx| {
                    this.menu = None;
                    cx.notify();
                })
                .ok();
                let icon = ghost_icon.clone();
                cx.new(|_| Ghost {
                    picture: None,
                    icon,
                    width: px(TILE),
                    height: px(TILE),
                    offset: at - gpui::point(px(TILE / 2.), px(TILE / 2.)),
                })
            });
        keyboard(row, theme)
    }
}
