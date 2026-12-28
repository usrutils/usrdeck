// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A place with two states, off and on. A press runs the action and changes the state.

use std::rc::Rc;

use gpui::{ClickEvent, Div, div, rgb};
use usrdeck_core::block::{Block, Branch};
use usrdeck_core::draw::{ACCENT, GREEN};
use usrdeck_core::show::{Runs, Show, Slide};

use super::blocks::{Choose, new_test};
use super::inspector::{row, tool};
use super::slideshow::spaces;
use super::*;
use crate::icon::Icon;
use crate::menu::Item as Entry;
use crate::theme::Theme;
use crate::toggle;
use crate::widgets::{heading, keyboard, segment, segments, tip};

/// Not an action of the daemon: it makes a toggle of the place.
const TOGGLE: &str = "toggle";
const SAME_STEP: &str = "make a toggle";

pub(super) fn is_toggle_action(action: &ActionInfo) -> bool {
    action.id == TOGGLE
}

pub(super) fn toggle_action() -> ActionInfo {
    ActionInfo {
        id: TOGGLE.into(),
        name: "Toggle".into(),
        note:
            "Two states, off and on, with a picture for each. A press runs an action and changes \
               the state"
                .into(),
        icon: "ph-bold:toggle-right".into(),
        ..only_a_look()
    }
}

impl Editor {
    fn chosen_toggle(&self) -> Option<&Show> {
        self.chosen_show().filter(|show| toggle::is_toggle(show))
    }

    pub(super) fn can_toggle(&self) -> bool {
        let on_deck = matches!(
            self.selected.as_slice(),
            [Spot::Key(_) | Spot::Widget(_) | Spot::Gap(_)]
        );
        on_deck && !self.has_show() && !self.has_block()
    }

    /// An empty place gets something without an action first.
    pub(super) fn add_toggle(&mut self, spot: Spot, cx: &mut Context<Self>) {
        if self.item(&spot).is_none() {
            let (strip, look) = (self.shape.strip, only_a_look());
            let item = new_item(&look);
            let new = self.document.change_page(Some(SAME_STEP), |page| {
                spot::put(page, strip, &spot, item, look.width)
            });
            self.after_put(new.flatten().into_iter().collect(), cx);
        } else if self.selected != [spot.clone()] {
            self.select(vec![spot], cx);
        }
        self.make_toggle(cx);
    }

    pub(super) fn make_toggle(&mut self, cx: &mut Context<Self>) {
        let [spot] = self.selected.as_slice() else {
            return;
        };
        if self.item(spot).is_none() {
            return self.add_toggle(spot.clone(), cx);
        }
        let Some(page) = self.document.page() else {
            return;
        };
        let (keys, stretch) = spaces(page, self.shape, &self.selected);
        if let Some(problem) = self.why_no_show(page, &keys, stretch) {
            return self.tell_problem(problem, cx);
        }
        let ids: Vec<String> = self.items().map(|item| item.id.clone()).collect();
        let open = page.id.clone();
        self.document.change_profile(Some(SAME_STEP), |profile| {
            let mut pages = profile.pages.iter_mut();
            let Some(page) = pages.find(|page| page.id == open) else {
                return;
            };
            let mut slide = Slide::default();
            for key in &keys {
                slide
                    .keys
                    .extend(page.keys.remove(key).map(|item| (*key, item)));
            }
            let widgets = page.strip.drain(..);
            (slide.strip, page.strip) = widgets.partition(|widget| ids.contains(&widget.item.id));
            let name = format!("Toggle {}", page.shows.len() + 1);
            page.shows.push(Show {
                name,
                // An item can cover more keys than its own.
                keys: keys.clone(),
                ..Show::toggle(slide, spot::new_id)
            });
        });
        self.document.end_field();
        self.changed(cx);
    }

    /// Two actions from now on, or the one of the open state for both.
    fn set_apart(&mut self, is_apart: bool, cx: &mut Context<Self>) {
        let Some(show) = self.chosen_toggle() else {
            return;
        };
        let (id, open) = (show.id.clone(), self.slide_of(show));
        self.document.set_apart(&id, is_apart);
        if !is_apart {
            self.document
                .change_show(None, &id, |show| toggle::copy_to_other(show, open));
        }
        self.changed(cx);
    }

    /// "On" is shown while the condition is true, "off" otherwise.
    pub(super) fn let_condition_decide(&mut self, kind: &str, cx: &mut Context<Self>) {
        let Some(id) = self.chosen_toggle().map(|show| show.id.clone()) else {
            return;
        };
        let block = spot::new_id();
        let when = new_test(kind);
        self.document.change_raw_page(|page| {
            let Some(ix) = page.shows.iter().position(|show| show.id == id) else {
                return;
            };
            let show = page.shows.remove(ix);
            let mut branches = show.slides.into_iter().map(|slide| Branch {
                id: spot::new_id(),
                keys: slide.keys,
                strip: slide.strip,
                ..Branch::default()
            });
            let (off, on) = (branches.next(), branches.next());
            let on = on.map(|on| Branch {
                when: Some(when),
                ..on
            });
            page.blocks.push(Block {
                id: block.clone(),
                keys: show.keys,
                strip: show.strip,
                branches: on.into_iter().chain(off).collect(),
                ..Block::default()
            });
        });
        self.go_to_branch(&block, Some(0), cx);
    }

    fn toggle_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        let choose: Choose = Rc::new(|this, kind, cx| this.let_condition_decide(kind, cx));
        let conditions = Self::entries_of(&self.conditions, &this, &choose, "");
        let items = vec![
            Entry::submenu("Let a condition decide", conditions).icon(Icon::ArrowsSplit),
            Entry::Separator,
            Entry::action("End toggle, keep this state", move |_, cx| {
                this.update(cx, |this, cx| this.end_show(cx));
            })
            .icon(Icon::X),
        ];
        self.show_menu(items, at, window, cx);
    }

    /// The icon and the title in a small key. The deck draws more, but only the open state.
    fn state_face(&self, item: Option<&Item>, looks_alike: bool, theme: Theme) -> Div {
        let face = div()
            .size(px(64.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(4.))
            .rounded(px(8.))
            .overflow_hidden()
            .bg(rgb(0x000000));
        let Some(item) = item else {
            return face;
        };
        let look = &item.look;
        // The one of the deck, which is not always that of the window.
        let daemon = self
            .daemon
            .as_ref()
            .and_then(|daemon| daemon.accent.as_deref());
        let accent = look.accent.as_deref().or(daemon).unwrap_or(GREEN);
        let accent = theme::color(accent).unwrap_or(theme.accent);
        let own = |color: &Option<String>| match color.as_deref() {
            Some(ACCENT) => Some(accent),
            color => color.and_then(theme::color),
        };
        let color = if looks_alike {
            accent
        } else {
            own(&look.color).unwrap_or(rgb(0xf2f2f2))
        };
        let title = look.title.clone().filter(|_| !look.hide_title);
        face.when_some(own(&look.background), |face, color| face.bg(color))
            .child(self.icon_of(item)(
                26.,
                own(&look.icon_color).unwrap_or(color),
            ))
            .children(title.map(|title| {
                div()
                    .max_w_full()
                    .px(px(4.))
                    .truncate()
                    .text_size(px(11.))
                    .text_color(color)
                    .child(title)
            }))
    }

    pub(super) fn toggle_bar(&self, show: &Show, theme: Theme, cx: &mut Context<Self>) -> Div {
        let open = self.slide_of(show);
        let first = |index: usize| show.slide(index).and_then(|slide| slide.items().next());
        let looks_alike = first(0).map(|item| &item.look) == first(1).map(|item| &item.look);
        let states = [(0, "Off"), (1, "On")].map(|(index, name)| {
            let is_open = index == open;
            let state = div()
                .id(name)
                .debug_selector(|| format!("state {name}"))
                .p(px(6.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.))
                .rounded(px(10.))
                .cursor_pointer()
                .map(|state| {
                    if is_open {
                        state.bg(theme.selected)
                    } else {
                        state
                            .text_color(theme.muted)
                            .hover(|state| state.bg(theme.hover).text_color(theme.text))
                    }
                })
                .child(self.state_face(first(index), looks_alike && index == 1, theme))
                .child(name)
                .on_click(cx.listener(move |this, _, _, cx| this.go_to_slide(index, cx)));
            keyboard(state, theme)
        });
        let hint = if looks_alike {
            "On has the accent color until you change how it looks."
        } else if open == 0 {
            "Below is what Off looks like."
        } else {
            "Below is what On looks like."
        };
        let is_apart = !toggle::does_one_thing(show) || self.document.is_apart(&show.id);
        let actions =
            [(false, "The same for both"), (true, "One for each")].map(|(apart, name)| {
                segment(name, apart == is_apart, theme)
                    .debug_selector(|| format!("toggle {name}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if apart != is_apart {
                            this.set_apart(apart, cx);
                        }
                    }))
            });
        let presses = [
            (Runs::Short, "Changes the state"),
            (Runs::Held, "Holds the action"),
        ]
        .map(|(runs, name)| {
            segment(name, show.runs == runs, theme)
                .debug_selector(|| format!("toggle {name}"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.document.end_field();
                    this.change_show("runs", |show| show.runs = runs, cx);
                }))
        });
        let note =
            |text: &'static str| div().text_size(px(12.)).text_color(theme.muted).child(text);
        let has_menu = first(open).is_some_and(|item| item.menu.is_some());
        let long = match show.runs {
            _ if has_menu => "On the strip, a long touch opens the menu of the widget.",
            Runs::Held => "For a shortcut that has to stay down as long as the key.",
            _ => "Hold it for this when the picture is wrong. Nothing runs then.",
        };
        let menu = tool("toggle menu", Icon::DotsThree, theme)
            .tooltip(tip("Change this toggle"))
            .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                this.toggle_menu(event.position(), window, cx);
            }));
        div()
            .debug_selector(|| "toggle bar".into())
            .pb(px(14.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(heading("Toggle").text_size(px(13.)))
                    .child(div().ml_auto().child(menu)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(4.))
                    .children(states)
                    .child(note(hint).pl(px(12.))),
            )
            .child(
                row("Action", "", theme).child(segments("toggle actions", theme).children(actions)),
            )
            .child(
                row("Long press", "", theme)
                    .child(segments("toggle press", theme).children(presses)),
            )
            .child(note(long))
    }
}
