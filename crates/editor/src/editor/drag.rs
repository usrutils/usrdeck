// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Dragging actions, items and the edges of widgets.

use gpui::{AnyElement, DragMoveEvent, ExternalPaths, div};

use super::slideshow::is_picture;
use super::*;
use crate::theme::Theme;

#[derive(Clone)]
pub(super) enum Dragged {
    Action(Rc<ActionInfo>),
    Item(Spot),
}

/// Where something would land on the strip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Hint {
    Room {
        x: u32,
        width: u32,
    },
    /// Over a widget: it changes places with a dragged item, a new action takes its place.
    Widget(String),
}

/// What hangs on the mouse.
pub(super) struct Ghost {
    pub picture: Option<Arc<RenderImage>>,
    pub icon: AnyIcon,
    pub width: Pixels,
    pub height: Pixels,
    /// From the top left corner of what was grabbed to that of the ghost.
    pub offset: Point<Pixels>,
}

pub(super) type AnyIcon = Rc<dyn Fn(f32, gpui::Rgba) -> AnyElement>;

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let white = gpui::rgb(0xffffff);
        let size = f32::from(self.height) * 0.42;
        div().pl(self.offset.x).pt(self.offset.y).child(
            div()
                .w(self.width)
                .h(self.height)
                .rounded(px(9.))
                .overflow_hidden()
                .bg(gpui::black())
                .opacity(0.85)
                .flex()
                .items_center()
                .justify_center()
                .map(|ghost| match &self.picture {
                    Some(picture) => ghost.child(gpui::img(Arc::clone(picture)).size_full()),
                    None => ghost.child((self.icon)(size, white)),
                }),
        )
    }
}

impl Editor {
    /// From the window to pixels of the strip.
    pub(super) fn on_strip(&self, at: Pixels) -> Option<f32> {
        let bounds = self.strip_bounds.get();
        let strip = self.strip()?;
        (bounds.size.width > px(0.))
            .then(|| (at - bounds.left()) / bounds.size.width * strip.width as f32)
    }

    pub(super) fn drag_over_strip(
        &mut self,
        event: &DragMoveEvent<Dragged>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hint = if event.bounds.contains(&event.event.position) {
            let dragged = event.drag(cx).clone();
            let modifiers = event.event.modifiers;
            self.find_hint(&dragged, event.event.position.x, modifiers)
        } else {
            None
        };
        if self.hint != hint {
            self.hint = hint;
            cx.notify();
        }
    }

    fn find_hint(&self, dragged: &Dragged, at: Pixels, modifiers: gpui::Modifiers) -> Option<Hint> {
        let (page, strip) = (self.document.page()?, self.strip()?);
        let mouse = self.on_strip(at)?.max(0.);
        let snap = !modifiers.shift;
        let below = page.widget_at(mouse as u32);
        let (width, left, except) = match dragged {
            Dragged::Action(info) => {
                if !info.places.contains(&Place::Strip) {
                    return None;
                }
                let width = info.width.max(strip::MIN_WIDTH);
                (width, mouse - width as f32 / 2., None)
            }
            Dragged::Item(Spot::Widget(id)) => {
                let widget = page.strip.iter().find(|widget| widget.item.id == *id)?;
                let except = (!modifiers.control).then_some(id.as_str());
                (widget.width, mouse - self.grab, except)
            }
            Dragged::Item(spot) => {
                let item = self.item(spot)?;
                if !Self::fits(&self.actions, item, Place::Strip) {
                    return None;
                }
                let width = Self::width_of(&self.actions, &item.action);
                (width, mouse - width as f32 / 2., None)
            }
        };
        if let Some(widget) = below.filter(|widget| Some(widget.item.id.as_str()) != except) {
            return Some(Hint::Widget(widget.item.id.clone()));
        }
        let (x, width) = strip::fit(page, strip, left.round() as i64, width, except, snap)?;
        Some(Hint::Room { x, width })
    }

    pub(super) fn drop_on_strip(
        &mut self,
        dragged: &Dragged,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The keys can have changed since the last movement.
        let at = window.mouse_position().x;
        let hint = self.find_hint(dragged, at, window.modifiers());
        self.hint = None;
        let copy = window.modifiers().control;
        match (hint, dragged) {
            (Some(Hint::Widget(id)), _) => self.drop_on(Spot::Widget(id), dragged, window, cx),
            (Some(Hint::Room { x, width }), Dragged::Item(Spot::Widget(id))) if !copy => {
                if let Some(strip) = self.strip() {
                    self.document
                        .change_page(None, |page| strip::place(page, strip, id, (x, width)));
                }
                self.selected = vec![Spot::Widget(id.clone())];
                self.changed(cx);
            }
            (Some(Hint::Room { x, width }), _) => self.drop_in_gap(dragged, (x, width), copy, cx),
            (None, Dragged::Action(info)) if !info.places.contains(&Place::Strip) => {
                self.tell_problem(
                    format!("{} does not fit on the touch strip.", info.name),
                    cx,
                );
            }
            (None, _) => self.tell_problem("There is no room for it on the touch strip.", cx),
        }
        window.focus(&self.deck_focus, cx);
        cx.notify();
    }

    /// Exactly where the hint was.
    fn drop_in_gap(
        &mut self,
        dragged: &Dragged,
        place: (u32, u32),
        copy: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(strip) = self.strip() else { return };
        let (item, from) = match dragged {
            Dragged::Action(info) => (hold_menu::new_widget(info), None),
            Dragged::Item(spot) => match self.item(spot) {
                Some(item) if copy => (spot::copy_beside(item), None),
                Some(item) => (item.clone(), Some(spot.clone())),
                None => return,
            },
        };
        let new = self.document.change_page(None, |page| {
            if let Some(from) = from {
                spot::remove(page, &from);
            }
            spot::add_widget(page, strip, item, place)
        });
        self.after_put(new.into_iter().collect(), cx);
    }

    /// On a key, a dial or a widget.
    pub(super) fn drop_on(
        &mut self,
        spot: Spot,
        dragged: &Dragged,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let copy = window.modifiers().control;
        self.hint = None;
        window.focus(&self.deck_focus, cx);
        match dragged {
            Dragged::Action(info) => self.add(&Rc::clone(info), Some(spot), cx),
            Dragged::Item(from) => {
                // A key of a selection takes the others along.
                let keys: Vec<u8> = self
                    .selected
                    .iter()
                    .filter_map(|spot| match spot {
                        Spot::Key(key) => Some(*key),
                        _ => None,
                    })
                    .collect();
                let (Spot::Key(first), Spot::Key(to)) = (from, &spot) else {
                    return self.move_to(from, &spot, copy, cx);
                };
                if keys.len() < 2 || !keys.contains(first) {
                    return self.move_to(from, &spot, copy, cx);
                }
                let (shape, by) = (self.shape, self.shape.distance(*first, *to));
                let moved = self
                    .document
                    .change_page(None, |page| spot::move_keys(page, shape, &keys, by, copy));
                match moved.flatten() {
                    Some(keys) => {
                        self.selected = keys.into_iter().map(Spot::Key).collect();
                        self.changed(cx);
                    }
                    None if by != (0, 0) => {
                        self.tell_problem("The selected keys do not all fit there.", cx);
                    }
                    None => {}
                }
            }
        }
    }

    /// A picture from a file manager becomes the icon. Several, or one on an empty place of a
    /// slideshow, become slides.
    pub(super) fn drop_files(&mut self, spot: Spot, paths: &ExternalPaths, cx: &mut Context<Self>) {
        let pictures = paths.paths().iter();
        let pictures = pictures.filter(|path| is_picture(path)).cloned();
        let pictures: Vec<PathBuf> = pictures.collect();
        let has_item = self.item(&spot).is_some();
        if !self.selected.contains(&spot) {
            self.select(vec![spot.clone()], cx);
        }
        let has_show = self.chosen_show().is_some();
        if pictures.len() > 1 || (pictures.len() == 1 && has_show && !has_item) {
            if !has_show {
                self.make_show(cx);
            }
            return self.add_picture_slides(&pictures, cx);
        }
        if pictures.is_empty() || !has_item {
            let text =
                "Drop a picture on an item for its icon, or several pictures for a slideshow.";
            return self.tell_problem(text, cx);
        }
        self.select(vec![spot], cx);
        let ids = self.item_ids();
        self.keep_files(&pictures, cx, move |this, names, cx| {
            // Something else can be selected by now.
            if this.item_ids() == ids {
                this.document.end_field();
                this.change_item("icon", |item| item.look.icon = names.first().cloned(), cx);
            }
        });
    }

    fn item_ids(&self) -> Vec<String> {
        let items = self.selected.iter().filter_map(|spot| self.item(spot));
        items.map(|item| item.id.clone()).collect()
    }

    // Edges of widgets

    pub(super) fn grab_edge(&mut self, id: &str, edge: Edge, cx: &mut Context<Self>) {
        let page = self.document.page();
        let widget = page.and_then(|page| page.strip.iter().find(|w| w.item.id == id));
        if let Some(widget) = widget {
            self.resizing = Some(Resize {
                id: id.into(),
                edge,
                place: (widget.x, widget.width),
            });
        }
        self.select(vec![Spot::Widget(id.into())], cx);
    }

    pub(super) fn drag_edge(&mut self, at: Point<Pixels>, free: bool, cx: &mut Context<Self>) {
        let mouse = self.on_strip(at.x);
        let (Some(page), Some(strip), Some(mouse)) = (self.document.page(), self.strip(), mouse)
        else {
            return;
        };
        let Some(held) = &self.resizing else { return };
        let to = mouse.round() as i64;
        if let Some(place) = strip::resize(page, strip, &held.id, held.edge, to, !free)
            && place != held.place
        {
            if let Some(held) = &mut self.resizing {
                held.place = place;
            }
            cx.notify();
        }
    }

    pub(super) fn end_resize(&mut self, cx: &mut Context<Self>) {
        let (Some(held), Some(strip)) = (self.resizing.take(), self.strip()) else {
            return;
        };
        self.document
            .change_page(None, |page| strip::place(page, strip, &held.id, held.place));
        self.changed(cx);
    }

    /// What is drawn while something is dragged.
    pub(super) fn ghost(
        &self,
        icon: AnyIcon,
        picture: Option<Arc<RenderImage>>,
        size: (Pixels, Pixels),
    ) -> impl Fn(&Dragged, Point<Pixels>, &mut Window, &mut gpui::App) -> Entity<Ghost> + 'static
    {
        move |_, _, _, cx| {
            let (icon, picture) = (icon.clone(), picture.clone());
            cx.new(|_| Ghost {
                picture,
                icon,
                width: size.0,
                height: size.1,
                offset: Point::default(),
            })
        }
    }
}

/// The color of a place that would take what is dragged.
pub(super) fn target(style: gpui::StyleRefinement, theme: Theme) -> gpui::StyleRefinement {
    style.border_color(theme.accent)
}
