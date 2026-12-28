// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Several widgets that take turns in one place when somebody presses it: a slideshow of only this
//! place, without a time.

use gpui::{Div, div};
use usrdeck_core::model::{Gesture, Widget};
use usrdeck_core::show::{Show, Slide};

use super::slideshow::spaces;
use super::*;
use crate::theme::Theme;
use crate::widgets::{button, keyboard};

/// What changes a new one. A tap stays with a widget that has an own use for it.
fn changes_for(spot: &Spot, item: &Item, info: Option<&ActionInfo>) -> Vec<Gesture> {
    let uses_taps = item.menu.is_some()
        || item.extras_for(Gesture::Tap).next().is_some()
        || info.is_some_and(|info| info.menu.is_some());
    match spot {
        Spot::Widget(_) if !uses_taps => vec![Gesture::Press, Gesture::Tap],
        _ => vec![Gesture::Press],
    }
}

/// Presses of the item that the slideshow has now.
fn move_presses(item: &mut Item) {
    for extra in &mut item.extras {
        if extra.when == Gesture::Press {
            extra.when = Gesture::Tap;
        }
    }
}

impl Editor {
    /// Whether the slideshow has this place and no other.
    fn is_only_place(&self, show: &Show) -> bool {
        let Some(page) = self.document.page() else {
            return false;
        };
        let (keys, stretch) = spaces(page, self.shape, &self.selected);
        show.keys == keys && show.strip == stretch
    }

    /// Nothing changes when somebody closes the search without a choice.
    pub(super) fn find_another(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let [spot] = self.selected.as_slice() else {
            return;
        };
        let title = "Another widget for this place";
        self.find(spot.place(), title, window, cx, |this, info, cx| {
            this.add_another(info, cx);
        });
    }

    pub(super) fn add_another(&mut self, info: &ActionInfo, cx: &mut Context<Self>) {
        let (Some(page), [spot]) = (self.document.page(), self.selected.as_slice()) else {
            return;
        };
        let Some(first) = self.item(spot) else {
            return;
        };
        let mut slide = Slide::default();
        match spot {
            Spot::Key(key) => {
                let mut item = self.answered(info, new_item(info));
                if info.spans_keys {
                    item.size = first.size;
                }
                slide.keys.insert(*key, item);
            }
            Spot::Widget(id) => {
                let mut widgets = page.strip.iter();
                let Some(old) = widgets.find(|widget| widget.item.id == *id) else {
                    return;
                };
                slide.strip.push(Widget {
                    item: self.answered(info, hold_menu::new_widget(info)),
                    ..old.clone()
                });
            }
            _ => return,
        }
        if self.chosen_show().is_some() {
            return self.add_slides(vec![slide], cx);
        }
        let changes_on = changes_for(spot, first, self.info(&first.action));
        if self.make_show_with(None, changes_on, slide, cx) {
            self.go_to_slide(1, cx);
        }
    }

    /// The presses go on with a tap, because the slideshow has the others.
    fn move_presses_to_tap(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.only_item().map(|item| item.id.clone()) else {
            return;
        };
        self.document.change_page(None, |page| {
            if let Some(item) = page.find_mut(&id) {
                move_presses(item);
            }
        });
        self.changed(cx);
    }

    /// What a press does here instead of the action, and a button for one more widget.
    pub(super) fn turns(&self, item: &Item, theme: Theme, cx: &mut Context<Self>) -> Option<Div> {
        let [spot @ (Spot::Key(_) | Spot::Widget(_))] = self.selected.as_slice() else {
            return None;
        };
        let page = self.document.page()?;
        let show = self.chosen_show();
        if show.is_some_and(crate::toggle::is_toggle) {
            return None;
        }
        let problem = if show.is_some() {
            None
        } else {
            let (keys, stretch) = spaces(page, self.shape, &self.selected);
            self.why_no_show(page, &keys, stretch).map(|_| {
                if self.has_block() {
                    "This place has conditions, so it cannot have more widgets that change on a \
                     press."
                } else {
                    "This item is on all pages, so its place cannot have more widgets."
                }
            })
        };
        let add =
            (problem.is_none() && show.is_none_or(|show| self.is_only_place(show))).then(|| {
                keyboard(button("Add another widget here…", theme), theme)
                    .on_click(cx.listener(|this, _, window, cx| this.find_another(window, cx)))
            });
        let active = show.filter(|show| show.slides.len() > 1);
        let on = |gesture| active.is_some_and(|show| show.changes_on.contains(&gesture));
        let info = self.info(&item.action);
        let has_press = item.extras_for(Gesture::Press).next().is_some()
            || info.is_some_and(|info| !info.ignores_press);
        let is_widget = matches!(spot, Spot::Widget(_));
        let text = match (on(Gesture::Press), on(Gesture::Tap)) {
            _ if problem.is_some() => problem,
            (true, _) if !has_press => Some("A press changes the widget."),
            (true, false) if is_widget => Some(
                "A press changes the widget, so what its dial does on a press is not used. A tap \
                 on the strip still goes to the widget.",
            ),
            (true, true) if is_widget => Some(
                "A press or a tap changes the widget, so its own action for a press is not used. \
                 Hold a finger on the strip for that.",
            ),
            (true, _) => {
                Some("A press changes the widget, so its own action for a press is not used.")
            }
            (false, true) => Some("A tap changes the widget."),
            (false, false) if add.is_some() && show.is_none() => {
                Some("Then a press changes from one to the next.")
            }
            (false, false) => None,
        };
        let presses_twice =
            item.extras_for(Gesture::PressTwice).next().is_some() || self.takes_two(item);
        let twice = on(Gesture::Press) && presses_twice;
        let text = text.map(|text| match twice {
            true => format!("{text} A double press still goes to the widget."),
            false => text.to_string(),
        });
        if text.is_none() && add.is_none() {
            return None;
        }
        let has_extras = item.extras_for(Gesture::Press).next().is_some();
        let can_move = is_widget && on(Gesture::Press) && !on(Gesture::Tap) && has_extras;
        let to_tap = can_move.then(|| {
            keyboard(button("Use its press for a tap", theme), theme)
                .on_click(cx.listener(|this, _, _, cx| this.move_presses_to_tap(cx)))
        });
        Some(
            div()
                .debug_selector(|| "turns".into())
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(12.))
                .children(add)
                .children(to_tap)
                .children(text.map(|text| {
                    div()
                        .max_w(px(460.))
                        .text_size(px(12.))
                        .text_color(theme.muted)
                        .child(text)
                })),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spot::tests::item;
    use usrdeck_core::model::Extra;

    #[test]
    fn a_tap_stays_with_a_widget_that_needs_it() {
        let both = vec![Gesture::Press, Gesture::Tap];
        let press = vec![Gesture::Press];
        let widget = Spot::Widget("a".into());
        let mut one = item("a");
        assert_eq!(changes_for(&widget, &one, None), both);
        assert_eq!(changes_for(&Spot::Key(0), &one, None), press);
        one.extras.push(Extra {
            when: Gesture::Press,
            item: item("mute"),
        });
        assert_eq!(changes_for(&widget, &one, None), both);
        move_presses(&mut one);
        assert_eq!(changes_for(&widget, &one, None), press);
        one.extras.clear();
        one.menu = Some(Default::default());
        assert_eq!(changes_for(&widget, &one, None), press);
    }
}
