// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What a deck shows while no program uses it, on the page of its settings.

use std::cell::RefCell;

use gpui::{AnyElement, ClickEvent, div, img, rgb};
use usrdeck_core::closed::{Closed, ClosedShows, Front, Place};
use usrdeck_core::deck::DeckSettings;
use usrdeck_core::ipc::Status;

use super::settings_page::with_reset;
use super::*;
use crate::theme::Theme;
use crate::widgets::{
    button, keyboard, reset_slot, segment, segments, setting, settings_panel, switch, wide_setting,
};

const SHOWS: [(&str, ClosedShows); 4] = [
    ("Its logo", ClosedShows::Logo),
    ("Black", ClosedShows::Black),
    ("Own picture", ClosedShows::Picture),
    ("Last view", ClosedShows::Last),
];
const BRIGHTNESS: [(&str, Option<u8>); 6] = [
    ("Normal", None),
    ("5", Some(5)),
    ("10", Some(10)),
    ("15", Some(15)),
    ("25", Some(25)),
    ("50", Some(50)),
];

/// The most room for the small deck.
const WIDTH: f32 = 220.;
const HEIGHT: f32 = 120.;
/// Pixels of the picture for one of the window, for sharp screens.
const FINE: u32 = 2;

/// The parts of a picture, or why there are none. None: not ready yet.
type Parts = Option<Result<Vec<Arc<RenderImage>>, String>>;

/// The own picture in parts, as on the deck. It is made anew for another picture or deck.
#[derive(Default)]
pub(super) struct Preview(RefCell<Shown>);

#[derive(Default)]
struct Shown {
    /// The name of the picture, and the places of its parts.
    of: Option<(String, Front)>,
    /// Keys, then the strip.
    parts: Parts,
}

/// The deck in the size of the preview.
fn small(front: &Front) -> Front {
    let scale = (WIDTH / front.width.max(1) as f32).min(HEIGHT / front.height.max(1) as f32);
    let of = |length: u32| (length as f32 * scale).round() as u32 * FINE;
    let place = |place: Place| Place {
        x: of(place.x),
        y: of(place.y),
        width: of(place.width),
        height: of(place.height),
    };
    // Rounding may not move a part over the edge.
    let end = |place: &Place| (place.x + place.width, place.y + place.height);
    let keys: Vec<_> = front.keys.iter().copied().map(place).collect();
    let strip = front.strip.map(place);
    let ends = keys.iter().chain(&strip).map(end);
    let (width, height) = ends.fold((of(front.width), of(front.height)), |most, end| {
        (most.0.max(end.0), most.1.max(end.1))
    });
    Front {
        width,
        height,
        keys,
        strip,
    }
}

fn parts(name: &str, front: &Front) -> Result<Vec<Arc<RenderImage>>, String> {
    let picture = pictures::store().open(name)?;
    let whole = usrdeck_render::spread(&picture, front);
    let places = front.keys.iter().chain(&front.strip);
    let parts = places.map(|place| {
        let mut part = usrdeck_render::part_of(&whole, *place);
        // GPUI wants blue first.
        for pixel in part.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        Arc::new(RenderImage::new(vec![Frame::new(part)]))
    });
    Ok(parts.collect())
}

impl Editor {
    /// The settings that count for the deck here.
    fn when_closed(&self) -> Option<&Closed> {
        let daemon = self.daemon.as_ref()?;
        Some(self.own_closed().unwrap_or(&daemon.closed))
    }

    fn own_closed(&self) -> Option<&Closed> {
        let decks = &self.daemon.as_ref()?.decks;
        decks.get(&self.deck_id()?)?.closed.as_ref()
    }

    /// Of `deck`, if it has some of its own, and else those of all decks.
    fn change_closed(
        &mut self,
        deck: Option<String>,
        change: impl FnOnce(&mut Closed),
        cx: &mut Context<Self>,
    ) {
        self.change_daemon(
            |settings| {
                let own = deck.and_then(|id| settings.decks.get_mut(&id));
                let own = own.and_then(|deck| deck.closed.as_mut());
                change(own.unwrap_or(&mut settings.closed));
            },
            cx,
        );
    }

    /// With settings of its own, a deck starts with the common ones.
    fn separate_closed(&mut self, separate: bool, cx: &mut Context<Self>) {
        let Some(id) = self.deck_id() else { return };
        self.change_daemon(
            |settings| {
                let own = separate.then(|| settings.closed.clone());
                let mut deck = settings.decks.remove(&id).unwrap_or_default();
                deck.closed = own;
                if deck != DeckSettings::default() {
                    settings.decks.insert(id, deck);
                }
            },
            cx,
        );
    }

    /// Another deck can be chosen before the file is.
    fn ask_for_closed_picture(&mut self, cx: &mut Context<Self>) {
        let deck = self.deck_id();
        self.ask_for_picture(cx, move |this, name, cx| {
            this.change_closed(deck, |closed| closed.picture = Some(name), cx);
        });
    }

    /// The parts for this deck. The first time they are not there yet.
    fn preview_parts(&self, name: &str, front: &Front, cx: &mut Context<Self>) -> Parts {
        let mut shown = self.closed_preview.0.borrow_mut();
        let of = (name.to_string(), front.clone());
        if shown.of.as_ref() == Some(&of) {
            return shown.parts.clone();
        }
        shown.of = Some(of.clone());
        let old = shown.parts.take();
        cx.spawn(async move |this, cx| {
            let (name, front) = of.clone();
            let made = cx.background_spawn(async move { parts(&name, &front) });
            let made = made.await;
            this.update(cx, |this, cx| {
                // The frame before may still have used them until now.
                for old in old.into_iter().flatten().flatten() {
                    cx.drop_image(old, None);
                }
                let mut shown = this.closed_preview.0.borrow_mut();
                if shown.of.as_ref() == Some(&of) {
                    shown.parts = Some(made);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        None
    }

    #[cfg(test)]
    pub(super) fn closed_parts(&self) -> Option<Result<Vec<gpui::Size<i32>>, String>> {
        let shown = self.closed_preview.0.borrow();
        let size = |part: &Arc<RenderImage>| part.size(0).map(i32::from);
        let parts = shown.parts.clone()?;
        Some(parts.map(|parts| parts.iter().map(size).collect()))
    }

    // Drawing

    pub(super) fn closed_settings(
        &self,
        narrow: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let closed = self.when_closed()?.clone();
        let mut rows = vec![self.closed_row(
            (
                "When usrdeck is closed",
                "Also after you log out or shut down. While the computer starts, the deck shows \
                 its own logo.",
            ),
            SHOWS,
            closed.shows,
            |closed, value| closed.shows = value,
            (narrow, theme),
            cx,
        )];
        let small = self.status.as_ref().and_then(Status::layout);
        let small = small.filter(|deck| deck.key_size > 0);
        let small = small.map(|deck| self::small(&Front::new(deck)));
        let picture = closed.picture.as_ref().zip(small.as_ref());
        let picture = picture.filter(|_| closed.shows == ClosedShows::Picture);
        let parts = picture.and_then(|(name, small)| self.preview_parts(name, small, cx));
        if closed.shows == ClosedShows::Picture {
            rows.push(self.closed_picture_row(&closed, &parts, narrow, theme, cx));
        }
        // The logo of the deck and black have none.
        let has_brightness = match closed.shows {
            ClosedShows::Logo | ClosedShows::Black => false,
            ClosedShows::Picture => closed.picture.is_some(),
            ClosedShows::Last => true,
        };
        if has_brightness {
            rows.push(self.closed_row(
                ("Brightness when closed", "In percent, or as in normal use"),
                BRIGHTNESS,
                closed.brightness,
                |closed, value| closed.brightness = value,
                (narrow, theme),
                cx,
            ));
        }
        if let Some(small) = small {
            rows.push(self.closed_preview_row(&closed, &small, parts, narrow, theme, cx));
        }
        let is_separate = self.own_closed().is_some();
        let is_changed = closed.shows != ClosedShows::default();
        if is_separate || (self.deck_id().is_some() && (is_changed || self.decks.len() > 1)) {
            let control = keyboard(switch("closed of deck", is_separate, theme), theme).on_click(
                cx.listener(move |this, _, _, cx| this.separate_closed(!is_separate, cx)),
            );
            let note = "What you choose here then counts for no other deck";
            rows.push(
                setting("Only for this deck", note, theme)
                    .child(control)
                    .into_any_element(),
            );
        }
        Some(settings_panel(rows, theme).into_any_element())
    }

    /// The first of the options is the usual one.
    fn closed_row<T: std::marker::Copy + PartialEq + 'static, const N: usize>(
        &self,
        (title, note): (&'static str, &'static str),
        options: [(&'static str, T); N],
        current: T,
        set: fn(&mut Closed, T),
        (narrow, theme): (bool, Theme),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (usual, first) = options[0];
        let change = |value: T| {
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.change_closed(this.deck_id(), |closed| set(closed, value), cx);
            })
        };
        let choices = segments(title, theme).children(options.map(|(name, value)| {
            segment(name, value == current, theme)
                .debug_selector(|| format!("{title} {name}"))
                .on_click(change(value))
        }));
        let back = reset_slot(
            format!("reset {title}"),
            (current != first).then(|| usual.into()),
            theme,
            change(first),
        );
        let control = with_reset(choices, back, narrow);
        wide_setting(title, note, control, narrow, theme).into_any_element()
    }

    fn closed_picture_row(
        &self,
        closed: &Closed,
        parts: &Parts,
        narrow: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let note = match (&closed.picture, parts) {
            (None, _) => "Until you choose one, the deck shows its logo",
            (_, Some(Err(_))) => "It is not there any more, so the deck shows its logo",
            _ => "It fills the deck, and what does not fit is cut off",
        };
        let name = match closed.picture {
            Some(_) => "Choose another…",
            None => "Choose…",
        };
        let choose = keyboard(button(name, theme), theme)
            .on_click(cx.listener(|this, _, _, cx| this.ask_for_closed_picture(cx)));
        let back = reset_slot(
            "reset closed picture",
            closed.picture.is_some().then(|| "None".into()),
            theme,
            cx.listener(|this, _, _, cx| {
                this.change_closed(this.deck_id(), |closed| closed.picture = None, cx);
            }),
        );
        let control = with_reset(choose, back, narrow);
        wide_setting("Picture", note, control, narrow, theme).into_any_element()
    }

    /// What the page on the deck shows now, in the order of a `Front`.
    fn last_view(&self, front: &Front) -> Vec<Option<Arc<RenderImage>>> {
        let page = self.page_on_deck();
        let picture = |id: &str| self.pictures.get(id).map(|found| Arc::clone(&found.image));
        let keys = (0..front.keys.len()).map(|key| {
            let (page, key) = (page.as_ref()?, key as u8);
            match page.keys.get(&key) {
                Some(item) => picture(&item.id),
                None => picture(&empty_key(page, key)),
            }
        });
        let strip = front
            .strip
            .map(|_| picture(&whole_strip(&page.as_ref()?.id)));
        keys.chain(strip).collect()
    }

    /// A small deck with the choice, and the button that shows it on the real one.
    fn closed_preview_row(
        &self,
        closed: &Closed,
        front: &Front,
        parts: Parts,
        narrow: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_logo = match closed.shows {
            ClosedShows::Logo => true,
            ClosedShows::Picture => closed.picture.is_none() || matches!(parts, Some(Err(_))),
            ClosedShows::Black | ClosedShows::Last => false,
        };
        let parts = match closed.shows {
            ClosedShows::Last => self.last_view(front),
            _ => {
                let parts = parts.and_then(Result::ok).unwrap_or_default();
                parts.into_iter().map(Some).collect()
            }
        };
        let normal = self.status.as_ref().map(|status| status.brightness);
        let percent = closed.brightness.or(normal).unwrap_or(100);
        // The eye sees half of the light as much more than half as bright.
        let brightness = (f32::from(percent) / 100.).powf(0.45);
        let of = |length: u32| px((length / FINE) as f32);
        let places = front.keys.iter().chain(&front.strip).enumerate();
        let places = places.map(|(ix, place)| {
            let radius = px((place.width.min(place.height) / FINE) as f32 * 0.12);
            div()
                .absolute()
                .left(of(place.x))
                .top(of(place.y))
                .w(of(place.width))
                .h(of(place.height))
                .rounded(radius)
                .bg(rgb(0x0c0c0c))
                .children(parts.get(ix).cloned().flatten().map(|part| {
                    img(part)
                        .debug_selector(|| format!("part {ix}"))
                        .size_full()
                        .rounded(radius)
                        .opacity(brightness)
                }))
        });
        // Nobody can read the logo from a deck.
        let logo = is_logo.then(|| {
            div()
                .debug_selector(|| "closed logo".into())
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .max_w(px(150.))
                        .px(px(8.))
                        .py(px(4.))
                        .rounded(px(6.))
                        .bg(rgb(0x0c0c0c))
                        .text_color(rgb(0xf2f2f2))
                        .text_size(px(12.))
                        .text_center()
                        .child("The deck shows its own logo"),
                )
        });
        let preview = div()
            .debug_selector(|| "closed preview".into())
            .relative()
            .flex_none()
            .w(of(front.width))
            .h(of(front.height))
            .children(places.collect::<Vec<_>>())
            .children(logo);
        let is_there = self.deck_id().is_some();
        let show = is_there.then(|| {
            keyboard(button("Show on the deck", theme), theme).on_click(cx.listener(
                |this, _, _, _| {
                    // What is chosen here counts, even if it could not be saved.
                    let closed = this.when_closed().cloned();
                    this.link.send(Call::ShowClosed { closed });
                },
            ))
        });
        let note = match is_there {
            true => "The deck can show it for 5 seconds. A press, turn or touch ends it earlier.",
            false => "To see it on the deck, connect one that no other program uses",
        };
        let control = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(px(16.))
            .child(preview)
            .children(show);
        wide_setting("Preview", note, control, narrow, theme).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use usrdeck_core::model::DeckInfo;

    #[test]
    fn the_small_deck_has_room_for_all_parts() {
        let deck = |columns, rows, key_size, touch_keys, strip| DeckInfo {
            id: String::new(),
            name: String::new(),
            columns,
            rows,
            key_size,
            dials: 0,
            touch_keys,
            strip,
            simulated: true,
        };
        for deck in [
            deck(4, 2, 120, 0, Some((800, 100))),
            deck(9, 4, 112, 0, Some((1200, 100))),
            deck(4, 2, 96, 2, Some((248, 58))),
            deck(3, 2, 80, 0, None),
            deck(0, 0, 0, 0, None),
        ] {
            let small = small(&Front::new(&deck));
            assert!(small.width <= (WIDTH as u32 + 1) * FINE);
            assert!(small.height <= (HEIGHT as u32 + 1) * FINE);
            for place in small.keys.iter().chain(&small.strip) {
                assert!(place.x + place.width <= small.width);
                assert!(place.y + place.height <= small.height);
                assert!(place.width >= 8 && place.height >= 8, "{deck:?}");
            }
        }
    }
}
