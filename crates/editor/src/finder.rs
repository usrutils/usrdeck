// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The open box of a choice that a plugin searches for, such as a place. It lies over the closed
//! box, with the results directly below or above.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    Anchor, Animation, AnimationExt, AnyElement, Bounds, Context, Div, Entity, EventEmitter,
    FocusHandle, Focusable, FontWeight, HighlightStyle, KeyDownEvent, MouseButton, Pixels,
    ScrollHandle, SharedString, StyledText, Subscription, Task, Transformation, Window, anchored,
    deferred, div, percentage, prelude::*, px,
};
use serde_json::Value;
use usrdeck_core::action::{Choice, Found};

use crate::editor::value_text;
use crate::icon::Icon;
use crate::input::{Input, InputEvent};
use crate::motion::fade_in;
use crate::pack::Drawn;
use crate::theme::{SANS, Theme};
use crate::widgets::{button, keyboard};

/// Without a new letter, until it is searched for.
pub const PAUSE: Duration = Duration::from_millis(350);
/// An answer that comes sooner needs no loader, which would only flicker.
const LATE: Duration = Duration::from_millis(200);
const FEWEST_LETTERS: usize = 2;
const WIDTH: f32 = 320.;
const BOX: f32 = 32.;
/// A name with a line below it.
const ROW: f32 = 44.;
const LOW_ROW: f32 = 32.;
/// Half a row shows that there are more.
const VISIBLE: f32 = 5.5;
/// What the lines below the list can need.
const FOOT: f32 = 66.;

/// What it is for.
pub struct About {
    pub icon: Drawn,
    pub placeholder: SharedString,
    /// Before those that the plugin suggests, such as "As in the plugin".
    pub usual: Vec<Choice>,
    /// What is chosen now.
    pub current: Value,
    /// Where the options come from.
    pub credit: SharedString,
    /// The text and the address.
    pub help: Option<(SharedString, String)>,
    /// Of the closed box, in the window.
    pub place: Rc<Cell<Bounds<Pixels>>>,
}

pub enum Finding {
    /// Search for this. The answer goes to `answer`, with the number.
    Ask(u64, String),
    Choose(Choice),
    /// The old one stays.
    Close(Next),
}

/// Where the keyboard goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    Box,
    /// To the control after the box, or before it.
    After,
    Before,
    /// Something else has it already.
    Elsewhere,
}

pub struct Finder {
    about: About,
    input: Entity<Input>,
    /// At the last look. The field also reports movements of the cursor.
    text: String,
    found: Found,
    /// The text that `found` belongs to.
    found_for: String,
    marked: usize,
    /// It was marked with the arrow keys, not only because it is the first or below the mouse.
    is_moved: bool,
    is_searching: bool,
    is_late: bool,
    /// Enter came before the answer.
    takes_first: bool,
    /// Older answers are of no use.
    number: u64,
    pause: Option<Task<()>>,
    late: Option<Task<()>>,
    scroll: ScrollHandle,
    /// The link to the guide.
    help: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<Finding> for Finder {}

/// Where in `label` the typed text is, whatever its case.
fn typed_part(label: &str, text: &str) -> Option<Range<usize>> {
    let text: Vec<char> = text.trim().chars().flat_map(char::to_lowercase).collect();
    if text.is_empty() {
        return None;
    }
    let starts = label.char_indices().map(|(start, _)| start);
    starts.into_iter().find_map(|start| {
        let mut wanted = text.iter();
        for (at, letter) in label[start..].char_indices() {
            for lower in letter.to_lowercase() {
                match wanted.next() {
                    Some(own) if *own == lower => {}
                    _ => return None,
                }
            }
            if wanted.len() == 0 {
                return Some(start..start + at + letter.len_utf8());
            }
        }
        None
    })
}

impl Finder {
    /// `number` starts the numbers of its searches.
    pub fn new(
        about: About,
        text: String,
        number: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| Input::new(text.clone(), about.placeholder.clone(), cx));
        window.focus(&input.focus_handle(cx), cx);
        let subscriptions = [
            cx.observe(&input, |this, input, cx| {
                let text = input.read(cx).text().to_string();
                if text != this.text {
                    this.text = text;
                    this.typed(PAUSE, cx);
                }
            }),
            cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
                InputEvent::Down => this.mark(this.marked + 1, cx),
                InputEvent::Up => this.mark(this.marked.saturating_sub(1), cx),
                InputEvent::Submit => this.submit(cx),
                InputEvent::Cancel => cx.emit(Finding::Close(Next::Box)),
                InputEvent::Leave if this.help.is_focused(window) => {}
                InputEvent::Leave => cx.emit(Finding::Close(Next::Elsewhere)),
            }),
        ];
        let mut this = Self {
            about,
            input,
            text,
            found: Found::default(),
            found_for: String::new(),
            marked: 0,
            is_moved: false,
            is_searching: false,
            is_late: false,
            takes_first: false,
            number,
            pause: None,
            late: None,
            scroll: ScrollHandle::new(),
            help: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        // Whoever made it does not listen yet.
        this.typed(Duration::ZERO, cx);
        this
    }

    #[cfg(test)]
    pub fn number(&self) -> u64 {
        self.number
    }

    #[cfg(all(test, target_os = "linux"))]
    pub fn type_text(&mut self, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        let text = text.to_string();
        self.input.update(cx, |input, cx| input.set_text(text, cx));
    }

    pub fn select_text(&self, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.select_all_text(cx));
    }

    fn typed(&mut self, pause: Duration, cx: &mut Context<Self>) {
        self.number += 1;
        self.takes_first = false;
        self.is_moved = false;
        self.marked = 0;
        let letters = self.text.trim().chars().count();
        if letters > 0 && letters < FEWEST_LETTERS {
            self.stop();
            self.found = Found {
                note: "Type one more letter to search".into(),
                ..Found::default()
            };
            self.found_for.clone_from(&self.text);
            return cx.notify();
        }
        let pause = if letters == 0 { Duration::ZERO } else { pause };
        if !self.is_searching {
            self.is_searching = true;
            self.late = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(LATE).await;
                this.update(cx, |this, cx| {
                    this.is_late = true;
                    cx.notify();
                })
                .ok();
            }));
        }
        self.pause = Some(cx.spawn(async move |this, cx| {
            if !pause.is_zero() {
                cx.background_executor().timer(pause).await;
            }
            this.update(cx, |this, cx| this.ask(cx)).ok();
        }));
        cx.notify();
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        self.pause = None;
        cx.emit(Finding::Ask(self.number, self.text.trim().to_string()));
    }

    fn stop(&mut self) {
        (self.pause, self.late) = (None, None);
        (self.is_searching, self.is_late) = (false, false);
    }

    /// Asks again for what still has no answer, for example because the connection was lost.
    pub fn ask_again(&mut self, cx: &mut Context<Self>) {
        if self.is_searching && self.pause.is_none() {
            self.typed(Duration::ZERO, cx);
        }
    }

    pub fn answer(&mut self, number: u64, mut found: Found, cx: &mut Context<Self>) {
        if number != self.number || !self.is_searching {
            return;
        }
        self.stop();
        self.marked = 0;
        if self.text.trim().is_empty() {
            let usual = self.about.usual.iter().cloned();
            let own = std::mem::take(&mut found.options).into_iter();
            found.options = usual.chain(own).collect();
            self.marked = self.current(&found).unwrap_or(0);
        }
        self.found = found;
        self.found_for.clone_from(&self.text);
        self.is_moved = false;
        self.scroll.scroll_to_item(self.marked);
        if std::mem::take(&mut self.takes_first)
            && let Some(one) = self.found.only()
        {
            cx.emit(Finding::Choose(one.clone()));
        }
        cx.notify();
    }

    fn current(&self, found: &Found) -> Option<usize> {
        let mut options = found.options.iter();
        options.position(|one| one.value == self.about.current)
    }

    fn mark(&mut self, row: usize, cx: &mut Context<Self>) {
        self.marked = row.min(self.found.options.len().saturating_sub(1));
        self.is_moved = true;
        self.scroll.scroll_to_item(self.marked);
        cx.notify();
    }

    fn choose(&mut self, row: usize, cx: &mut Context<Self>) {
        if let Some(one) = self.found.options.get(row) {
            cx.emit(Finding::Choose(one.clone()));
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        // What is on the list belongs to an older text as long as it searches.
        if !self.is_searching || self.is_moved {
            if self.found.options.is_empty() && self.found.problem.is_some() {
                return self.typed(Duration::ZERO, cx);
            }
            // Opening the box and Enter alone changes nothing.
            let is_untouched = self.text.trim().is_empty() && !self.is_moved;
            if is_untouched && !value_text(&self.about.current).is_empty() {
                return cx.emit(Finding::Close(Next::Box));
            }
            return self.choose(self.marked, cx);
        }
        self.takes_first = !self.text.trim().is_empty();
        if self.pause.is_some() {
            self.ask(cx);
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let is_back = keystroke.modifiers.shift;
        let on_help = self.help.is_focused(window);
        match keystroke.key.as_str() {
            "tab" if keystroke.modifiers.control => return,
            "tab" if on_help && is_back => window.focus(&self.input.focus_handle(cx), cx),
            "tab" if !on_help && !is_back && self.has_help() => window.focus(&self.help, cx),
            "tab" if is_back => cx.emit(Finding::Close(Next::Before)),
            "tab" => cx.emit(Finding::Close(Next::After)),
            "escape" if on_help => cx.emit(Finding::Close(Next::Box)),
            _ => return,
        }
        cx.stop_propagation();
        window.prevent_default();
    }

    fn row(&self, row: usize, one: &Choice, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let is_marked = row == self.marked;
        let bold = HighlightStyle {
            font_weight: Some(FontWeight::BOLD),
            ..HighlightStyle::default()
        };
        let part = typed_part(&one.label, &self.found_for);
        let name =
            StyledText::new(one.label.clone()).with_highlights(part.map(|part| (part, bold)));
        let note = (!one.note.is_empty()).then(|| {
            div()
                .truncate()
                .text_size(px(12.))
                .text_color(theme.muted)
                .child(SharedString::from(one.note.clone()))
        });
        let is_current = one.value == self.about.current;
        let check = is_current.then(|| Icon::Check.draw(12., theme.accent));
        div()
            .id(("found", row))
            .debug_selector(|| format!("found {row}"))
            .h(px(if note.is_some() { ROW } else { LOW_ROW }))
            .px(px(5.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .rounded(px(6.))
            .cursor_pointer()
            .when(is_marked, |line| line.bg(theme.hover))
            // The names stand below the typed text.
            .child(div().w(px(14.)).flex_none().children(check))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(div().truncate().child(name))
                    .children(note),
            )
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.marked != row {
                    (this.marked, this.is_moved) = (row, false);
                    cx.notify();
                }
            }))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(cx.listener(move |this, _, _, cx| this.choose(row, cx)))
            .into_any_element()
    }

    /// What there is instead of results.
    fn message(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
        let line = div()
            .min_h(px(LOW_ROW))
            .px(px(5.))
            .py(px(6.))
            .flex()
            .items_center()
            .gap(px(8.))
            .text_color(theme.muted);
        if self.is_searching {
            return line.when(self.is_late, |line| {
                line.child(loader(theme)).child("Searching…")
            });
        }
        if let Some(problem) = self.found.problem.clone() {
            let again = button("Try again", theme)
                .h(px(28.))
                .px(px(10.))
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(cx.listener(|this, _, _, cx| this.typed(Duration::ZERO, cx)));
            return line
                .debug_selector(|| "find problem".into())
                .child(Icon::Warning.draw(14., theme.danger))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(theme.text)
                        .child(SharedString::from(problem)),
                )
                .child(keyboard(again, theme));
        }
        let note = match &*self.found.note {
            "" if self.text.trim().is_empty() => "Type to search",
            "" => "Nothing was found",
            note => note,
        };
        let note = SharedString::from(note.to_string());
        line.debug_selector(|| "find note".into())
            .child(div().flex_1().min_w_0().child(note))
    }

    /// Results need no help.
    fn has_help(&self) -> bool {
        let is_stuck = self.found.options.is_empty() && !self.is_searching;
        self.about.help.is_some() && (self.text.trim().is_empty() || is_stuck)
    }

    fn foot(&self, theme: Theme) -> Option<Div> {
        let help = self.about.help.clone().filter(|_| self.has_help());
        let help = help.map(|(text, address)| {
            crate::editor::web_link("find help", text, address, theme)
                .bg(theme.raised)
                .track_focus(&self.help)
        });
        let credit = self.about.credit.clone();
        if credit.is_empty() && help.is_none() {
            return None;
        }
        let credit =
            (!credit.is_empty()).then(|| div().max_w_full().px(px(6.)).truncate().child(credit));
        Some(
            div()
                .px(px(4.))
                .py(px(7.))
                .flex()
                .flex_col()
                .items_start()
                .gap(px(3.))
                .text_size(px(12.))
                .text_color(theme.muted)
                .children(credit)
                .children(help),
        )
    }
}

/// Turns as long as it is drawn, and stands still when animations are off.
pub fn loader(theme: Theme) -> impl IntoElement {
    let turn = Animation::new(Duration::from_millis(900)).repeat();
    let icon = Icon::CircleNotch.draw(14., theme.accent);
    icon.with_animation("loader", turn, |icon, part| {
        icon.with_transformation(Transformation::rotate(percentage(part)))
    })
}

impl Render for Finder {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window);
        let options = self.found.options.iter().enumerate();
        let rows: Vec<_> = options
            .map(|(row, one)| self.row(row, one, theme, cx))
            .collect();
        let is_empty = rows.is_empty();

        let inset = window.client_inset().unwrap_or_default() + px(8.);
        let place = self.about.place.get();
        let size = window.viewport_size();
        let above = place.top() - inset;
        let below = size.height - inset - place.bottom();
        // It does not depend on the results, or it would jump while somebody types.
        let is_up = below < px(ROW * 4. + FOOT) && above > below;
        let room = if is_up { above } else { below };
        let most = (room - px(FOOT)).clamp(px(ROW * 1.5), px(ROW * VISIBLE + 5.));
        let width = place.size.width.max(px(WIDTH));
        let width = width.min(size.width - inset * 2.);

        // Old results stay until there are new ones, so the list does not flicker.
        let searches = (self.is_late && !is_empty).then(|| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .text_size(px(12.))
                .text_color(theme.muted)
                .child(loader(theme))
                .child("Searching…")
        });
        let line = div()
            .h(px(BOX - 1.))
            .px(px(10.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .cursor_text()
            .child((self.about.icon)(14., theme.muted))
            .child(self.input.clone())
            .children(searches);
        let list = div()
            .id("found")
            .debug_selector(|| "found".into())
            .max_h(most)
            .p(px(5.))
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(rows)
            .when(is_empty, |list| list.child(self.message(theme, cx)));
        let between = || {
            div()
                .h(px(1.))
                .flex_none()
                .bg(theme.border)
                .into_any_element()
        };
        let line = line.into_any_element();
        let list = list.into_any_element();
        let foot = self.foot(theme).map(IntoElement::into_any_element);
        let mut parts = Vec::new();
        if is_up {
            // The text stays where the box is, and the list touches it.
            parts.extend(foot.map(|foot| [foot, between()]).into_iter().flatten());
            parts.extend([list, between(), line]);
        } else {
            parts.extend([line, between(), list]);
            parts.extend(foot.map(|foot| [between(), foot]).into_iter().flatten());
        }
        let card = div()
            .id("finder")
            .debug_selector(|| "finder".into())
            .occlude()
            .on_key_down(cx.listener(Self::key_down))
            .w(width)
            .flex()
            .flex_col()
            .rounded(px(8.))
            .overflow_hidden()
            .bg(theme.raised)
            .border_1()
            .border_color(theme.accent)
            .shadow_lg()
            .font_family(SANS)
            .text_size(px(13.))
            .text_color(theme.text)
            .children(parts)
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(Finding::Close(Next::Elsewhere))));
        let (anchor, at) = if is_up {
            (Anchor::BottomLeft, place.bottom_left())
        } else {
            (Anchor::TopLeft, place.origin)
        };
        deferred(
            anchored()
                .anchor(anchor)
                .position(at)
                .snap_to_window_with_margin(inset)
                .child(fade_in(card, "finder in")),
        )
        .with_priority(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_typed_part_is_found_in_any_case() {
        assert_eq!(typed_part("Berlin", "BER"), Some(0..3));
        assert_eq!(typed_part("Neu Isenburg", "isen "), Some(4..8));
        assert_eq!(typed_part("Köln", "ÖL"), Some(1..4));
        assert_eq!(typed_part("İzmir", "zm"), Some(2..4));
        assert_eq!(typed_part("Berlin", "Bern"), None);
        assert_eq!(typed_part("Berlin", " "), None);
    }
}
