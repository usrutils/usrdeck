// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The settings for what the deck shows when somebody presses, turns or touches it.

use std::cell::RefCell;
use std::time::Instant;

use gpui::{AnyElement, ClickEvent, div, img};
use image::{Delay, Rgba, RgbaImage};
use usrdeck_core::effect::Effect;
use usrdeck_core::model::Item;
use usrdeck_render::effects::{Motion, Press, Style, press_key, use_dial};

use super::settings_page::choice_row;
use super::*;
use crate::color_picker::Picked;
use crate::icon::Icon;
use crate::theme::{MONO, Theme};
use crate::widgets::{keyboard, reset_slot, setting, settings_panel};

const EFFECTS: [(&str, Effect); 5] = [
    ("Off", Effect::Off),
    ("Ripple", Effect::Ripple),
    ("Glow", Effect::Glow),
    ("Push", Effect::Push),
    ("Sparks", Effect::Sparks),
];
/// Milliseconds of one round of the sample, and of one of its pictures.
const ROUND: u64 = 1600;
const PICTURE: u64 = 40;
const HELD: u64 = 300;

/// The effects that a sample is of, and their color.
type Shown = (Effect, Effect, [u8; 3]);

/// The samples of the settings page. They are only made for effects that somebody chose.
#[derive(Default)]
pub(super) struct Samples(RefCell<Option<(Shown, [Arc<RenderImage>; 2])>>);

/// Something to press, so the effect has something below it.
fn ground(width: u32, height: u32) -> RgbaImage {
    let middle = (width as f32 / 2., height as f32 / 2.);
    RgbaImage::from_fn(width, height, |x, y| {
        let away = (x as f32 + 0.5 - middle.0).hypot(y as f32 + 0.5 - middle.1);
        let light = (26. - (away - 22.).abs() * 6.).clamp(0., 24.) / 24.;
        let gray = |from: f32| (from + (190. - from) * light) as u8;
        Rgba([gray(38.), gray(38.), gray(42.), 255])
    })
}

/// A key that is pressed, or a dial that is pressed and then turned.
fn play(effect: Effect, color: [u8; 3], is_key: bool) -> Arc<RenderImage> {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let ground = if is_key {
        ground(120, 120)
    } else {
        ground(200, 100)
    };
    let style = Style { effect, color };
    let mut press = Press::new(at(0));
    let mut motion: Option<Motion> = None;
    let pictures = (0..ROUND / PICTURE).map(|index| {
        let ms = index * PICTURE;
        if ms >= HELD && press.is_held() {
            press.release(at(HELD));
        }
        if !is_key && (700..1100).contains(&ms) {
            match &mut motion {
                Some(motion) => motion.turn(1, at(ms)),
                None => motion = Some(Motion::new(1, at(ms))),
            }
        }
        let mut picture = ground.clone();
        if is_key {
            press_key(&mut picture, style, &press, at(ms));
        } else {
            let motion = motion.as_ref();
            use_dial(&mut picture, (0, 200), style, Some(&press), motion, at(ms));
        }
        // GPUI wants blue first.
        for pixel in picture.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        let delay = Delay::from_numer_denom_ms(PICTURE as u32, 1);
        Frame::from_parts(picture, 0, 0, delay)
    });
    Arc::new(RenderImage::new(pictures.collect::<Vec<_>>()))
}

impl Samples {
    fn get(&self, shown: Shown, cx: &mut Context<Editor>) -> [Arc<RenderImage>; 2] {
        let mut samples = self.0.borrow_mut();
        if let Some((_, pictures)) = samples.as_ref().filter(|(old, _)| *old == shown) {
            return pictures.clone();
        }
        let (key, dial, color) = shown;
        let pictures = [play(key, color, true), play(dial, color, false)];
        if let Some((_, old)) = samples.replace((shown, pictures.clone())) {
            // The frame that is being drawn may still use them.
            cx.defer(move |cx| old.into_iter().for_each(|old| cx.drop_image(old, None)));
        }
        pictures
    }
}

impl Editor {
    pub(super) fn effects(
        &self,
        daemon: &DaemonSettings,
        narrow: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (key, dial) = (daemon.key_effect, daemon.dial_effect);
        let mut rows = vec![
            choice_row(
                "Effect of keys",
                "While you press one",
                EFFECTS,
                key,
                |settings, value| settings.key_effect = value,
                (narrow, theme),
                cx,
            ),
            choice_row(
                "Effect of dials and touch",
                "On the touch strip, above the dial or below your finger",
                EFFECTS,
                dial,
                |settings, value| settings.dial_effect = value,
                (narrow, theme),
                cx,
            ),
        ];
        // Items can have an effect of their own while both are off.
        rows.push(self.effect_color(daemon, theme, cx));
        if (key, dial) != (Effect::Off, Effect::Off) {
            let own = daemon.effect_color.as_deref().and_then(theme::color);
            let color = own.unwrap_or(theme.accent);
            let color = [color.r, color.g, color.b].map(|part| (part * 255.).round() as u8);
            let [on_key, on_dial] = self.samples.get((key, dial, color), cx);
            let sample = |picture, width| {
                let picture = img(picture).w(px(width)).h(px(60.));
                div().rounded(px(8.)).overflow_hidden().child(picture)
            };
            let samples = div()
                .debug_selector(|| "samples of effects".into())
                .flex()
                .flex_none()
                .gap(px(10.))
                .when(key != Effect::Off, |row| row.child(sample(on_key, 60.)))
                .when(dial != Effect::Off, |row| row.child(sample(on_dial, 120.)));
            rows.push(
                setting("Sample", "", theme)
                    .child(samples)
                    .into_any_element(),
            );
        }
        settings_panel(rows, theme).into_any_element()
    }

    fn effect_color(
        &self,
        daemon: &DaemonSettings,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let own = daemon.effect_color.clone();
        let color = own.as_deref().and_then(theme::color);
        let text = own.clone().unwrap_or_else(|| "Accent color".into());
        let pick = div()
            .id("color of effects")
            .debug_selector(|| "color of effects".into())
            .h(px(34.))
            .px(px(10.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .rounded(px(8.))
            .bg(theme.raised)
            .cursor_pointer()
            .hover(|pick| pick.bg(theme.hover))
            .child(
                div()
                    .size(px(16.))
                    .rounded(px(4.))
                    .bg(color.unwrap_or(theme.accent)),
            )
            .child(
                div()
                    .when(own.is_some(), |text| text.font_family(MONO))
                    .text_size(px(12.))
                    .child(SharedString::from(text)),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.pick_effect_color(color, event.position(), window, cx);
            }));
        let back = reset_slot(
            "reset color of effects",
            own.is_some().then(|| "Accent color".into()),
            theme,
            cx.listener(|this, _, _, cx| {
                this.change_daemon(|settings| settings.effect_color = None, cx);
            }),
        );
        setting(
            "Color",
            "Items with an accent color of their own use that one",
            theme,
        )
        .child(back)
        .child(keyboard(pick, theme))
        .into_any_element()
    }

    fn pick_effect_color(
        &mut self,
        current: Option<gpui::Rgba>,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_popups(window, cx);
        let automatic = "Accent color".into();
        let picker = cx.new(|cx| ColorPicker::new(current, automatic, at, window, cx));
        self.popup = vec![cx.subscribe_in(
            &picker,
            window,
            |this, _, event: &Picked, window, cx| match event {
                Picked::Color(color) => {
                    this.change_daemon(|settings| settings.effect_color.clone_from(color), cx);
                }
                Picked::Done => {
                    this.close_popups(window, cx);
                }
            },
        )];
        self.color_picker = Some(picker);
        cx.notify();
    }

    /// The choice under Advanced. None: the one of the settings page.
    pub(super) fn item_effect(&self, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let current = self.items().next().and_then(|item| item.look.effect);
        let all = || {
            let effects = EFFECTS.map(|(name, effect)| (name, Some(effect)));
            std::iter::once(("As in the settings", None)).chain(effects)
        };
        let label = all().find(|(_, effect)| *effect == current);
        let select = div()
            .id("item effect")
            .debug_selector(|| "select effect".into())
            .h(px(34.))
            .min_w(px(150.))
            .pl(px(12.))
            .pr(px(10.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(8.))
            .bg(theme.hover)
            .cursor_pointer()
            .hover(|select| select.bg(theme.track))
            .child(div().flex_1().children(label.map(|(name, _)| name)))
            .child(Icon::CaretDown.draw(11., theme.muted))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                let editor = cx.entity();
                let entries = all().map(|(name, effect)| {
                    let editor = editor.clone();
                    menu::Item::action(name, move |_, cx| {
                        editor.update(cx, |this, cx| this.set_item_effect(effect, cx));
                    })
                    .checked(effect == current)
                });
                this.show_menu(entries.collect(), event.position(), window, cx);
            }));
        keyboard(select, theme).into_any_element()
    }

    pub(super) fn set_item_effect(&mut self, effect: Option<Effect>, cx: &mut Context<Self>) {
        self.document.end_field();
        self.change_item("effect", |item: &mut Item| item.look.effect = effect, cx);
        self.document.end_field();
    }
}
