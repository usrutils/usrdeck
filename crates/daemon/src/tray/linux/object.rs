// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The menu of the tray icon, as `com.canonical.dbusmenu`.

use std::collections::HashMap;
use std::sync::Arc;

use serde::Serialize;
use zbus::object_server::SignalEmitter;
use zbus::{OwnedVariant, Type, Variant, fdo, interface};

use super::Desk;
use crate::tray::menu::{Entry, Menu, What};

fn all<'a>(menu: &'a Menu) -> impl Iterator<Item = &'a Entry> {
    let with_children = |entry: &'a Entry| std::iter::once(entry).chain(&entry.children);
    menu.entries.iter().flat_map(with_children)
}

type Properties = HashMap<&'static str, OwnedVariant>;

/// The layout of an entry and its children, which are variants with a layout again.
#[derive(Debug, Serialize, Type)]
pub struct Layout(i32, Properties, Vec<OwnedVariant>);

fn layout_of(menu: &Menu, parent: i32, depth: i32) -> Option<Layout> {
    if parent == 0 {
        let root = Properties::from([("children-display", text("submenu"))]);
        return Some(Layout(0, root, below(&menu.entries, depth)));
    }
    let entry = all(menu).find(|entry| entry.id == parent)?;
    Some(entry.layout(depth))
}

fn text(text: &str) -> OwnedVariant {
    zbus::Str::from(text.to_owned()).into()
}

/// A depth of -1 is everything.
fn below(entries: &[Entry], depth: i32) -> Vec<OwnedVariant> {
    if depth == 0 {
        return Vec::new();
    }
    let layouts = entries.iter().map(|entry| entry.layout(depth - 1));
    let variants = layouts.map(|Layout(id, properties, children)| {
        OwnedVariant::try_from(Variant::from((id, properties, children)))
    });
    variants.filter_map(Result::ok).collect()
}

trait Lay {
    fn layout(&self, depth: i32) -> Layout;
    fn properties(&self) -> Properties;
}

impl Lay for Entry {
    fn layout(&self, depth: i32) -> Layout {
        Layout(self.id, self.properties(), below(&self.children, depth))
    }

    fn properties(&self) -> Properties {
        if self.is_separator {
            return [("type", text("separator"))].into();
        }
        // One underline marks the letter for the keyboard, two are an underline.
        let label = self.label.replace('_', "__");
        let mut all = Properties::from([("label", text(&label))]);
        if let Some(is_on) = self.is_on {
            all.insert("toggle-type", text("radio"));
            all.insert("toggle-state", OwnedVariant::from(i32::from(is_on)));
        }
        if !self.children.is_empty() {
            all.insert("children-display", text("submenu"));
        }
        all
    }
}

pub struct Object(pub Arc<Desk>);

impl Object {
    fn click(&self, id: i32, event: &str) -> bool {
        let Some(what) = self.0.state().menu.what(id).cloned() else {
            return false;
        };
        if event == "clicked" {
            if what == What::Open {
                self.0.open_editor();
            } else if let Some(call) = what.call() {
                self.0.call(call);
            }
        }
        true
    }
}

fn unknown(id: i32) -> fdo::Error {
    fdo::Error::InvalidArgs(format!("there is no entry {id}"))
}

// Every tray asks for all properties, so the names that it wants are not looked at.
#[interface(name = "com.canonical.dbusmenu", introspection_docs = false)]
impl Object {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn text_direction(&self) -> &'static str {
        "ltr"
    }

    #[zbus(property)]
    fn status(&self) -> &'static str {
        "normal"
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }

    #[zbus(out_args("revision", "layout"))]
    fn get_layout(
        &self,
        parent_id: i32,
        recursion_depth: i32,
        _property_names: Vec<String>,
    ) -> fdo::Result<(u32, Layout)> {
        let state = self.0.state();
        let layout = layout_of(&state.menu, parent_id, recursion_depth);
        Ok((
            state.menu.revision,
            layout.ok_or_else(|| unknown(parent_id))?,
        ))
    }

    fn get_group_properties(
        &self,
        ids: Vec<i32>,
        _property_names: Vec<String>,
    ) -> Vec<(i32, Properties)> {
        let state = self.0.state();
        let is_wanted = |entry: &&Entry| ids.is_empty() || ids.contains(&entry.id);
        let entries = all(&state.menu).filter(is_wanted);
        entries
            .map(|entry| (entry.id, entry.properties()))
            .collect()
    }

    fn get_property(&self, id: i32, name: &str) -> fdo::Result<OwnedVariant> {
        let state = self.0.state();
        let entry = all(&state.menu).find(|entry| entry.id == id);
        let mut properties = entry.ok_or_else(|| unknown(id))?.properties();
        properties
            .remove(name)
            .ok_or_else(|| fdo::Error::InvalidArgs(format!("there is no property {name}")))
    }

    fn event(
        &self,
        id: i32,
        event_id: &str,
        _data: Variant<'_>,
        _timestamp: u32,
    ) -> fdo::Result<()> {
        if self.click(id, event_id) {
            Ok(())
        } else {
            Err(unknown(id))
        }
    }

    /// The answer has the numbers that are unknown.
    fn event_group(&self, events: Vec<(i32, String, OwnedVariant, u32)>) -> Vec<i32> {
        let wrong = events
            .iter()
            .filter(|(id, event, ..)| !self.click(*id, event));
        wrong.map(|(id, ..)| *id).collect()
    }

    /// Whether the tray has to read it again. `LayoutUpdated` told it already.
    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    #[zbus(out_args("updates_needed", "id_errors"))]
    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (Vec::new(), Vec::new())
    }

    #[zbus(signal)]
    pub async fn layout_updated(
        emitter: &SignalEmitter<'_>,
        revision: u32,
        parent: i32,
    ) -> zbus::Result<()>;
}
