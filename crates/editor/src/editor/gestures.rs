// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Other actions for what somebody does with a dial or a widget, such as the volume on the dial
//! below a clock.

use gpui::{AnyElement, Div, Stateful, div};
use usrdeck_core::model::{Extra, Gesture, Link};

use super::drag::{Dragged, target};
use super::inspector::{LABEL, ROW, row, tool};
use super::*;
use crate::icon::Icon;
use crate::quick::{Goal, Quick};
use crate::theme::Theme;
use crate::widgets::{chevron, heading, keyboard, segment, segments, tip};

const OF_DIAL: [Gesture; 4] = [
    Gesture::Press,
    Gesture::PressTwice,
    Gesture::Turn,
    Gesture::TurnPressed,
];

fn name_of_gesture(gesture: Gesture) -> &'static str {
    match gesture {
        Gesture::Press => "Press",
        Gesture::PressTwice => "Double press",
        Gesture::Turn => "Turn",
        Gesture::TurnPressed => "Press and turn",
        Gesture::Tap => "Tap",
        Gesture::Swipe => "Swipe",
    }
}

fn needs_dial(gesture: Gesture) -> bool {
    matches!(
        gesture,
        Gesture::Press | Gesture::Turn | Gesture::TurnPressed
    )
}

/// It sends its turns and presses to the item on a key, which can have other actions for them.
fn has_linked_dial(item: &Item) -> bool {
    let mut links = item.links.iter();
    links.any(|link| matches!(link, Link::Dial(_)))
}

/// The neighbor that has the same gesture. The others are somewhere between.
fn neighbor(extras: &[Extra], id: &str, down: bool) -> Option<(usize, usize)> {
    let at = extras.iter().position(|extra| extra.item.id == id)?;
    let is_same = |ix: &usize| extras[*ix].when == extras[at].when;
    let other = if down {
        (at + 1..extras.len()).find(is_same)
    } else {
        (0..at).rev().find(is_same)
    };
    Some((at, other?))
}

impl Editor {
    fn change_extras(&mut self, change: impl FnOnce(&mut Vec<Extra>), cx: &mut Context<Self>) {
        let Some(id) = self.only_item().map(|item| item.id.clone()) else {
            return;
        };
        self.document.change_page(None, |page| {
            if let Some(item) = page.find_mut(&id) {
                change(&mut item.extras);
            }
        });
        self.changed(cx);
    }

    /// An extra action or a button of the menu.
    fn remove_part(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(owner) = self.only_item().map(|item| item.id.clone()) else {
            return;
        };
        self.document.change_page(None, |page| {
            let Some(item) = page.find_mut(&owner) else {
                return;
            };
            item.extras.retain(|extra| extra.item.id != id);
            if let Some(menu) = &mut item.menu {
                for button in [&mut menu.left, &mut menu.right] {
                    button.take_if(|button| button.id == id);
                }
            }
        });
        self.changed(cx);
    }

    pub(super) fn add_extra(&mut self, when: Gesture, action: &ActionInfo, cx: &mut Context<Self>) {
        if !action.places.contains(&Place::Dial) {
            let text = match when {
                Gesture::PressTwice => format!("{} cannot be for a double press.", action.name),
                _ => format!("{} does not fit on a dial.", action.name),
            };
            return self.tell_problem(text, cx);
        }
        let item = self.answered(action, new_item(action));
        if !action.fields.is_empty() {
            self.open_extra = Some(item.id.clone());
        }
        self.change_extras(|extras| extras.push(Extra { when, item }), cx);
    }

    fn find_extra(&mut self, when: Gesture, window: &mut Window, cx: &mut Context<Self>) {
        self.find(
            Place::Dial,
            match when {
                Gesture::PressTwice => "Actions for a double press",
                _ => "Actions for a dial",
            },
            window,
            cx,
            move |this, info, cx| {
                this.add_extra(when, info, cx);
            },
        );
    }

    /// The quick search with only the actions that fit on a place.
    pub(super) fn find(
        &mut self,
        place: Place,
        title: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        choose: impl Fn(&mut Self, &ActionInfo, &mut Context<Self>) + 'static,
    ) {
        self.find_some(place, title, |_| true, window, cx, choose);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn find_some(
        &mut self,
        place: Place,
        title: &'static str,
        fits: impl Fn(&ActionInfo) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        choose: impl Fn(&mut Self, &ActionInfo, &mut Context<Self>) + 'static,
    ) {
        self.close_popups(window, cx);
        let actions = self.actions.iter();
        let goals = actions
            .filter(|info| info.places.contains(&place) && fits(info))
            .filter(|info| !toggles::is_toggle_action(info))
            .map(|info| Goal::Action {
                icon: self.icons.get(&info.icon),
                info: Rc::new(info.clone()),
            });
        let goals = goals.collect();
        let quick = cx.new(|cx| Quick::new(goals, title, window, cx));
        self.popup = vec![cx.subscribe_in(
            &quick,
            window,
            move |this, _, goal: &Option<Goal>, window, cx| {
                this.close_popups(window, cx);
                if let Some(Goal::Action { info, .. }) = goal {
                    choose(this, info, cx);
                }
                cx.notify();
            },
        )];
        self.quick = Some(quick);
        cx.notify();
    }

    /// One row for each gesture.
    pub(super) fn gestures(
        &self,
        item: &Item,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let (gestures, itself): (&[Gesture], _) = match self.selected.as_slice() {
            [Spot::Dial(_)] => (&OF_DIAL, "The action itself"),
            [Spot::Widget(_)] => (
                &[
                    Gesture::Press,
                    Gesture::PressTwice,
                    Gesture::Turn,
                    Gesture::TurnPressed,
                    Gesture::Tap,
                    Gesture::Swipe,
                ],
                "The widget itself",
            ),
            [Spot::Key(_)] if has_linked_dial(item) => (&OF_DIAL, "The action itself"),
            // Its press is the action itself.
            [Spot::Key(_)] => (&[Gesture::PressTwice], "The action itself"),
            _ => return None,
        };
        let is_key = matches!(self.selected.as_slice(), [Spot::Key(_)]);
        let widget = self.chosen_widget();
        let has_dial = widget.is_none_or(|widget| !widget.dials.is_empty());
        let shown = gestures.iter().filter(|gesture| {
            has_dial || !needs_dial(**gesture) || item.extras_for(**gesture).next().is_some()
        });
        let rows: Vec<_> = shown
            .map(|gesture| self.gesture(item, *gesture, itself, theme, window, cx))
            .collect();
        let link = widget.filter(|_| !has_dial && self.shape.dials > 0);
        let link = link.map(|widget| {
            let id = widget.item.id.clone();
            let dials = (0..self.shape.dials).map(|dial| {
                let id = id.clone();
                segment(format!("{}", dial + 1), false, theme).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.document
                            .change_page(None, |page| strip::toggle_link(page, &id, dial));
                        this.changed(cx);
                    },
                ))
            });
            let dials: Vec<_> = dials.collect();
            row("Press, turn", "", theme)
                .child(div().text_color(theme.muted).child("Link a dial first:"))
                .child(segments("first dial", theme).children(dials))
        });
        let what = if widget.is_some() { "widget" } else { "action" };
        let note = if is_key && has_linked_dial(item) {
            "For the linked dial. The key itself keeps its action, but a double press is the same \
             on both."
                .to_string()
        } else {
            format!("An action here replaces what the {what} does itself.")
        };
        Some(
            div()
                .debug_selector(|| "gestures".into())
                .max_w(px(620.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .pb(px(2.))
                        .child(heading("Own actions").text_size(px(13.)))
                        .child(div().text_size(px(12.)).text_color(theme.muted).child(note)),
                )
                .children(link)
                .children(rows),
        )
    }

    /// Whether the action itself has something for a double press here.
    pub(super) fn takes_two(&self, item: &Item) -> bool {
        let deck = self.status.as_ref().and_then(|status| status.deck.as_ref());
        let of = self.info(&item.action).zip(deck);
        of.is_some_and(|(info, deck)| info.takes_two(&item.settings, deck))
    }

    fn gesture(
        &self,
        item: &Item,
        gesture: Gesture,
        itself: &'static str,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let name = name_of_gesture(gesture);
        let extras: Vec<_> = item.extras_for(gesture).collect();
        let count = extras.len();
        let turns_pressed = self
            .info(&item.action)
            .is_some_and(|info| info.turns_pressed);
        let takes_two = self.takes_two(item);
        let itself = match gesture {
            Gesture::TurnPressed if !turns_pressed => "The same as Turn",
            Gesture::PressTwice if !takes_two => "The same as two presses",
            _ => itself,
        };
        let slower = (gesture == Gesture::PressTwice && (count > 0 || takes_two)).then(|| {
            div()
                .debug_selector(|| "slower press".into())
                .text_size(px(12.))
                .text_color(theme.muted)
                .child("A single press then takes a quarter of a second longer")
        });
        let has_both = turns_pressed || item.extras_for(Gesture::TurnPressed).next().is_some();
        let late = (gesture == Gesture::Press && count > 0 && has_both).then(|| {
            div()
                .debug_selector(|| "late press".into())
                .text_size(px(12.))
                .text_color(theme.muted)
                .child("When you release the dial, but not after a turn")
        });
        let entries: Vec<_> = extras
            .into_iter()
            .enumerate()
            .map(|(ix, extra)| self.extra(extra, (ix, count), false, theme, window, cx))
            .collect();
        let add = tool(format!("add {name}"), Icon::Plus, theme)
            .tooltip(tip(format!("Add an action for {}", name.to_lowercase())))
            .on_click(cx.listener(move |this, _, window, cx| this.find_extra(gesture, window, cx)));
        let content = if entries.is_empty() {
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(add)
                        .child(div().pl(px(4.)).text_color(theme.muted).child(itself)),
                )
                .children(slower)
        } else {
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(4.))
                .children(entries)
                .children(late)
                .children(slower)
                .child(add)
        };
        self.part_row(name, content, theme, cx, move |this, info, cx| {
            this.add_extra(gesture, info, cx);
        })
    }

    /// A line of actions that takes dragged ones too.
    pub(super) fn part_row(
        &self,
        name: &'static str,
        content: Div,
        theme: Theme,
        cx: &mut Context<Self>,
        add: impl Fn(&mut Self, &ActionInfo, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        div()
            .id(name)
            .debug_selector(|| format!("gesture {name}"))
            // Something dragged here colors the border, which must not move anything.
            .mx(px(-7.))
            .px(px(6.))
            .py(px(2.))
            .rounded(px(9.))
            .border_1()
            .border_color(theme.panel.alpha(0.))
            .flex()
            .gap(px(8.))
            .child(
                div()
                    .w(px(LABEL))
                    .h(px(ROW))
                    .flex()
                    .flex_none()
                    .items_center()
                    .text_color(theme.muted)
                    .child(name),
            )
            .child(content.flex_1().min_w_0())
            .drag_over::<Dragged>(move |style, dragged, _, _| match dragged {
                Dragged::Action(info) if info.places.contains(&Place::Dial) => target(style, theme),
                _ => style,
            })
            .on_drop(cx.listener(move |this, dragged: &Dragged, _, cx| {
                cx.stop_propagation();
                if let Dragged::Action(info) = dragged {
                    add(this, info, cx);
                }
            }))
    }

    /// `is_button`: it is in the menu of the widget, with a look of its own.
    pub(super) fn extra(
        &self,
        extra: &Item,
        (ix, count): (usize, usize),
        is_button: bool,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = extra.id.clone();
        let info = self.info(&extra.action);
        let has_settings = is_button
            || info.is_some_and(|info| !info.fields.is_empty() || info.settings_page.is_some());
        let is_open = has_settings && self.open_extra.as_ref() == Some(&id);
        let shift = |down: bool| {
            let (icon, text) = if down {
                (Icon::ArrowDown, "Move down")
            } else {
                (Icon::ArrowUp, "Move up")
            };
            let id = id.clone();
            tool(format!("{text} {id}"), icon, theme)
                .tooltip(tip(text))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change_extras(
                        |extras| {
                            if let Some((one, other)) = neighbor(extras, &id, down) {
                                extras.swap(one, other);
                            }
                        },
                        cx,
                    );
                }))
        };
        let up = (ix > 0).then(|| shift(false));
        let down = (ix + 1 < count).then(|| shift(true));
        let (opened, removed) = (id.clone(), id.clone());
        let remove = tool(format!("remove {id}"), Icon::X, theme)
            .tooltip(tip("Remove"))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.remove_part(&removed, cx);
            }));
        let color = if info.is_some() {
            theme.text
        } else {
            theme.danger
        };
        let name = div()
            .id(SharedString::from(format!("extra {id}")))
            .debug_selector(|| format!("extra {}", self.name_of(extra)))
            .flex_1()
            .min_w_0()
            .h(px(ROW))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(8.))
            .bg(theme.hover)
            .child(self.icon_of(extra)(16., color))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(color)
                    .child(self.name_of(extra)),
            );
        let name = if has_settings {
            let name = name
                .child(chevron("open", is_open, 11., theme.muted))
                .cursor_pointer()
                .hover(|name| name.bg(theme.track))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.document.end_field();
                    this.open_extra = (!is_open).then(|| opened.clone());
                    cx.notify();
                }));
            keyboard(name, theme)
        } else {
            name
        };
        let settings = is_open.then(|| {
            let look = is_button.then(|| self.button_look(extra, theme, window, cx));
            let plain = self.own_fields(extra, Some(&id), false, theme, window, cx);
            let advanced = self.own_fields(extra, Some(&id), true, theme, window, cx);
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .py(px(6.))
                .pl(px(10.))
                .children(look)
                .child(plain)
                .child(advanced)
        });
        div()
            .id(SharedString::from(id.clone()))
            .w_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .gap(px(4.))
                    .child(name)
                    .children(up)
                    .children(down)
                    .child(remove),
            )
            .children(settings)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spot::tests::item;

    #[test]
    fn moves_among_the_same_gesture() {
        let extra = |id: &str, when| Extra {
            when,
            item: item(id),
        };
        let extras = [
            extra("a", Gesture::Press),
            extra("b", Gesture::Turn),
            extra("c", Gesture::Press),
        ];
        assert_eq!(neighbor(&extras, "a", true), Some((0, 2)));
        assert_eq!(neighbor(&extras, "c", false), Some((2, 0)));
        assert_eq!(neighbor(&extras, "b", true), None);
        assert_eq!(neighbor(&extras, "a", false), None);
    }
}
