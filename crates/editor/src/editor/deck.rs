// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The deck in the right proportions, with what is on it now.

use gpui::{
    AnyElement, BoxShadow, CursorStyle, Div, ExternalPaths, MouseButton, MouseDownEvent, Rgba,
    Stateful, canvas, div, img, rgb,
};
use usrdeck_core::model::Widget;
use usrdeck_core::show::{Show, Stretch};

use super::drag::{AnyIcon, Dragged, target};
use super::*;
use crate::icon::Icon;
use crate::theme::Theme;
use crate::widgets::tip;

/// In pixels of the strip. A key has this much room for itself, unless more of them have to fit
/// above the strip.
const PITCH: f32 = 200.;
/// Parts of that.
pub(super) const KEY: f32 = 0.68;
pub(super) const ROW: f32 = 0.82;
const LANE: f32 = 48.;
/// The icon at the bottom of the lane.
const LINK: f32 = 20.;
/// From the strip to the bend of a line that goes sideways.
const BEND: f32 = 6.;
const DIAL: f32 = 96.;
const EDGE: f32 = 30.;
/// Icons beside places that belong to a slideshow or to all pages.
pub(super) const MARK: f32 = 12.;

/// Keys that are off are black on the real deck, in both themes.
pub(super) const OFF: u32 = 0x0c0c0c;

/// Lengths of the drawing for one window size.
#[derive(Clone, Copy)]
pub(super) struct Scale(f32);

impl Scale {
    /// As large as fits, without making keys larger than the pictures on them.
    pub(super) fn fitting(shape: Shape, width: f32, height: f32) -> Self {
        let wide = width_of(shape) + 2. * EDGE;
        let high = height_of(shape) + 2. * EDGE;
        let scale = (width / wide).min(height / high).clamp(0.3, 0.95);
        // So that columns have whole pixels too, and lie below each other everywhere.
        Self((scale * 100.).floor() / 100.)
    }

    /// Keys that are this large.
    pub(super) fn of_keys(shape: Shape, size: f32) -> Self {
        Self(size / (KEY * pitch(shape)))
    }

    pub(super) fn width(self, shape: Shape) -> f32 {
        // With the border.
        f32::from(self.of(width_of(shape)) + self.of(EDGE) * 2.) + 2.
    }

    pub(super) fn of(self, length: f32) -> Pixels {
        // Whole pixels, so all gaps look the same.
        px((length * self.0).round())
    }
}

fn width_of(shape: Shape) -> f32 {
    shape
        .strip
        .map_or(PITCH * f32::from(shape.columns), |strip| strip.width as f32)
}

pub(super) fn pitch(shape: Shape) -> f32 {
    width_of(shape) / f32::from(shape.columns)
}

fn height_of(shape: Shape) -> f32 {
    let strip = if shape.strip.is_some() {
        shape.strip_height as f32 + 12.
    } else {
        0.
    };
    let dials = if shape.dials > 0 { LANE + DIAL } else { 0. };
    f32::from(shape.rows) * ROW * pitch(shape) + strip + dials
}

impl Editor {
    pub(super) fn deck(&self, scale: Scale, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(page) = self.document.page() else {
            return div().into_any_element();
        };
        let shape = self.shape;
        let pitch = pitch(shape);
        let spread = self.spread();
        let rows = (0..shape.rows).map(|row| {
            let keys = (0..shape.columns).map(|column| {
                let key = row * shape.columns + column;
                div()
                    .w(scale.of(pitch))
                    .relative()
                    .flex()
                    .justify_center()
                    .group(SharedString::from(format!("around key {key}")))
                    .child(self.key(key, spread.owner(key), scale, theme, cx))
                    .children(self.span_handles(key, &spread, scale, theme, cx))
                    .children(self.key_mark(page, key, theme).map(|mark| {
                        // In the space between two keys.
                        let edge = scale.of((1. - KEY) * pitch / 2.) - px(MARK + 7.);
                        mark.absolute().top_0().right(edge.max(px(0.)))
                    }))
            });
            let keys: Vec<_> = keys.collect();
            div().h(scale.of(ROW * pitch)).flex().children(keys)
        });
        let rows: Vec<_> = rows.collect();
        let bounds = self.keys_bounds.clone();
        let area = canvas(move |area, _, _| bounds.set(area), |_, _, _, _| {});
        let rows = div()
            .relative()
            .flex_none()
            .child(area.absolute().size_full())
            .children(rows);
        div()
            .id("deck")
            .debug_selector(|| "deck".into())
            .key_context("Deck")
            .track_focus(&self.deck_focus)
            .flex()
            .flex_none()
            .flex_col()
            .items_center()
            .p(scale.of(EDGE))
            .rounded(px(18.))
            .bg(theme.raised)
            .border_1()
            .border_color(theme.border)
            .focus_visible(|deck| deck.border_color(theme.muted))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::duplicate))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(|this, _: &GoLeft, _, cx| this.go(-1, 0, cx)))
            .on_action(cx.listener(|this, _: &GoRight, _, cx| this.go(1, 0, cx)))
            .on_action(cx.listener(|this, _: &GoUp, _, cx| this.go(0, -1, cx)))
            .on_action(cx.listener(|this, _: &GoDown, _, cx| this.go(0, 1, cx)))
            .on_action(cx.listener(|this, _: &ExtendLeft, _, cx| this.extend(-1, 0, cx)))
            .on_action(cx.listener(|this, _: &ExtendRight, _, cx| this.extend(1, 0, cx)))
            .on_action(cx.listener(|this, _: &ExtendUp, _, cx| this.extend(0, -1, cx)))
            .on_action(cx.listener(|this, _: &ExtendDown, _, cx| this.extend(0, 1, cx)))
            .on_action(cx.listener(|this, _: &MoveLeft, window, cx| this.nudge(-1, 0, window, cx)))
            .on_action(cx.listener(|this, _: &MoveRight, window, cx| this.nudge(1, 0, window, cx)))
            .on_action(cx.listener(|this, _: &MoveUp, window, cx| this.nudge(0, -1, window, cx)))
            .on_action(cx.listener(|this, _: &MoveDown, window, cx| this.nudge(0, 1, window, cx)))
            .on_action(cx.listener(|this, _: &Narrower, _, cx| this.resize_by(-NUDGE, cx)))
            .on_action(cx.listener(|this, _: &Wider, _, cx| this.resize_by(NUDGE, cx)))
            .on_action(cx.listener(Self::edit_item))
            .on_action(cx.listener(Self::menu_by_key))
            .child(rows)
            .when(shape.strip.is_some(), |deck| {
                deck.child(self.touch_strip(page, scale, theme, cx))
            })
            .when(shape.dials > 0, |deck| {
                deck.child(self.links(page, scale, theme, cx))
                    .child(self.dials(page, scale, theme, cx))
            })
            .into_any_element()
    }

    /// The picture from the deck, or the icon until there is one.
    pub(super) fn face(&self, item: &Item, scale: Scale, height: f32) -> AnyElement {
        if let Some(picture) = self.pictures.get(&item.id) {
            let size = picture.image.size(0);
            // As wide as it was drawn, also while the widget is being resized.
            let width = i32::from(size.width) as f32 / i32::from(size.height).max(1) as f32;
            return img(Arc::clone(&picture.image))
                // Inside of the border. The tile cuts off what is outside, but not in its corners.
                .h(scale.of(height) - px(2.))
                .w(scale.of(width * height) - px(2.))
                .flex_none()
                .rounded(px(7.))
                .into_any_element();
        }
        let color = item.look.color.as_deref().and_then(theme::color);
        let color = color.unwrap_or(rgb(0xf2f2f2));
        let icon_color = item.look.icon_color.as_deref().and_then(theme::color);
        let title = item.look.title.clone().filter(|_| !item.look.hide_title);
        let size = f32::from(scale.of(height)) * if title.is_some() { 0.38 } else { 0.46 };
        div()
            .size_full()
            .rounded(px(7.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(5.))
            .overflow_hidden()
            .when_some(
                item.look.background.as_deref().and_then(theme::color),
                |face, color| face.bg(color),
            )
            .child(self.icon_of(item)(size, icon_color.unwrap_or(color)))
            .children(title.map(|title| {
                div()
                    .max_w_full()
                    .px(px(4.))
                    .truncate()
                    .text_size(px(11.))
                    .text_color(color)
                    .child(title)
            }))
            .into_any_element()
    }

    pub(super) fn icon_of(&self, item: &Item) -> AnyIcon {
        let own = item.look.icon.clone();
        let name = own.or_else(|| self.info(&item.action).map(|info| info.icon.clone()));
        match name {
            Some(name) => self.icons.get(&name),
            None => Rc::new(|size, color| Icon::PuzzlePiece.draw(size, color).into_any_element()),
        }
    }

    fn key(
        &self,
        key: u8,
        owner: u8,
        scale: Scale,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // Another key can have an item that covers this one too.
        let spot = Spot::Key(owner);
        let is_covered = owner != key;
        let item = self.item(&Spot::Key(key));
        let height = KEY * pitch(self.shape);
        let size = scale.of(height);
        let tile = self
            .place(
                ("key", usize::from(key)),
                spot.clone(),
                Spot::Key(key),
                theme,
                cx,
            )
            .debug_selector(|| format!("key {key}"))
            .size(size)
            .rounded(px(10.));
        let Some(item) = item else {
            let page = self.document.page();
            let controlled = self.controlled(&spot).filter(|_| !is_covered);
            // Of a slide, of a widget that it controls, or of a widget that borrows the keys.
            let has_picture = is_covered
                || controlled.is_some()
                || self.panel.is_some()
                || self.is_on_picture(key);
            let picture = page.filter(|_| has_picture);
            let picture = picture.and_then(|page| self.pictures.get(&empty_key(page, key)));
            let note = self.control_note(&spot).filter(|_| !is_covered);
            let controlled = controlled.filter(|_| picture.is_none());
            // Dim, because it belongs to the widget.
            let icon = controlled.map(|item| {
                let icon = self.icon_of(item)(f32::from(size) * 0.4, rgb(0xf2f2f2));
                div().opacity(0.4).child(icon)
            });
            let tile = tile.children(icon);
            // An empty place of a slideshow or a block takes all of it along.
            let can_drag = is_covered || self.group_of(&spot).is_some();
            let tile = tile.when(can_drag, |tile| {
                let icon: AnyIcon = Rc::new(|_, _| div().into_any_element());
                tile.on_drag(Dragged::Item(spot), self.ghost(icon, None, (size, size)))
            });
            let tile = tile.when_some(note, |tile, note| tile.tooltip(tip(note)));
            return tile.children(picture.map(|picture| {
                img(Arc::clone(&picture.image))
                    .debug_selector(|| format!("picture on key {key}"))
                    .size(size - px(2.))
                    .flex_none()
                    .rounded(px(9.))
            }));
        };
        let picture = self.pictures.get(&item.id).map(|p| Arc::clone(&p.image));
        let ghost = self.ghost(self.icon_of(item), picture, (size, size));
        tile.child(self.face(item, scale, height))
            .on_drag(Dragged::Item(spot), ghost)
    }

    /// Whether the open slide of a slideshow has a picture behind this key.
    fn is_on_picture(&self, key: u8) -> bool {
        let show = self.document.page().and_then(|page| page.show_on_key(key));
        let show = show.and_then(|show| self.document.show(&show.id));
        let slide = show.and_then(|show| show.slide(self.document.open_slide(&show.id)));
        slide.is_some_and(|slide| slide.picture.is_some())
    }

    /// Whether a key belongs to a slideshow or is on all pages.
    fn key_mark(&self, page: &Page, key: u8, theme: Theme) -> Option<Stateful<Div>> {
        if let Some(show) = page.show_on_key(key) {
            return Some(self.show_mark(show, ("show on key", usize::from(key)), theme));
        }
        if let Some(block) = page.block_on_key(key) {
            return Some(self.block_mark(block, ("block on key", usize::from(key)), theme));
        }
        let item = page.keys.get(&key)?;
        if self.document.is_pinned(&item.id) {
            return Some(pin_mark(("pin on key", usize::from(key)), theme));
        }
        self.link_mark(&Spot::Key(key), ("link of key", usize::from(key)), theme)
    }

    /// The sign of an item that a dial or key somewhere else controls.
    fn link_mark(
        &self,
        spot: &Spot,
        id: impl Into<gpui::ElementId>,
        theme: Theme,
    ) -> Option<Stateful<Div>> {
        let note = self.link_note(spot)?;
        let color = if self.selected.contains(spot) {
            theme.accent
        } else {
            theme.muted
        };
        let mark = div().id(id).child(Icon::LinkSimple.draw(MARK, color));
        Some(mark.tooltip(tip(note)))
    }

    fn show_mark(
        &self,
        show: &Show,
        id: impl Into<gpui::ElementId>,
        theme: Theme,
    ) -> Stateful<Div> {
        let is_chosen = self
            .chosen_show()
            .is_some_and(|chosen| chosen.id == show.id);
        let color = if is_chosen { theme.accent } else { theme.muted };
        div()
            .id(id)
            .child(Icon::Slideshow.draw(MARK, color))
            .tooltip(tip(show.name.clone()))
    }

    /// What keys and dials have in common: selection, menu and dropping on `target_spot`.
    fn place(
        &self,
        id: impl Into<gpui::ElementId>,
        spot: Spot,
        target_spot: Spot,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let owner = self.owner_spot(&target_spot);
        // While somebody drags the edge of an item, the ring shows what it would cover.
        let held = match target_spot {
            Spot::Key(key) => self.would_cover(key),
            _ => None,
        };
        let is_selected = held.unwrap_or_else(|| self.selected.contains(&owner));
        let is_end = !is_selected && self.is_other_end(&owner);
        let (menu_spot, file_spot) = (spot.clone(), spot.clone());
        let border = if theme.dark { theme.border } else { rgb(OFF) };
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .bg(rgb(OFF))
            .border_1()
            .border_color(border)
            .cursor_pointer()
            .when(!is_selected, |tile| {
                tile.hover(|tile| tile.border_color(theme.muted))
            })
            .when(is_selected, |tile| {
                tile.shadow(ring(theme.accent, theme.raised))
            })
            .when(is_end, |tile| {
                tile.shadow(ring(Self::end_color(theme), theme.raised))
            })
            .on_click(
                cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.click(spot.clone(), event.modifiers(), window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.item_menu(menu_spot.clone(), event.position, window, cx);
                }),
            )
            .drag_over::<Dragged>(move |style, _, _, _| target(style, theme))
            .on_drop(cx.listener(move |this, dragged: &Dragged, window, cx| {
                cx.stop_propagation();
                this.drop_on(target_spot.clone(), dragged, window, cx);
            }))
            .drag_over::<ExternalPaths>(move |style, _, _, _| target(style, theme))
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                this.drop_files(file_spot.clone(), paths, cx);
            }))
    }

    // The touch strip

    fn touch_strip(
        &self,
        page: &Page,
        scale: Scale,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(strip) = self.strip() else {
            return div().into_any_element();
        };
        let height = self.shape.strip_height as f32;
        let bounds = self.strip_bounds.clone();
        let is_busy = cx.has_active_drag() || self.resizing.is_some();
        let lines = (1..strip.width / strip.grid.max(1)).map(|line| {
            div()
                .absolute()
                .top_0()
                .h_full()
                .w(px(1.))
                .left(scale.of((line * strip.grid) as f32))
                .bg(rgb(0x3a3a3a))
        });
        let lines: Vec<_> = lines.filter(|_| is_busy).collect();
        let widgets = page
            .strip
            .iter()
            .map(|widget| self.widget(widget, scale, theme, cx));
        let widgets: Vec<_> = widgets.collect();
        let gap = self.selected.iter().find_map(|spot| match spot {
            Spot::Gap(x) => {
                let left = i64::from(*x) - i64::from(strip.grid) / 2;
                strip::fit(page, strip, left, strip.grid, None, true)
            }
            _ => None,
        });
        // Rings are drawn outside of what they belong to, so nothing here cuts them off.
        let mark = |(x, width): (u32, u32)| {
            div()
                .absolute()
                .top_0()
                .left(scale.of(x as f32))
                .w(scale.of(width as f32))
                .h(scale.of(height))
                .rounded(px(8.))
        };
        let hint = self.hint.as_ref().and_then(|hint| match hint {
            Hint::Room { x, width } => Some((*x, *width)),
            Hint::Widget(id) => {
                let widget = page.strip.iter().find(|widget| widget.item.id == *id)?;
                Some((widget.x, widget.width))
            }
        });
        // Above the strip, over the whole part of a slideshow or a block.
        let line = |part: Stretch, color: Rgba, icon: Stateful<Div>| {
            div()
                .absolute()
                .top(px(-MARK - 4.))
                .left(scale.of(part.x as f32))
                .w(scale.of(part.width as f32))
                .h(px(MARK))
                .flex()
                .items_center()
                .gap(px(6.))
                .child(icon)
                .child(div().flex_1().h(px(2.)).bg(color))
        };
        let chosen_block = self.chosen_block().map(|block| &block.id);
        let blocks = page.blocks.iter().filter_map(|block| {
            let is_chosen = chosen_block == Some(&block.id);
            let color = if is_chosen { theme.accent } else { theme.track };
            let icon = self.block_mark(block, SharedString::from(block.id.clone()), theme);
            Some(line(block.strip?, color, icon))
        });
        let marks = page.shows.iter().filter_map(|show| {
            let part = show.strip?;
            let is_chosen = self
                .chosen_show()
                .is_some_and(|chosen| chosen.id == show.id);
            let color = if is_chosen { theme.accent } else { theme.track };
            let icon = self.show_mark(show, SharedString::from(show.id.clone()), theme);
            Some(line(part, color, icon))
        });
        let marks: Vec<_> = marks.chain(blocks).collect();
        let pins = page
            .strip
            .iter()
            .filter(|widget| self.document.is_pinned(&widget.item.id));
        let pins: Vec<_> = pins
            .map(|widget| {
                pin_mark(
                    SharedString::from(format!("pin of {}", widget.item.id)),
                    theme,
                )
                .absolute()
                .top(px(-MARK - 4.))
                .left(scale.of((widget.x + widget.width) as f32) - px(MARK + 2.))
            })
            .collect();
        let links = page.strip.iter().filter_map(|widget| {
            let id = &widget.item.id;
            let name = SharedString::from(format!("link of {id}"));
            let mark = self.link_mark(&Spot::Widget(id.clone()), name, theme)?;
            // Beside the pin.
            let pin = if self.document.is_pinned(id) {
                MARK + 6.
            } else {
                0.
            };
            let right = scale.of((widget.x + widget.width) as f32);
            Some(
                mark.absolute()
                    .top(px(-MARK - 4.))
                    .left(right - px(MARK + 2. + pin)),
            )
        });
        let links: Vec<_> = links.collect();
        // On the deck there is only the panel then, so nothing marks what lies below it.
        let is_covered = self.panel.is_some()
            && self
                .on_deck
                .as_ref()
                .is_some_and(|(_, open)| *open == page.id);
        let has_picture = is_covered
            || page.strip_background.is_some()
            || page.shows.iter().any(|show| {
                let open = self.document.open_slide(&show.id);
                let slide = self
                    .document
                    .show(&show.id)
                    .and_then(|show| show.slide(open));
                show.strip.is_some() && slide.is_some_and(|slide| slide.picture.is_some())
            });
        let behind = has_picture
            .then(|| self.pictures.get(&whole_strip(&page.id)))
            .flatten();
        let behind = behind.map(|picture| {
            img(Arc::clone(&picture.image))
                .absolute()
                .top_0()
                .left_0()
                .w(scale.of(strip.width as f32))
                .h(scale.of(height))
                .rounded(px(8.))
        });
        let is_behind_selected = self.selected.contains(&Spot::Background);
        div()
            .id("strip")
            .when(is_behind_selected && !is_covered, |strip| {
                strip.shadow(ring(theme.accent, theme.raised))
            })
            .debug_selector(|| "strip".into())
            .relative()
            .flex_none()
            .w(scale.of(strip.width as f32))
            .h(scale.of(height))
            .rounded(px(8.))
            .bg(rgb(OFF))
            .child(
                canvas(move |area, _, _| bounds.set(area), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            )
            .children(behind)
            .when(!is_covered, |strip| {
                strip
                    .children(lines)
                    .children(marks)
                    .children(pins)
                    .children(links)
                    .children(gap.map(|gap| {
                        mark(gap)
                            .shadow(ring(theme.accent, theme.raised))
                            .bg(rgb(OFF))
                    }))
                    .children(widgets)
            })
            .children(hint.map(|place| {
                mark(place)
                    .debug_selector(|| "hint".into())
                    .border_2()
                    .border_color(theme.accent)
            }))
            .on_click(
                cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    cx.stop_propagation();
                    if let Some(spot) = this.spot_on_strip(event.position().x) {
                        this.click(spot, event.modifiers(), window, cx);
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    if let Some(spot) = this.spot_on_strip(event.position.x) {
                        this.item_menu(spot, event.position, window, cx);
                    }
                }),
            )
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                if let Some(spot) = this.spot_on_strip(window.mouse_position().x) {
                    this.drop_files(spot, paths, cx);
                }
            }))
            .on_drag_move(cx.listener(Self::drag_over_strip))
            .on_drop(cx.listener(|this, dragged: &Dragged, window, cx| {
                this.drop_on_strip(dragged, window, cx);
            }))
            .into_any_element()
    }

    /// What is at this place of the window, also below a panel.
    fn spot_on_strip(&self, at: Pixels) -> Option<Spot> {
        let x = self.on_strip(at)?.max(0.) as u32;
        let widget = self.document.page().and_then(|page| {
            let widget = page.widget_at(x)?;
            Some(Spot::Widget(widget.item.id.clone()))
        });
        Some(widget.unwrap_or(Spot::Gap(x)))
    }

    fn widget(
        &self,
        widget: &Widget,
        scale: Scale,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = widget.item.id.clone();
        let spot = Spot::Widget(id.clone());
        let held = self.resizing.as_ref().filter(|held| held.id == id);
        let (x, width) = held.map_or((widget.x, widget.width), |held| held.place);
        let height = self.shape.strip_height as f32;
        let is_selected = self.selected.contains(&spot);
        let picture = self.pictures.get(&id).map(|p| Arc::clone(&p.image));
        let size = (scale.of(width as f32), scale.of(height));
        let ghost = self.ghost(self.icon_of(&widget.item), picture, size);
        let group = SharedString::from(format!("widget {id}"));
        let handles = [Edge::Left, Edge::Right].map(|edge| {
            let id = id.clone();
            let bar = div()
                .w(px(4.))
                .h(px(22.))
                .rounded(px(2.))
                .bg(theme.accent)
                .when(!is_selected, |bar| {
                    bar.invisible()
                        .group_hover(group.clone(), |bar| bar.visible())
                });
            div()
                .id(if edge == Edge::Left {
                    "left edge"
                } else {
                    "right edge"
                })
                .debug_selector(|| {
                    let side = if edge == Edge::Left { "left" } else { "right" };
                    format!("{side} edge {}", widget.x)
                })
                .absolute()
                .top_0()
                .h_full()
                .w(px(10.))
                .map(|handle| match edge {
                    Edge::Left => handle.left_0(),
                    Edge::Right => handle.right_0(),
                })
                .flex()
                .items_center()
                .justify_center()
                .cursor(CursorStyle::ResizeLeftRight)
                .child(bar)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        // Otherwise the widget itself would be dragged.
                        cx.stop_propagation();
                        window.focus(&this.deck_focus, cx);
                        this.grab_edge(&id, edge, cx);
                    }),
                )
                // The handle follows the mouse, so letting go of it is a click on it.
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.end_resize(cx);
                }))
        });
        // The strip finds out itself what a drop on a widget means.
        let menu_spot = spot.clone();
        let click_spot = spot.clone();
        div()
            .id(group.clone())
            .group(group)
            .debug_selector(|| format!("widget {}", widget.x))
            .absolute()
            .top_0()
            .left(scale.of(x as f32))
            .w(size.0)
            .h(size.1)
            .rounded(px(8.))
            .overflow_hidden()
            .bg(rgb(OFF))
            .border_1()
            .border_color(rgb(0x2a2a2a))
            .flex()
            .items_center()
            .cursor_pointer()
            .when(!is_selected, |tile| {
                tile.hover(|tile| tile.border_color(theme.muted))
            })
            .when(is_selected, |tile| {
                tile.shadow(ring(theme.accent, theme.raised))
            })
            .when(!is_selected && self.is_other_end(&spot), |tile| {
                tile.shadow(ring(Self::end_color(theme), theme.raised))
            })
            .child(self.face(&widget.item, scale, height))
            .on_click(
                cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.click(click_spot.clone(), event.modifiers(), window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.item_menu(menu_spot.clone(), event.position, window, cx);
                }),
            )
            // A drag starts only after some pixels, so the place of the press is kept.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, _| {
                    let at = this.on_strip(event.position.x).unwrap_or_default();
                    this.grab = at - x as f32;
                }),
            )
            .on_drag(Dragged::Item(spot), ghost)
            .children(handles)
    }

    // Dials

    /// Lines from the dials to their widgets. A click makes or ends a link.
    fn links(&self, page: &Page, scale: Scale, theme: Theme, cx: &mut Context<Self>) -> Div {
        let chosen = match self.selected.as_slice() {
            [Spot::Widget(id)] => Some(id.clone()),
            _ => None,
        };
        // The line has to be seen above the icon in small windows too.
        let lane = scale.of(LANE).max(px(LINK + BEND + 10.));
        let column = width_of(self.shape) / f32::from(self.shape.dials.max(1));
        let links = (0..self.shape.dials).map(|dial| {
            let middle = (f32::from(dial) + 0.5) * column;
            let linked = page
                .strip
                .iter()
                .find(|widget| widget.dials.contains(&dial));
            let below = page.widget_at(middle as u32);
            let goal = chosen
                .clone()
                .or_else(|| linked.or(below).map(|widget| widget.item.id.clone()));
            let is_on = linked.is_some_and(|widget| Some(&widget.item.id) == goal.as_ref());
            let name = goal.as_ref().and_then(|id| {
                let item = self.item(&Spot::Widget(id.clone()))?;
                Some(self.name_of(item))
            });
            let group = SharedString::from(format!("link {dial}"));
            let color = if is_on && chosen.is_some() {
                theme.accent
            } else {
                theme.muted
            };
            let is_shown = linked.is_some() || chosen.is_some();
            let button = div()
                .id(group.clone())
                .group(group.clone())
                .debug_selector(|| format!("link {dial}"))
                .absolute()
                .top_0()
                .left(scale.of(middle) - px(20.))
                .w(px(40.))
                .h(lane)
                .flex()
                .items_end()
                .justify_center()
                .child(
                    div()
                        .size(px(LINK))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(5.))
                        .bg(theme.raised)
                        .when(!is_shown, |icon| {
                            icon.invisible()
                                .group_hover(group.clone(), |icon| icon.visible())
                        })
                        .group_hover(group, |icon| icon.bg(theme.hover))
                        .child(
                            Icon::LinkSimple
                                .draw(14., if linked.is_some() { color } else { theme.track }),
                        ),
                );
            let line = linked.map(|widget| {
                // Straight up below the widget, else to its nearest place.
                let (from, to) = (widget.x as f32, (widget.x + widget.width) as f32);
                let is_below = (from + 2. ..=to - 2.).contains(&middle);
                let end = middle.clamp(from + 8., (to - 8.).max(from + 8.));
                let (start, end) = (scale.of(middle) - px(1.), scale.of(end) - px(1.));
                let part = |left: Pixels, top: f32, width: Pixels, height: Pixels| {
                    let part = div().absolute().bg(color);
                    part.left(left).top(px(top)).w(width).h(height)
                };
                let up = lane - px(LINK);
                if is_below {
                    return div().child(part(start, 0., px(2.), up));
                }
                div()
                    .child(part(start, BEND, px(2.), up - px(BEND)))
                    .child(part(
                        start.min(end),
                        BEND,
                        (end - start).abs() + px(2.),
                        px(2.),
                    ))
                    .child(part(end, 0., px(2.), px(BEND)))
            });
            let button = match (goal, name) {
                (Some(goal), Some(name)) => {
                    let number = dial + 1;
                    let text = if is_on {
                        format!("Unlink dial {number} from {name}")
                    } else {
                        format!("Link dial {number} to {name}")
                    };
                    button
                        .cursor_pointer()
                        .tooltip(tip(text))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            window.focus(&this.deck_focus, cx);
                            this.document
                                .change_page(None, |page| strip::toggle_link(page, &goal, dial));
                            this.changed(cx);
                        }))
                        .into_any_element()
                }
                _ => div().into_any_element(),
            };
            div().children(line).child(button)
        });
        let links: Vec<_> = links.collect();
        div()
            .relative()
            .flex_none()
            .w(scale.of(width_of(self.shape)))
            .h(lane)
            .children(links)
    }

    fn dials(&self, page: &Page, scale: Scale, theme: Theme, cx: &mut Context<Self>) -> Div {
        let column = width_of(self.shape) / f32::from(self.shape.dials.max(1));
        let dials = (0..self.shape.dials).map(|dial| {
            // A linked dial leads to its widget, which gets the turns.
            let spot = self.spot_of_dial(dial);
            let is_linked = matches!(spot, Spot::Widget(_));
            let item = page.dials.get(&dial).filter(|_| !is_linked);
            let size = scale.of(DIAL);
            let inner = f32::from(size) * 0.36;
            let knob = self
                .place(
                    ("dial", usize::from(dial)),
                    spot,
                    Spot::Dial(dial),
                    theme,
                    cx,
                )
                .debug_selector(|| format!("dial {dial}"))
                .size(size)
                .rounded_full()
                .border_4()
                .border_color(rgb(0x2c2c2c))
                .bg(rgb(0x191919));
            let knob = match item {
                Some(item) => {
                    let color = item.look.icon_color.as_ref().or(item.look.color.as_ref());
                    let color = color.and_then(|color| theme::color(color));
                    let ghost = self.ghost(self.icon_of(item), None, (size, size));
                    knob.child(self.icon_of(item)(inner, color.unwrap_or(rgb(0xf2f2f2))))
                        .on_drag(Dragged::Item(Spot::Dial(dial)), ghost)
                }
                None => {
                    let spot = Spot::Dial(dial);
                    let controlled = self.controlled(&spot).map(|item| {
                        let icon = self.icon_of(item)(inner, rgb(0xf2f2f2));
                        div().opacity(0.4).child(icon)
                    });
                    let knob = knob.children(controlled);
                    let note = self.control_note(&spot);
                    knob.when_some(note, |knob, note| knob.tooltip(tip(note)))
                }
            };
            let place = Spot::Dial(dial);
            let ring = if self.selected.contains(&place) {
                Some(theme.accent)
            } else {
                self.is_other_end(&place).then(|| Self::end_color(theme))
            };
            // A shadow around a circle would not be round.
            let ring = ring.map(|color| {
                div()
                    .absolute()
                    .inset(px(-4.))
                    .rounded_full()
                    .border_2()
                    .border_color(color)
            });
            div().w(scale.of(column)).flex().justify_center().child(
                div()
                    .relative()
                    .children(ring)
                    .child(knob.shadow(Vec::new()))
                    .children(page.block_on_dial(dial).map(|block| {
                        let mark = ("block on dial", usize::from(dial));
                        self.block_mark(block, mark, theme)
                            .absolute()
                            .top_0()
                            .right(px(-MARK - 4.))
                    })),
            )
        });
        let dials: Vec<_> = dials.collect();
        div().flex().flex_none().children(dials)
    }
}

fn pin_mark(id: impl Into<gpui::ElementId>, theme: Theme) -> Stateful<Div> {
    div()
        .id(id)
        .child(Icon::PushPin.draw(MARK, theme.muted))
        .tooltip(tip("On all pages"))
}

/// Around something selected, with a small gap.
fn ring(color: Rgba, gap: Rgba) -> Vec<BoxShadow> {
    let ring = |color: Rgba, spread: f32| {
        BoxShadow::new(px(0.), px(0.), color.into()).spread_radius(px(spread))
    };
    vec![ring(color, 4.), ring(gap, 2.)]
}
