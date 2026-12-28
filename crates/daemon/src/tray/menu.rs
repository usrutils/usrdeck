// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What is in the menu of the tray icon.

use usrdeck_core::ipc::Call;
use usrdeck_core::provider::Command;

use super::View;

/// What an entry is. The menu can change while it is open, so an entry keeps its number for as long
/// as the daemon runs, and a click never means the entry that came to its place.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Open,
    Profiles,
    Pages,
    Profile(String),
    Page(String),
    Quit,
    Separator(u8),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: i32,
    pub label: String,
    /// Some: one of several to choose from.
    pub is_on: Option<bool>,
    pub is_separator: bool,
    pub children: Vec<Self>,
}

#[derive(Default)]
pub struct Menu {
    pub revision: u32,
    /// The number of an entry is its place in here and one more. 0 is the menu itself.
    known: Vec<What>,
    pub entries: Vec<Entry>,
}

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
            label: label.into(),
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

    pub fn what(&self, id: i32) -> Option<&What> {
        self.known.get(usize::try_from(id).ok()?.checked_sub(1)?)
    }

    pub fn all<'a>(&'a self) -> impl Iterator<Item = &'a Entry> {
        let with_children = |entry: &'a Entry| std::iter::once(entry).chain(&entry.children);
        self.entries.iter().flat_map(with_children)
    }
}

impl What {
    /// What a click on it asks for. Opening the editor is not a call.
    pub fn call(self) -> Option<Call> {
        Some(match self {
            Self::Profile(id) => Call::Command(Command::Profile { id }),
            Self::Page(id) => Call::Command(Command::Page { id }),
            Self::Quit => Call::Quit,
            Self::Open | Self::Profiles | Self::Pages | Self::Separator(_) => return None,
        })
    }
}
