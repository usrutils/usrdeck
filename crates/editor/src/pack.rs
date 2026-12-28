// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Icons of the packs, for actions and items. Reading a pack takes a moment, so it happens in
//! the background.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{AnyElement, Context, RenderImage, Rgba, div, img, prelude::*, px, svg};
use image::Frame;

/// An icon that is drawn in a size and a color.
pub type Drawn = Rc<dyn Fn(f32, Rgba) -> AnyElement>;

/// Sharp enough for the largest place on a screen with large pixels.
const SIDE: u32 = 128;

#[derive(Clone)]
enum Known {
    /// An SVG that takes any color.
    Plain(Arc<str>),
    /// With colors of its own.
    Colorful(Arc<RenderImage>),
}

impl Known {
    fn read(name: &str) -> Option<Self> {
        if let Some(mut picture) = usrdeck_render::colorful_icon(name, SIDE) {
            // GPUI wants blue first.
            picture.pixels_mut().for_each(|pixel| pixel.0.swap(0, 2));
            let image = RenderImage::new(vec![Frame::new(picture)]);
            return Some(Self::Colorful(Arc::new(image)));
        }
        Some(Self::Plain(usrdeck_render::icon_svg(name)?.into()))
    }
}

/// None: it is being read, or there is no such icon.
#[derive(Default)]
pub struct Icons(HashMap<String, Option<Known>>);

impl Icons {
    /// Reads those that are not known yet.
    pub fn want<'a, T: Render + HasIcons>(
        &mut self,
        names: impl Iterator<Item = &'a str>,
        cx: &mut Context<T>,
    ) {
        let new: Vec<String> = names
            .filter(|name| !is_file(name) && !self.0.contains_key(*name))
            .map(String::from)
            .collect();
        if new.is_empty() {
            return;
        }
        for name in &new {
            self.0.insert(name.clone(), None);
        }
        cx.spawn(async move |this, cx| {
            let read = cx.background_spawn(async move {
                let icons = new.into_iter().filter_map(|name| {
                    let icon = Known::read(&name)?;
                    Some((name, Some(icon)))
                });
                icons.collect::<Vec<_>>()
            });
            let read = read.await;
            this.update(cx, |this, cx| {
                this.icons().0.extend(read);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn get(&self, name: &str) -> Drawn {
        if is_file(name) {
            let path = path_of(name);
            return Rc::new(move |size, _| match &path {
                Some(path) => img(path.clone())
                    .size(px(size))
                    .flex_none()
                    .into_any_element(),
                None => div().size(px(size)).flex_none().into_any_element(),
            });
        }
        let icon = self.0.get(name).cloned().flatten();
        Rc::new(move |size, color| match &icon {
            Some(Known::Colorful(image)) => img(Arc::clone(image))
                .size(px(size))
                .flex_none()
                .into_any_element(),
            Some(Known::Plain(text)) => svg()
                .data(text.as_bytes())
                .size(px(size))
                .flex_none()
                .text_color(color)
                .into_any_element(),
            None => div().size(px(size)).flex_none().into_any_element(),
        })
    }
}

pub trait HasIcons {
    fn icons(&mut self) -> &mut Icons;
}

/// A path, or a picture that usrdeck keeps itself.
pub fn is_file(name: &str) -> bool {
    // Packs have no slash in their names.
    name.contains('/') || name.starts_with("image:")
}

pub fn path_of(name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        return Some(name.into());
    }
    usrdeck_pictures::Store::default().path(name)
}
