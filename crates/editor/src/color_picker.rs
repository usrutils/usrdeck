// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Chooses a color: brightness and strength in the square, the hue below it.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    Bounds, Context, EventEmitter, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, Pixels, Point, Rgba, SharedString, Window, anchored, black, canvas, deferred,
    div, linear_color_stop, linear_gradient, prelude::*, px, relative, rgb, white,
};

use crate::motion::drop_in;
use crate::theme::Theme;
use crate::widgets::{button, keyboard};

const WIDTH: f32 = 216.;
const SQUARE: f32 = 140.;
const HUE: f32 = 16.;

/// Clear on a black key, and clearly different from each other.
const PRESETS: [u32; 8] = [
    0xffffff, 0x3fd15f, 0x73baea, 0xbca1ed, 0xea91bc, 0xff7a6e, 0xec9c63, 0xdcc363,
];

pub enum Picked {
    /// `#rrggbb`, or none to leave it to the action.
    Color(Option<String>),
    Done,
}

/// Hue from 0 to 6, the other two from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hsv {
    hue: f32,
    strength: f32,
    light: f32,
}

impl Hsv {
    fn of(color: Rgba) -> Self {
        let (r, g, b) = (color.r, color.g, color.b);
        let max = r.max(g).max(b);
        let range = max - r.min(g).min(b);
        let hue = if range == 0. {
            0.
        } else if max == r {
            ((g - b) / range).rem_euclid(6.)
        } else if max == g {
            (b - r) / range + 2.
        } else {
            (r - g) / range + 4.
        };
        Self {
            hue,
            strength: if max == 0. { 0. } else { range / max },
            light: max,
        }
    }

    fn color(self) -> Rgba {
        let part = |shift: f32| {
            let k = (shift + self.hue).rem_euclid(6.);
            self.light * (1. - self.strength * k.min(4. - k).clamp(0., 1.))
        };
        Rgba {
            r: part(5.),
            g: part(3.),
            b: part(1.),
            a: 1.,
        }
    }

    fn text(self) -> String {
        let color = self.color();
        let byte = |part: f32| (part * 255.).round() as u8;
        format!(
            "#{:02x}{:02x}{:02x}",
            byte(color.r),
            byte(color.g),
            byte(color.b)
        )
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Held {
    Square,
    Hue,
}

pub struct ColorPicker {
    color: Hsv,
    at: Point<Pixels>,
    held: Option<Held>,
    square: Rc<Cell<Bounds<Pixels>>>,
    hue: Rc<Cell<Bounds<Pixels>>>,
    focus: FocusHandle,
    /// What a color of its own can be taken away for.
    automatic: SharedString,
}

impl EventEmitter<Picked> for ColorPicker {}

impl ColorPicker {
    pub fn new(
        current: Option<Rgba>,
        automatic: String,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            color: Hsv::of(current.unwrap_or(rgb(0xffffff))),
            at,
            held: None,
            square: Rc::default(),
            hue: Rc::default(),
            focus,
            automatic: automatic.into(),
        }
    }

    fn set(&mut self, color: Hsv, cx: &mut Context<Self>) {
        self.color = color;
        cx.emit(Picked::Color(Some(color.text())));
        cx.notify();
    }

    fn drag(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let part = |at: Pixels, start: Pixels, length: Pixels| {
            if length > px(0.) {
                ((at - start) / length).clamp(0., 1.)
            } else {
                0.
            }
        };
        let mut color = self.color;
        match self.held {
            Some(Held::Square) => {
                let area = self.square.get();
                color.strength = part(at.x, area.left(), area.size.width);
                color.light = 1. - part(at.y, area.top(), area.size.height);
            }
            Some(Held::Hue) => {
                let area = self.hue.get();
                color.hue = part(at.x, area.left(), area.size.width) * 5.999;
            }
            None => return,
        }
        self.set(color, cx);
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let mut color = self.color;
        let is_hue = event.keystroke.modifiers.shift;
        let step = |value: f32, by: f32| (value + by).clamp(0., 1.);
        match event.keystroke.key.as_str() {
            "left" if is_hue => color.hue = (color.hue - 0.1).rem_euclid(6.),
            "right" if is_hue => color.hue = (color.hue + 0.1).rem_euclid(6.),
            "left" => color.strength = step(color.strength, -0.04),
            "right" => color.strength = step(color.strength, 0.04),
            "up" => color.light = step(color.light, 0.04),
            "down" => color.light = step(color.light, -0.04),
            "enter" | "escape" => {
                cx.stop_propagation();
                return cx.emit(Picked::Done);
            }
            _ => return,
        }
        cx.stop_propagation();
        self.set(color, cx);
    }
}

impl Render for ColorPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window);
        let pure = |hue: f32| {
            Hsv {
                hue,
                strength: 1.,
                light: 1.,
            }
            .color()
        };
        let across = |from: gpui::Hsla, to: gpui::Hsla, angle: f32| {
            linear_gradient(
                angle,
                linear_color_stop(from, 0.),
                linear_color_stop(to, 1.),
            )
        };
        let grab = |held: Held| {
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                this.held = Some(held);
                this.drag(event.position, cx);
            })
        };
        let measure = |bounds: Rc<Cell<Bounds<Pixels>>>| {
            canvas(move |area, _, _| bounds.set(area), |_, _, _, _| {})
                .absolute()
                .size_full()
        };
        let knob = |size: f32, color: Rgba| {
            div()
                .absolute()
                .size(px(size))
                .ml(px(-size / 2.))
                .mt(px(-size / 2.))
                .rounded_full()
                .bg(color)
                .border_2()
                .border_color(white())
                .shadow_sm()
        };
        let layer = || div().absolute().inset_0().rounded(px(6.));
        let square = div()
            .id("square")
            .debug_selector(|| "color square".into())
            .relative()
            .w(px(WIDTH))
            .h(px(SQUARE))
            .rounded(px(6.))
            .bg(pure(self.color.hue))
            .child(measure(self.square.clone()))
            .child(layer().bg(across(white(), white().opacity(0.), 90.)))
            .child(layer().bg(across(black(), black().opacity(0.), 0.)))
            .child(
                knob(14., self.color.color())
                    .left(relative(self.color.strength))
                    .top(relative(1. - self.color.light)),
            )
            .on_mouse_down(MouseButton::Left, grab(Held::Square));
        let hues = (0..6).map(|part| {
            let (from, to) = (part as f32, part as f32 + 1.);
            div()
                .flex_1()
                .h_full()
                .when(part == 0, |hue| hue.rounded_l(px(4.)))
                .when(part == 5, |hue| hue.rounded_r(px(4.)))
                .bg(across(pure(from).into(), pure(to).into(), 90.))
        });
        let hue = div()
            .id("hue")
            .debug_selector(|| "color hue".into())
            .relative()
            .w(px(WIDTH))
            .h(px(HUE))
            .flex()
            .child(measure(self.hue.clone()))
            .children(hues)
            .child(
                knob(HUE, pure(self.color.hue))
                    .left(relative(self.color.hue / 6.))
                    .top(px(HUE / 2.)),
            )
            .on_mouse_down(MouseButton::Left, grab(Held::Hue));
        let presets = PRESETS.map(|preset| {
            let swatch = div()
                .id(preset as usize)
                .debug_selector(|| format!("preset {preset:06x}"))
                .size(px(20.))
                .rounded(px(4.))
                .bg(rgb(preset))
                .border_1()
                .border_color(theme.track)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set(Hsv::of(rgb(preset)), cx);
                }));
            keyboard(swatch, theme)
        });
        let card = div()
            .id("color picker")
            .debug_selector(|| "color picker".into())
            .occlude()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .rounded(px(10.))
            .bg(theme.raised)
            .border_1()
            .border_color(theme.border)
            .shadow_lg()
            .text_size(px(13.))
            .text_color(theme.text)
            .child(square)
            .child(hue)
            .child(div().flex().justify_between().children(presets))
            .child(
                keyboard(button(self.automatic.clone(), theme), theme).on_click(cx.listener(
                    |_, _, _, cx| {
                        cx.emit(Picked::Color(None));
                        cx.emit(Picked::Done);
                    },
                )),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if this.held.is_some() && event.dragging() {
                    this.drag(event.position, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.held = None),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.held = None),
            )
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(Picked::Done)));
        let inset = window.client_inset().unwrap_or_default() + px(8.);
        deferred(
            anchored()
                .position(self.at)
                .snap_to_window_with_margin(inset)
                .child(drop_in(card, 5., "color in")),
        )
        .with_priority(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_survive_the_way_there_and_back() {
        for color in [
            0x000000, 0xffffff, 0x3fd15f, 0x0d7dd4, 0xff0080, 0x808080, 0xffff00,
        ] {
            assert_eq!(Hsv::of(rgb(color)).text(), format!("#{color:06x}"));
        }
    }
}
