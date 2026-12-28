// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Dragging actions, items and the edges of widgets.

use gpui::{AnyElement, DragMoveEvent, ExternalPaths, div};

use super::ask::Move;
use super::slideshow::is_picture;
use super::which::Goes;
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
        // Before a menu that asks opens, or it would lose the keyboard.
        window.focus(&self.deck_focus, cx);
        let copy = window.modifiers().control;
        match (hint, dragged) {
            (Some(Hint::Widget(id)), _) => self.drop_on(Spot::Widget(id), dragged, window, cx),
            (Some(Hint::Room { x, width }), Dragged::Item(from)) => {
                let step = Move::Room {
                    from: from.clone(),
                    place: (x, width),
                    left: self.on_strip(at).unwrap_or_default() - self.grab,
                    snap: !window.modifiers().shift,
                    copy,
                };
                self.ask_and_move(step, window.mouse_position(), window, cx);
            }
            (Some(Hint::Room { x, width }), Dragged::Action(info)) => {
                let at = window.mouse_position();
                self.add_and_ask(info, Goes::Room(x, width), at, window, cx);
            }
            (None, Dragged::Action(info)) if !info.places.contains(&Place::Strip) => {
                self.tell_problem(
                    format!("{} does not fit on the touch strip.", info.name),
                    cx,
                );
            }
            (None, _) => self.tell_problem("There is no room for it on the touch strip.", cx),
        }
        cx.notify();
    }

    /// Exactly where the hint was.
    pub(super) fn drop_in_gap(
        &mut self,
        dragged: &Dragged,
        place: (u32, u32),
        copy: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(strip) = self.strip() else { return };
        let (item, from) = match dragged {
            Dragged::Action(info) => (self.answered(info, hold_menu::new_widget(info)), None),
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
        self.drop_at(spot, dragged, true, window, cx);
    }

    /// `asks`: when a slideshow or a block is part of it, which can go along.
    pub(super) fn drop_at(
        &mut self,
        spot: Spot,
        dragged: &Dragged,
        asks: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let copy = window.modifiers().control;
        self.hint = None;
        window.focus(&self.deck_focus, cx);
        // Something else goes to the item that covers this key, but that one can move by one key.
        let owner = self.owner_spot(&spot);
        let is_own = matches!(dragged, Dragged::Item(from) if *from == owner);
        let spot = if is_own { spot } else { owner };
        match dragged {
            Dragged::Action(info) => {
                let (goes, at) = (Goes::Spot(Some(spot)), window.mouse_position());
                self.add_and_ask(info, goes, at, window, cx);
            }
            Dragged::Item(from) => {
                // A key of a selection takes the others along.
                let keys = self.chosen_keys();
                let step = match (from, &spot) {
                    (Spot::Key(first), Spot::Key(to)) if keys.len() > 1 && keys.contains(first) => {
                        Move::Keys {
                            keys,
                            by: self.shape.distance(*first, *to),
                            copy,
                        }
                    }
                    _ => Move::One {
                        from: from.clone(),
                        to: spot,
                        copy,
                    },
                };
                if asks {
                    self.ask_and_move(step, window.mouse_position(), window, cx);
                } else {
                    self.move_shown(&step, cx);
                }
            }
        }
    }

    /// A picture from a file manager becomes the icon. Several, or one on an empty place of a
    /// slideshow, become slides. On another empty place it is shown without an action.
    pub(super) fn drop_files(&mut self, spot: Spot, paths: &ExternalPaths, cx: &mut Context<Self>) {
        if self.install_dropped(paths, cx) {
            return;
        }
        if let Some(file) = paths.paths().iter().find(|path| share::is_item_file(path)) {
            self.select(vec![spot], cx);
            return self.read_item_file(file.clone(), cx);
        }
        if self.drop_sounds(&spot, paths.paths(), cx) {
            return;
        }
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
        let Some(picture) = pictures.first() else {
            return self.tell_problem("Only pictures and sounds can be dropped here.", cx);
        };
        self.select(vec![spot.clone()], cx);
        if !has_item {
            if self.can_show_picture() {
                return self.put_file(spot, picture, cx);
            }
            return self.tell_problem("Pictures fit on keys and on the touch strip.", cx);
        }
        let ids = self.icon_goals(None);
        self.keep_files(&pictures, cx, move |this, names, cx| {
            this.take_icon(&ids, names.first().map(String::as_str), cx);
        });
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
