// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Icons of the packs, for actions and items. Reading a pack takes a moment, so it happens in
//! the background.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{AnyElement, Context, Rgba, div, img, prelude::*, px, svg};

/// An icon that is drawn in a size and a color.
pub type Drawn = Rc<dyn Fn(f32, Rgba) -> AnyElement>;

/// None: it is being read, or there is no such icon.
#[derive(Default)]
pub struct Icons(HashMap<String, Option<Arc<str>>>);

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
                    let svg = usrdeck_render::icon_svg(&name)?;
                    Some((name, Some(Arc::from(svg))))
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
        let svg_text = self.0.get(name).cloned().flatten();
        Rc::new(move |size, color| match &svg_text {
            Some(text) => svg()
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
