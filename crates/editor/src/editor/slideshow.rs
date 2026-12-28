// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Slideshows: making them from what is selected, going through the slides and changing them. The
//! items of the open slide are on the deck like all others.

use gpui::{Animation, AnimationExt, AnyElement, ClickEvent, Div, PathPromptOptions, div};
use usrdeck_core::draw::{Area, Drawing, Shape as Figure};
use usrdeck_core::model::{Gesture, Widget};
use usrdeck_core::show::{Change as Turn, ChangeKind, Show, Slide, Stretch};
use usrdeck_render::{Morph, Scene};

use super::inspector::{Key, ROW, drop_button, row, tool};
use super::*;
use crate::icon::Icon;
use crate::menu::Item as Entry;
use crate::theme::Theme;
use crate::toggle;
use crate::widgets::{button, heading, keyboard, mono, reset_slot, segment, segments, switch, tip};

/// Seconds for a new slideshow.
const EVERY: u32 = 10;

const KINDS: [(ChangeKind, &str); 9] = [
    (ChangeKind::None, "None"),
    (ChangeKind::Fade, "Fade"),
    (ChangeKind::SlideLeft, "Slide left"),
    (ChangeKind::SlideRight, "Slide right"),
    (ChangeKind::SlideUp, "Slide up"),
    (ChangeKind::SlideDown, "Slide down"),
    (ChangeKind::Cover, "Cover"),
    (ChangeKind::KeyByKey, "Key by key"),
    (ChangeKind::Morph, "Morph"),
];

const SPEEDS: [(u32, &str); 3] = [(150, "Fast"), (300, "Normal"), (800, "Slow")];
/// Longer, because one wants to follow what moves.
const MORPH_SPEEDS: [(u32, &str); 3] = [(300, "Fast"), (600, "Normal"), (1200, "Slow")];

fn speeds_of(kind: ChangeKind) -> [(u32, &'static str); 3] {
    match kind {
        ChangeKind::Morph => MORPH_SPEEDS,
        _ => SPEEDS,
    }
}

/// A fast change stays a fast one.
fn set_kind(change: &mut Turn, kind: ChangeKind) {
    let speeds = speeds_of(change.kind);
    if let Some(ix) = speeds.iter().position(|(ms, _)| *ms == change.ms) {
        change.ms = speeds_of(kind)[ix].0;
    }
    change.kind = kind;
}

fn name_of_kind(kind: ChangeKind) -> &'static str {
    let mut kinds = KINDS.iter();
    kinds
        .find(|(other, _)| *other == kind)
        .map_or("Fade", |(_, name)| name)
}

/// The slideshow that has all of these places.
pub(super) fn show_of<'a>(page: &'a Page, spots: &[Spot]) -> Option<&'a Show> {
    let one = |spot: &Spot| match spot {
        Spot::Key(key) => page.show_on_key(*key),
        Spot::Gap(x) => page.show_at(*x),
        Spot::Widget(id) => {
            let widget = page.strip.iter().find(|widget| widget.item.id == *id)?;
            page.show_at(widget.x)
        }
        Spot::Dial(_) | Spot::Background => None,
    };
    let mut shows = spots.iter().map(one);
    let first = shows.next()??;
    shows
        .all(|show| show.is_some_and(|show| show.id == first.id))
        .then_some(first)
}

/// What a slideshow from these places would have. All keys of the items there, whole widgets, and
/// what is between them.
pub(super) fn spaces(page: &Page, shape: Shape, spots: &[Spot]) -> (Vec<u8>, Option<Stretch>) {
    let (strip, grid) = (shape.strip, shape.grid());
    let spread = page.spread(grid);
    let mut keys = Vec::new();
    for spot in spots {
        if let Spot::Key(key) = spot {
            let owner = spread.owner(*key);
            keys.push(*key);
            keys.extend(grid.keys(owner, spread.size(owner)));
        }
    }
    keys.sort_unstable();
    keys.dedup();
    let parts = spots.iter().filter_map(|spot| match spot {
        Spot::Widget(id) => {
            let widget = page.strip.iter().find(|widget| widget.item.id == *id)?;
            Some((widget.x, widget.x + widget.width))
        }
        Spot::Gap(x) => {
            // As much as is marked on the deck.
            let strip = strip?;
            let left = i64::from(*x) - i64::from(strip.grid) / 2;
            let (x, width) = strip::fit(page, strip, left, strip.grid, None, true)?;
            Some((x, x + width))
        }
        _ => None,
    });
    let range = parts.reduce(|one, other| (one.0.min(other.0), one.1.max(other.1)));
    let stretch = range.map(|(x, end)| Stretch { x, width: end - x });
    (keys, stretch)
}

fn is_in(stretch: Option<Stretch>, widget: &Widget) -> bool {
    stretch.is_some_and(|part| widget.x < part.range().end && part.x < widget.x + widget.width)
}

impl Editor {
    /// The slideshow that is selected, with its slides.
    pub(super) fn chosen_show(&self) -> Option<&Show> {
        let show = show_of(self.document.page()?, &self.selected)?;
        self.document.show(&show.id)
    }

    /// Whether one of the selected places belongs to a slideshow.
    pub(super) fn has_show(&self) -> bool {
        let Some(page) = self.document.page() else {
            return false;
        };
        let mut spots = self.selected.iter();
        spots.any(|spot| show_of(page, std::slice::from_ref(spot)).is_some())
    }

    pub(super) fn slide_of(&self, show: &Show) -> usize {
        let open = self.document.open_slide(&show.id);
        open.min(show.slides.len().saturating_sub(1))
    }

    /// The window goes along with the deck, but not away from a slide that is being changed.
    pub(super) fn hear_slide(&mut self, show: &str, index: usize, cx: &mut Context<Self>) {
        self.document.deck_has_slide(show, index);
        let is_held = self.chosen_show().is_some_and(|chosen| chosen.id == show);
        let is_busy = self.resizing.is_some() || cx.has_active_drag();
        if !is_held && !is_busy && self.document.open_slide(show) != index {
            self.document.go_to_slide(show, index);
            self.changed(cx);
        }
    }

    /// Why these places cannot become a slideshow.
    pub(super) fn why_no_show(
        &self,
        page: &Page,
        keys: &[u8],
        stretch: Option<Stretch>,
    ) -> Option<&'static str> {
        if keys.is_empty() && stretch.is_none() {
            return Some("Select keys or a part of the touch strip for the slideshow first.");
        }
        if self.has_block() {
            return Some("A slideshow cannot have conditions. Remove them first.");
        }
        let overlaps = page.shows.iter().any(|show| {
            let strip = show.strip.zip(stretch);
            keys.iter().any(|key| show.keys.contains(key))
                || strip.is_some_and(|(one, other)| {
                    one.x < other.range().end && other.x < one.range().end
                })
        });
        if overlaps {
            return Some("One of these places has a slideshow already.");
        }
        let widgets = page.strip.iter().filter(|widget| is_in(stretch, widget));
        let mut items = widgets
            .map(|widget| &widget.item)
            .chain(keys.iter().filter_map(|key| page.keys.get(key)));
        items
            .any(|item| self.document.is_pinned(&item.id))
            .then_some("One of these items is on all pages. Unpin it first.")
    }

    pub(super) fn make_show(&mut self, cx: &mut Context<Self>) {
        if self.make_show_with(Some(EVERY), Vec::new(), Slide::default(), cx) {
            self.show_open = true;
        }
    }

    /// What is on the selected places becomes the first slide.
    pub(super) fn make_show_with(
        &mut self,
        every: Option<u32>,
        changes_on: Vec<Gesture>,
        second: Slide,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(page) = self.document.page() else {
            return false;
        };
        let (keys, stretch) = spaces(page, self.shape, &self.selected);
        if let Some(problem) = self.why_no_show(page, &keys, stretch) {
            self.tell_problem(problem, cx);
            return false;
        }
        self.document.change_raw_page(|page| {
            let taken = keys
                .iter()
                .filter_map(|key| page.keys.remove(key).map(|item| (*key, item)));
            let mut slide = Slide {
                keys: taken.collect(),
                ..Slide::default()
            };
            let widgets = page.strip.drain(..);
            (slide.strip, page.strip) = widgets.partition(|widget| is_in(stretch, widget));
            page.shows.push(Show {
                id: spot::new_id(),
                name: format!("Slideshow {}", page.shows.len() + 1),
                keys,
                strip: stretch,
                every,
                changes_on,
                runs: Default::default(),
                change: Turn::default(),
                slides: vec![slide, second],
            });
        });
        self.changed(cx);
        true
    }

    pub(super) fn change_show(
        &mut self,
        field: &str,
        change: impl FnOnce(&mut Show),
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.chosen_show().map(|show| show.id.clone()) {
            self.document.change_show(Some(field), &id, change);
            self.changed(cx);
        }
    }

    /// Opens a slide here and on the deck.
    pub(super) fn go_to_slide(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(show) = self.chosen_show() else {
            return;
        };
        let id = show.id.clone();
        // Widgets are gone on the other slide, places are not.
        let place = match (show.keys.first(), show.strip) {
            (Some(key), _) => Some(Spot::Key(*key)),
            (None, Some(strip)) => Some(Spot::Gap(strip.x + strip.width / 2)),
            (None, None) => None,
        };
        self.document.go_to_slide(&id, index);
        self.changed(cx);
        if self.selected.is_empty() {
            let page = self.document.page();
            let place = place.map(|spot| match &spot {
                Spot::Gap(x) => match page.and_then(|page| page.widget_at(*x)) {
                    Some(widget) => Spot::Widget(widget.item.id.clone()),
                    None => spot,
                },
                _ => spot,
            });
            self.select(place.into_iter().collect(), cx);
        }
        if self.connection == Connection::Online {
            // The deck has to know a new slide before it can show it.
            self.save_now(cx);
            let index = index as u32;
            let command = Command::Slide {
                show: Some(id),
                index,
            };
            self.link.send(Call::Command(command));
        }
    }

    /// None: as long as the slideshow says.
    pub(super) fn set_stay(&mut self, name: &str, stay: Option<u32>, cx: &mut Context<Self>) {
        let Some(open) = self.chosen_show().map(|show| self.slide_of(show)) else {
            return;
        };
        let set = |show: &mut Show| {
            let stay = stay.filter(|stay| Some(*stay) != show.every);
            if let Some(slide) = show.slides.get_mut(open) {
                slide.stay = stay;
            }
        };
        self.change_show(name, set, cx);
    }

    fn step_slide(&mut self, by: isize, cx: &mut Context<Self>) {
        if let Some(show) = self.chosen_show() {
            let count = show.slides.len().max(1) as isize;
            let next = (self.slide_of(show) as isize + by).rem_euclid(count);
            self.go_to_slide(next as usize, cx);
        }
    }

    /// Behind the open one.
    pub(super) fn add_slides(&mut self, slides: Vec<Slide>, cx: &mut Context<Self>) {
        let Some(show) = self.chosen_show() else {
            return;
        };
        let (id, at) = (show.id.clone(), self.slide_of(show) + 1);
        self.document.change_show(None, &id, |show| {
            let at = at.min(show.slides.len());
            show.slides.splice(at..at, slides);
        });
        self.go_to_slide(at, cx);
    }

    fn duplicate_slide(&mut self, cx: &mut Context<Self>) {
        let Some(show) = self.chosen_show() else {
            return;
        };
        let Some(mut slide) = show.slide(self.slide_of(show)).cloned() else {
            return;
        };
        for item in slide.items_mut() {
            *item = spot::copy_of(item);
        }
        self.add_slides(vec![slide], cx);
    }

    fn remove_slide(&mut self, cx: &mut Context<Self>) {
        let Some(show) = self.chosen_show() else {
            return;
        };
        let (id, at, count) = (show.id.clone(), self.slide_of(show), show.slides.len());
        if count > 1 {
            self.document.change_show(None, &id, |show| {
                show.slides.remove(at);
            });
            self.go_to_slide(at.min(count - 2), cx);
        }
    }

    fn move_slide(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(show) = self.chosen_show() else {
            return;
        };
        let (id, at) = (show.id.clone(), self.slide_of(show));
        let to = at.checked_add_signed(by);
        if let Some(to) = to.filter(|to| *to < show.slides.len()) {
            self.document
                .change_show(None, &id, |show| show.slides.swap(at, to));
            self.go_to_slide(to, cx);
        }
    }

    /// What is on the open slide stays on the page.
    pub(super) fn end_show(&mut self, cx: &mut Context<Self>) {
        let Some(show) = self.chosen_show() else {
            return;
        };
        let (id, at) = (show.id.clone(), self.slide_of(show));
        self.document.change_profile(None, |profile| {
            for page in profile.all_pages_mut() {
                let Some(ix) = page.shows.iter().position(|show| show.id == id) else {
                    continue;
                };
                let mut show = page.shows.remove(ix);
                if at < show.slides.len() {
                    let slide = show.slides.remove(at);
                    page.keys.extend(slide.keys);
                    page.strip.extend(slide.strip);
                    page.strip.sort_by_key(|widget| widget.x);
                }
            }
        });
        self.changed(cx);
    }

    // Pictures

    /// One slide for each file. The first takes the open slide when nothing is on it.
    pub(super) fn add_picture_slides(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        self.keep_files(paths, cx, |this, names, cx| {
            let Some(show) = this.chosen_show() else {
                return;
            };
            let at = this.slide_of(show);
            let is_empty = show
                .slide(at)
                .is_some_and(|slide| *slide == Slide::default());
            let id = show.id.clone();
            let slides = names.into_iter().map(|name| Slide {
                picture: Some(name),
                ..Slide::default()
            });
            let slides: Vec<_> = slides.collect();
            if is_empty {
                this.document.change_show(None, &id, |show| {
                    show.slides.splice(at..=at, slides);
                });
                this.go_to_slide(at, cx);
            } else {
                this.add_slides(slides, cx);
            }
        });
    }

    fn ask_for_pictures(&mut self, is_new: bool, cx: &mut Context<Self>) {
        let asked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: is_new,
            prompt: Some("Choose".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = asked.await else {
                return;
            };
            this.update(cx, |this, cx| {
                if is_new {
                    return this.add_picture_slides(&paths, cx);
                }
                this.keep_files(&paths, cx, |this, names, cx| {
                    this.set_slide_picture(names.into_iter().next(), cx);
                });
            })
            .ok();
        })
        .detach();
    }

    fn set_slide_picture(&mut self, picture: Option<String>, cx: &mut Context<Self>) {
        let Some(show) = self.chosen_show() else {
            return;
        };
        let (id, at) = (show.id.clone(), self.slide_of(show));
        self.document.change_show(None, &id, |show| {
            if let Some(slide) = show.slides.get_mut(at) {
                slide.picture = picture;
            }
        });
        self.changed(cx);
    }

    // Drawing

    /// Above the settings of what is selected.
    pub(super) fn slide_bar(
        &self,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let show = self.chosen_show()?;
        if toggle::is_toggle(show) {
            return Some(self.toggle_bar(show, theme, cx));
        }
        let (open, count) = (self.slide_of(show), show.slides.len());
        // It does nothing when the slides change only by hand.
        let own_time = |index: usize| show.slide(index)?.stay.filter(|_| show.every.is_some());
        let slides = (0..count).map(|index| {
            let is_open = index == open;
            let slide = div()
                .id(("slide", index))
                .debug_selector(|| format!("slide {}", index + 1))
                .min_w(px(28.))
                .h(px(28.))
                .px(px(6.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .cursor_pointer()
                .map(|slide| {
                    if is_open {
                        slide.bg(theme.selected)
                    } else {
                        slide
                            .bg(theme.panel)
                            .text_color(theme.muted)
                            .hover(|slide| slide.bg(theme.hover).text_color(theme.text))
                    }
                })
                .gap(px(6.))
                .child(mono((index + 1).to_string()))
                .children(own_time(index).map(|time| {
                    mono(format!("{time} s"))
                        .text_size(px(11.))
                        .text_color(theme.muted)
                }))
                .on_click(cx.listener(move |this, _, _, cx| this.go_to_slide(index, cx)));
            keyboard(slide, theme)
        });
        let slides: Vec<_> = slides.collect();
        let time = show.every.map(|_| {
            div()
                .id("time of the slide")
                .flex()
                .flex_none()
                .items_center()
                .gap(px(2.))
                .tooltip(tip("How long this slide stays"))
                .child(div().pr(px(6.)).text_color(theme.muted).child("Seconds"))
                .child(self.number_box(Key::Stay, theme, window, cx).w(px(96.)))
                .child(self.reset_slot(Key::Stay, theme, cx))
        });
        let step = |id: &'static str, icon: Icon, text: &'static str, by: isize| {
            tool(id, icon, theme)
                .tooltip(tip(text))
                .on_click(cx.listener(move |this, _, _, cx| this.step_slide(by, cx)))
        };
        let is_open = self.show_open;
        let slides = div()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(
                div()
                    .pr(px(12.))
                    .child(heading("Slides").text_size(px(13.))),
            )
            .child(step(
                "previous slide",
                Icon::CaretLeft,
                "Previous slide",
                -1,
            ))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .gap(px(2.))
                    .children(slides),
            )
            .child(step("next slide", Icon::CaretRight, "Next slide", 1))
            .child(
                tool("add slide", Icon::Plus, theme)
                    .tooltip(tip("Add an empty slide"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.add_slides(vec![Slide::default()], cx);
                    })),
            );
        let tools = div()
            .ml_auto()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .children(time)
            .child(
                tool("slide menu", Icon::DotsThree, theme)
                    .tooltip(tip("Change this slide"))
                    .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                        this.slide_menu(event.position(), window, cx);
                    })),
            )
            .child(
                tool("slideshow settings", Icon::GearSix, theme)
                    .tooltip(tip("Settings of the slideshow"))
                    .when(is_open, |tool| tool.bg(theme.hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.show_open = !is_open;
                        cx.notify();
                    })),
            );
        // In a narrow window the tools go below the slides.
        let bar = div().flex().flex_wrap().items_center().gap(px(4.));
        let bar = bar.child(slides).child(tools);
        let settings = is_open.then(|| self.show_settings(show, open, theme, window, cx));
        Some(
            div()
                .debug_selector(|| "slide bar".into())
                .pb(px(14.))
                .flex()
                .flex_col()
                .gap(px(10.))
                .border_b_1()
                .border_color(theme.border)
                .child(bar)
                .children(settings),
        )
    }

    fn slide_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(show) = self.chosen_show() else {
            return;
        };
        let (open, count) = (self.slide_of(show), show.slides.len());
        let this = cx.entity();
        let run = |run: fn(&mut Self, &mut Context<Self>)| {
            let this = this.clone();
            move |_: &mut Window, cx: &mut gpui::App| this.update(cx, run)
        };
        let items = vec![
            Entry::action("Duplicate slide", run(Self::duplicate_slide)).icon(Icon::Copy),
            Entry::action("Move back", run(|this, cx| this.move_slide(-1, cx)))
                .icon(Icon::ArrowLeft)
                .enabled(open > 0),
            Entry::action("Move forward", run(|this, cx| this.move_slide(1, cx)))
                .icon(Icon::ArrowRight)
                .enabled(open + 1 < count),
            Entry::action(
                "Add pictures as slides…",
                run(|this, cx| this.ask_for_pictures(true, cx)),
            )
            .icon(Icon::Image),
            Entry::Separator,
            Entry::action("Remove slide", run(Self::remove_slide))
                .icon(Icon::Trash)
                .enabled(count > 1),
            Entry::action("End slideshow, keep this slide", run(Self::end_show)).icon(Icon::X),
        ];
        self.show_menu(items, at, window, cx);
    }

    fn show_settings(
        &self,
        show: &Show,
        open: usize,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let every = show.every;
        let changer = self.info("builtin/slideshow");
        let changer = changer.map_or("Change widget or slide", |info| &info.name);
        let when = segments("when", theme)
            .child(
                segment("By itself", every.is_some(), theme).on_click(cx.listener(
                    |this, _, _, cx| {
                        let set = |show: &mut Show| {
                            show.every.get_or_insert(EVERY);
                        };
                        this.document.end_field();
                        this.change_show("when", set, cx);
                    },
                )),
            )
            .child(
                segment("Only by hand", every.is_none(), theme).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.document.end_field();
                        this.change_show("when", |show| show.every = None, cx);
                    },
                )),
            );
        let seconds = every.map(|_| {
            row("Seconds", "Until the next slide", theme).child(self.number_box(
                Key::Every,
                theme,
                window,
                cx,
            ))
        });
        let hint = (every.is_none() && show.changes_on.is_empty()).then(|| {
            div()
                .text_size(px(12.))
                .text_color(theme.muted)
                .child(format!(
                    "Turn on one of these, or put the action {changer} on a key or a dial."
                ))
        });
        let mut on = vec![(Gesture::Press, "press", "Change on press")];
        if show.strip.is_some() {
            on.push((Gesture::Tap, "tap", "Change on tap"));
        }
        let on = on.into_iter().map(|(gesture, name, title)| {
            let is_on = show.changes_on.contains(&gesture);
            let control = switch(format!("change on {name}"), is_on, theme);
            row(title, "In place of what the item does", theme).child(
                keyboard(control, theme).on_click(cx.listener(move |this, _, _, cx| {
                    let set = |show: &mut Show| {
                        show.changes_on.retain(|other| *other != gesture);
                        if !is_on {
                            show.changes_on.push(gesture);
                        }
                    };
                    this.document.end_field();
                    this.change_show("changes on", set, cx);
                })),
            )
        });
        let on: Vec<_> = on.collect();
        let picture = show.slide(open).and_then(|slide| slide.picture.clone());
        let text = if picture.is_some() {
            "Another picture…"
        } else {
            "Choose a picture…"
        };
        let choose_picture = button(text, theme)
            .on_click(cx.listener(|this, _, _, cx| this.ask_for_pictures(false, cx)));
        let shown = picture.as_deref().and_then(|name| {
            let path = crate::pack::path_of(name)?;
            let picture = gpui::img(path).h(px(ROW)).max_w(px(96.)).rounded(px(4.));
            Some(picture.object_fit(gpui::ObjectFit::Cover))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                row("Name", format!("For the action {changer}"), theme)
                    .child(self.text_box(&Key::ShowName, theme, window, cx).w(px(240.))),
            )
            .child(row("Next slide", "", theme).child(when))
            .children(seconds)
            .children(on)
            .children(hint)
            .child(self.change_rows(show.change, theme, cx))
            .child(
                row("Picture", "Behind the items of this slide", theme)
                    .children(shown)
                    .child(keyboard(choose_picture, theme))
                    .child(reset_slot(
                        "reset picture",
                        picture.map(|_| "none".into()),
                        theme,
                        cx.listener(|this, _, _, cx| this.set_slide_picture(None, cx)),
                    )),
            )
    }

    /// The transition and its speed, for `change_turn`.
    pub(super) fn change_rows(&self, change: Turn, theme: Theme, cx: &mut Context<Self>) -> Div {
        let kind = change.kind;
        let choose = drop_button("change", name_of_kind(kind), None, theme).on_click(cx.listener(
            move |this, event: &ClickEvent, window, cx| {
                let editor = cx.entity();
                let items = KINDS.map(|(value, name)| {
                    let editor = editor.clone();
                    Entry::action(name, move |_, cx| {
                        editor.update(cx, |this, cx| {
                            this.document.end_field();
                            this.replay += 1;
                            this.change_turn("change", |turn| set_kind(turn, value), cx);
                        });
                    })
                    .checked(value == kind)
                });
                this.show_menu(items.into(), event.position(), window, cx);
            },
        ));
        let ms = change.ms;
        let speeds = segments("speeds", theme).children(speeds_of(kind).map(|(value, name)| {
            segment(name, value == ms, theme).on_click(cx.listener(move |this, _, _, cx| {
                this.document.end_field();
                this.replay += 1;
                this.change_turn("speed", |turn| turn.ms = value, cx);
            }))
        }));
        let replay = div()
            .id("replay")
            .debug_selector(|| "replay".into())
            .rounded(px(6.))
            .bg(theme.panel)
            .cursor_pointer()
            .tooltip(tip("Show the change again"))
            .child(preview(change, self.replay, theme))
            .on_click(cx.listener(|this, _, _, cx| {
                this.replay += 1;
                cx.notify();
            }));
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(row("Change", "", theme).child(choose).child(replay))
            .when(kind == ChangeKind::Morph, |settings| {
                settings.child(
                    div()
                        .text_size(px(12.))
                        .text_color(theme.muted)
                        .child("Works best when both have the same kind of widget."),
                )
            })
            .when(kind != ChangeKind::None, |settings| {
                settings.child(row("Speed", "", theme).child(speeds))
            })
    }
}

/// Files that can be on a slide or be an icon.
pub(super) fn is_picture(path: &Path) -> bool {
    let ending = path.extension().unwrap_or_default().to_string_lossy();
    usrdeck_pictures::ENDINGS.contains(&ending.to_lowercase().as_str())
}

/// Two slides of three keys, as the deck would change them.
fn preview(change: Turn, replay: usize, theme: Theme) -> AnyElement {
    const KEY: f32 = 26.;
    const PITCH: f32 = 32.;
    const COUNT: usize = 3;
    let width = PITCH * COUNT as f32;
    let ms = if change.kind == ChangeKind::None {
        1
    } else {
        u64::from(change.ms.max(1))
    };
    if change.kind == ChangeKind::Morph {
        return morph_preview((width, PITCH), ms, replay, theme);
    }
    let slide = move |is_new: bool, left: f32, top: f32| {
        let color = if is_new { theme.accent } else { theme.track };
        div()
            .absolute()
            .left(px(left))
            .top(px(top))
            .size(px(KEY))
            .bg(color)
    };
    let cells = (0..COUNT).map(move |ix| {
        let x = ix as f32 * PITCH;
        div()
            .absolute()
            .left(px(x + (PITCH - KEY) / 2.))
            .top(px((PITCH - KEY) / 2.))
            .size(px(KEY))
            .rounded(px(4.))
            .overflow_hidden()
            .with_animation(
                SharedString::from(format!("{:?} {ms} {replay} {ix}", change.kind)),
                Animation::new(Duration::from_millis(ms)),
                move |cell, part| {
                    let (dx, dy) = match change.kind {
                        ChangeKind::SlideLeft | ChangeKind::Cover => (1., 0.),
                        ChangeKind::SlideRight => (-1., 0.),
                        ChangeKind::SlideUp => (0., 1.),
                        ChangeKind::SlideDown => (0., -1.),
                        _ => (0., 0.),
                    };
                    let part = if change.kind == ChangeKind::KeyByKey {
                        (part * COUNT as f32 - ix as f32).clamp(0., 1.)
                    } else {
                        part
                    };
                    if (dx, dy) == (0., 0.) {
                        return cell
                            .child(slide(false, 0., 0.))
                            .child(slide(true, 0., 0.).opacity(part));
                    }
                    // Both slides move behind the keys as one piece.
                    let left = dx * (1. - part) * width;
                    let top = dy * (1. - part) * PITCH;
                    let is_covered = change.kind == ChangeKind::Cover;
                    let old = if is_covered {
                        (0., 0.)
                    } else {
                        (left - dx * width, top - dy * PITCH)
                    };
                    let piece = |is_new, (left, top): (f32, f32)| {
                        let start = -x + left;
                        let piece = slide(is_new, start, top);
                        piece.w(px(width)).h(px(PITCH))
                    };
                    cell.child(piece(false, old))
                        .child(piece(true, (left, top)))
                },
            )
    });
    let cells: Vec<_> = cells.collect();
    div()
        .relative()
        .w(px(width))
        .h(px(PITCH))
        .children(cells)
        .into_any_element()
}

/// A square and a bar that change places, moved by the same code as on the deck.
fn morph_preview((width, height): (f32, f32), ms: u64, replay: usize, theme: Theme) -> AnyElement {
    let hex = |color: gpui::Rgba| {
        let part = |part: f32| (part * 255.).round() as u8;
        let (red, green, blue) = (part(color.r), part(color.g), part(color.b));
        format!("#{red:02x}{green:02x}{blue:02x}")
    };
    let shape = |(x, y, width, height): (f32, f32, f32, f32), color| Figure::Box {
        area: Area {
            x,
            y,
            width,
            height,
        },
        color: hex(color),
        radius: 4.,
    };
    let scene = |shapes| Scene {
        drawing: Drawing {
            shapes,
            ..Drawing::default()
        },
        width: width as u32,
        height: height as u32,
        is_clear: false,
    };
    let (quiet, strong) = (theme.track, theme.accent);
    let from = [
        shape((3., 3., 26., 26.), quiet),
        shape((37., 11., 56., 10.), strong),
    ];
    let to = [
        shape((67., 3., 26., 26.), strong),
        shape((3., 3., 56., 26.), quiet),
    ];
    let morph = Morph::new(scene(from.to_vec()), scene(to.to_vec()));
    let picture = div().relative().w(px(width)).h(px(height));
    let Some(morph) = morph else {
        return picture.into_any_element();
    };
    let draw = move |picture: Div, part: f32| {
        let shapes = morph.at(part).drawing.shapes.into_iter();
        let shapes = shapes.filter_map(|shape| {
            let Figure::Box {
                area,
                color,
                radius,
            } = shape
            else {
                return None;
            };
            let shape = div().absolute().left(px(area.x)).top(px(area.y));
            let shape = shape.w(px(area.width)).h(px(area.height));
            Some(shape.rounded(px(radius)).bg(theme::color(&color)?))
        });
        picture.children(shapes)
    };
    let name = SharedString::from(format!("morph {ms} {replay}"));
    let time = Animation::new(Duration::from_millis(ms));
    picture.with_animation(name, time, draw).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spot::tests::item;

    #[test]
    fn a_slideshow_takes_whole_widgets() {
        let widget = |id: &str, x| usrdeck_core::model::Widget {
            x,
            width: 150,
            dials: Vec::new(),
            item: item(id),
        };
        let page = Page {
            strip: vec![widget("a", 0), widget("b", 200), widget("c", 500)],
            ..Page::default()
        };
        let shape = Shape::default();
        let spots = [
            Spot::Key(5),
            Spot::Key(1),
            Spot::Widget("a".into()),
            Spot::Widget("b".into()),
        ];
        let (keys, stretch) = spaces(&page, shape, &spots);
        assert_eq!(keys, [1, 5]);
        assert_eq!(stretch, Some(Stretch { x: 0, width: 350 }));
        assert_eq!(spaces(&page, shape, &[Spot::Dial(1)]), (vec![], None));

        let mut page = Page::default();
        let mut bars = item("bars");
        bars.size.columns = 3;
        page.keys.insert(4, bars);
        assert_eq!(spaces(&page, shape, &[Spot::Key(4)]).0, [4, 5, 6]);
    }
}
