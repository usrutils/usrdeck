// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Pages that are drawn without a window on the screen.
//!
//! WebKitGTK only draws, and only runs animations, for a widget that is mapped. Nothing asks the
//! window around it, though: it has a surface that Wayland never hears of, and we give the page
//! its size and take its picture ourselves. The page draws its next frame when we took the last.

use webkit6::gtk::{gdk, gsk};
use webkit6::prelude::*;
use webkit6::{WebView, gtk};

pub struct Offscreen {
    pub view: WebView,
    holder: gtk::Window,
    size: (i32, i32),
}

impl Offscreen {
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

    pub fn resize(&mut self, width: u32, height: u32) {
        let limit = |side: u32| side.clamp(1, 4096) as i32;
        self.size = (limit(width), limit(height));
        self.place();
    }

    pub fn size(&self) -> (i32, i32) {
        self.size
    }

    /// GTK forgets the size whenever something in the page asks for a new layout.
    fn place(&self) {
        self.view.measure(gtk::Orientation::Horizontal, -1);
        self.view.measure(gtk::Orientation::Vertical, -1);
        self.view.allocate(self.size.0, self.size.1, -1, None);
    }

    /// A page that is not shown stops its animations and slows its timers down.
    pub fn show(&self, is_shown: bool) {
        if is_shown && !self.view.is_mapped() {
            self.view.map();
        } else if !is_shown && self.view.is_mapped() {
            self.view.unmap();
        }
    }

    /// What the page shows now. The same texture comes again when nothing changed.
    pub fn picture(&self) -> Option<gdk::Texture> {
        self.place();
        let snapshot = gtk::Snapshot::new();
        self.holder.snapshot_child(&self.view, &snapshot);
        find_texture(&snapshot.to_node()?)
    }
}

impl Drop for Offscreen {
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
