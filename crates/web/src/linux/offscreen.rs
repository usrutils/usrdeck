// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Pages that are drawn without a window on the screen.
//!
//! WebKitGTK only draws, and only runs animations, for a widget that is mapped. Nothing asks the
//! window around it, though: it has a surface that Wayland never hears of, and we give the page
//! its size and take its picture ourselves. The page draws its next frame when we took the last.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use webkit6::gtk::{gdk, gsk};
use webkit6::prelude::*;
use webkit6::{WebView, glib, gtk};

use super::frame::Frames;
use super::view::View;

/// A page that did not change for this long is looked at less often.
const CALM: Duration = Duration::from_secs(1);
const LOOK_WHEN_CALM: Duration = Duration::from_millis(100);

/// Gets the picture as a `data:` address, and its size.
type Tell = Box<dyn Fn(&str, (i32, i32))>;

/// A page with the pictures of what it shows, as long as somebody sees them.
pub struct Offscreen {
    pub view: View,
    looks: Rc<RefCell<Looks>>,
}

struct Looks {
    page: Page,
    frames: Frames,
    /// The time between two pictures.
    pause: Duration,
    tell: Tell,
    last_change: Instant,
    timer: Option<glib::SourceId>,
    is_shown: bool,
    is_drawn: bool,
    is_loaded: bool,
}

impl Offscreen {
    /// `tell` gets a picture whenever the page changed, at most one in a `pause`.
    pub fn new(
        view: View,
        (width, height): (u32, u32),
        pause: Duration,
        tell: impl Fn(&str, (i32, i32)) + 'static,
    ) -> Self {
        let looks = Looks {
            page: Page::new(view.web.clone(), width, height),
            frames: Frames::default(),
            pause,
            tell: Box::new(tell),
            last_change: Instant::now(),
            timer: None,
            is_shown: true,
            is_drawn: width > 0 && height > 0,
            is_loaded: false,
        };
        let looks = Rc::new(RefCell::new(looks));
        Self { view, looks }
    }

    /// With a side of 0 there are no pictures, but the page goes on.
    pub fn resize(&self, width: u32, height: u32) {
        let mut looks = self.looks.borrow_mut();
        looks.page.resize(width, height);
        looks.is_drawn = width > 0 && height > 0;
    }

    pub fn size(&self) -> (i32, i32) {
        self.looks.borrow().page.size
    }

    pub fn show(&self, is_shown: bool) {
        let mut looks = self.looks.borrow_mut();
        looks.is_shown = is_shown;
        looks.page.show(is_shown);
        if is_shown {
            looks.frames.forget();
        } else {
            looks.stop();
        }
    }

    pub fn loaded(&self) {
        self.looks.borrow_mut().is_loaded = true;
        self.look_again();
    }

    /// Something happened, so the page may change soon.
    pub fn look_again(&self) {
        let mut looks = self.looks.borrow_mut();
        looks.last_change = Instant::now();
        looks.stop();
        plan(&self.looks, &mut looks);
    }

    /// No more pictures.
    pub fn stop(&self) {
        let mut looks = self.looks.borrow_mut();
        looks.is_loaded = false;
        looks.stop();
    }
}

impl Drop for Offscreen {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Looks {
    fn stop(&mut self) {
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
    }

    fn look(&mut self) {
        let texture = self.page.picture();
        if let Some(source) = texture.and_then(|texture| self.frames.next(texture)) {
            self.last_change = Instant::now();
            (self.tell)(&source, self.page.size);
        }
    }
}

fn plan(all: &Rc<RefCell<Looks>>, looks: &mut Looks) {
    if !looks.is_shown || !looks.is_drawn || !looks.is_loaded {
        return;
    }
    let is_calm = looks.last_change.elapsed() > CALM;
    let pause = if is_calm {
        looks.pause.max(LOOK_WHEN_CALM)
    } else {
        looks.pause
    };
    let weak = Rc::downgrade(all);
    looks.timer = Some(glib::timeout_add_local_once(pause, move || {
        let Some(all) = weak.upgrade() else {
            return;
        };
        let mut looks = all.borrow_mut();
        looks.timer = None;
        looks.look();
        plan(&all, &mut looks);
    }));
}

/// The page without the pictures.
pub struct Page {
    view: WebView,
    holder: gtk::Window,
    size: (i32, i32),
}

impl Page {
    pub fn new(view: WebView, width: u32, height: u32) -> Self {
        let holder = gtk::Window::new();
        holder.set_child(Some(&view));
        // Makes the surface. The window is never presented.
        WidgetExt::realize(&holder);
        let mut page = Self {
            view,
            holder,
            size: (1, 1),
        };
        page.resize(width, height);
        page.view.map();
        page
    }

    fn resize(&mut self, width: u32, height: u32) {
        let limit = |side: u32| side.clamp(1, 4096) as i32;
        self.size = (limit(width), limit(height));
        self.place();
    }

    /// GTK forgets the size whenever something in the page asks for a new layout.
    fn place(&self) {
        self.view.measure(gtk::Orientation::Horizontal, -1);
        self.view.measure(gtk::Orientation::Vertical, -1);
        self.view.allocate(self.size.0, self.size.1, -1, None);
    }

    /// A page that is not shown stops its animations and slows its timers down.
    fn show(&self, is_shown: bool) {
        if is_shown && !self.view.is_mapped() {
            self.view.map();
        } else if !is_shown && self.view.is_mapped() {
            self.view.unmap();
        }
    }

    /// What the page shows now. The same texture comes again when nothing changed.
    fn picture(&self) -> Option<gdk::Texture> {
        self.place();
        let snapshot = gtk::Snapshot::new();
        self.holder.snapshot_child(&self.view, &snapshot);
        find_texture(&snapshot.to_node()?)
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.holder.set_child(gtk::Widget::NONE);
        self.holder.destroy();
    }
}

fn find_texture(node: &gsk::RenderNode) -> Option<gdk::Texture> {
    if let Some(node) = node.downcast_ref::<gsk::TextureNode>() {
        return Some(node.texture());
    }
    if let Some(node) = node.downcast_ref::<gsk::TextureScaleNode>() {
        return Some(node.texture());
    }
    if let Some(node) = node.downcast_ref::<gsk::ContainerNode>() {
        return (0..node.n_children()).find_map(|index| find_texture(&node.child(index)));
    }
    if let Some(node) = node.downcast_ref::<gsk::TransformNode>() {
        return find_texture(&node.child());
    }
    if let Some(node) = node.downcast_ref::<gsk::ClipNode>() {
        return find_texture(&node.child());
    }
    None
}
