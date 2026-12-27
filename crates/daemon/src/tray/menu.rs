// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The menu of the tray icon, as `com.canonical.dbusmenu`.

use std::collections::HashMap;
use std::sync::Arc;

use serde::Serialize;
use usrdeck_core::ipc::Call;
use usrdeck_core::provider::Command;
use zbus::object_server::SignalEmitter;
use zbus::{OwnedVariant, Type, Variant, fdo, interface};

use super::{Desk, View};

/// What an entry is. The menu can change while it is open, so an entry keeps its number for as long
/// as the daemon runs, and a click never means the entry that came to its place.
#[derive(Clone, Debug, PartialEq)]
enum What {
    Open,
    Profiles,
    Pages,
    Profile(String),
    Page(String),
    Quit,
    Separator(u8),
}

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    id: i32,
    label: String,
    /// Some: one of several to choose from.
    is_on: Option<bool>,
    is_separator: bool,
    children: Vec<Self>,
}

#[derive(Default)]
pub struct Menu {
    pub revision: u32,
    /// The number of an entry is its place in here and one more. 0 is the menu itself.
    known: Vec<What>,
    entries: Vec<Entry>,
}

type Properties = HashMap<&'static str, OwnedVariant>;

/// The layout of an entry and its children, which are variants with a layout again.
#[derive(Debug, Serialize, Type)]
pub struct Layout(i32, Properties, Vec<OwnedVariant>);

impl Menu {
    /// True: something is different.
    pub fn update(&mut self, view: &View) -> bool {
        let status = &view.status;
        let choices = |all: &[(String, String)], open: &str, what: fn(String) -> What| {
            let choice =
                |(id, name): &(String, String)| (what(id.clone()), name.clone(), id == open);
            all.iter().map(choice).collect::<Vec<_>>()
        };
        let profiles = choices(&view.profiles, &status.profile, What::Profile);
        let pages = choices(&view.pages, &status.page, What::Page);
        let entries = vec![
            self.entry(What::Open, "Open usrdeck"),
            self.entry(What::Separator(0), ""),
            self.choice(What::Profiles, "Profiles", profiles),
            self.choice(What::Pages, "Pages", pages),
            self.entry(What::Separator(1), ""),
            self.entry(What::Quit, "Quit"),
        ];
        let is_new = entries != self.entries;
        if is_new {
            self.entries = entries;
            self.revision = self.revision.wrapping_add(1);
        }
        is_new
    }

    fn entry(&mut self, what: What, label: &str) -> Entry {
        let is_separator = matches!(what, What::Separator(_));
        let index = self.known.iter().position(|known| *known == what);
        let index = index.unwrap_or_else(|| {
            self.known.push(what);
            self.known.len() - 1
        });
        Entry {
            id: i32::try_from(index + 1).unwrap_or(i32::MAX),
            // One underline marks the letter for the keyboard, two are an underline.
            label: label.replace('_', "__"),
            is_on: None,
            is_separator,
            children: Vec::new(),
        }
    }

    fn choice(&mut self, what: What, label: &str, choices: Vec<(What, String, bool)>) -> Entry {
        let children = choices.into_iter().map(|(what, label, is_on)| Entry {
            is_on: Some(is_on),
            ..self.entry(what, &label)
        });
        let children = children.collect();
        Entry {
            children,
            ..self.entry(what, label)
        }
    }

    fn what(&self, id: i32) -> Option<&What> {
        self.known.get(usize::try_from(id).ok()?.checked_sub(1)?)
    }

    fn all<'a>(&'a self) -> impl Iterator<Item = &'a Entry> {
        let with_children = |entry: &'a Entry| std::iter::once(entry).chain(&entry.children);
        self.entries.iter().flat_map(with_children)
    }

    fn layout(&self, parent: i32, depth: i32) -> Option<Layout> {
        if parent == 0 {
            let root = Properties::from([("children-display", text("submenu"))]);
            return Some(Layout(0, root, below(&self.entries, depth)));
        }
        let entry = self.all().find(|entry| entry.id == parent)?;
        Some(entry.layout(depth))
    }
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

impl Entry {
    fn layout(&self, depth: i32) -> Layout {
        Layout(self.id, self.properties(), below(&self.children, depth))
    }

    fn properties(&self) -> Properties {
        if self.is_separator {
            return [("type", text("separator"))].into();
        }
        let mut all = Properties::from([("label", text(&self.label))]);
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
            match what {
                What::Open => self.0.open_editor(),
                What::Profile(id) => self.0.call(Call::Command(Command::Profile { id })),
                What::Page(id) => self.0.call(Call::Command(Command::Page { id })),
                What::Quit => self.0.call(Call::Quit),
                What::Profiles | What::Pages | What::Separator(_) => {}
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
        let layout = state.menu.layout(parent_id, recursion_depth);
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
        let entries = state.menu.all().filter(is_wanted);
        entries
            .map(|entry| (entry.id, entry.properties()))
            .collect()
    }

    fn get_property(&self, id: i32, name: &str) -> fdo::Result<OwnedVariant> {
        let state = self.0.state();
        let entry = state.menu.all().find(|entry| entry.id == id);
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
