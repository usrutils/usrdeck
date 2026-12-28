// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What somebody should know about a file before it goes to others, or before it comes in.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::Value;
use usrdeck_core::action::{Field, FieldKind};
use usrdeck_core::block::Block;
use usrdeck_core::grant::{DATA, WANTS, wants_of};
use usrdeck_core::model::{Item, Page};
use usrdeck_core::paths::is_path;

use super::{Known, Shared};

/// Longer texts are cut.
const LONGEST: usize = 500;

/// The order is the one of the list. What can do something comes first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ContentKind {
    Command,
    /// HTML, CSS or JavaScript.
    Code,
    /// What the code asks for.
    Permission,
    /// What a condition looks for.
    Program,
    Path,
    Address,
    /// The coordinates or the name of a town.
    Place,
    /// The name or serial number of a deck.
    Deck,
    Text,
    /// Nobody here knows what it means, for example because the plugin is missing.
    Other,
    /// `Content::value` is how many.
    Pictures,
}

impl ContentKind {
    /// A heading for people.
    pub fn text(self) -> &'static str {
        match self {
            Self::Command => "Commands",
            Self::Code => "Code",
            Self::Permission => "What the code asks for",
            Self::Program => "Names of programs",
            Self::Path => "Files and folders",
            Self::Address => "Web addresses",
            Self::Place => "Places",
            Self::Deck => "Decks",
            Self::Text => "Texts",
            Self::Other => "Other settings",
            Self::Pictures => "Pictures",
        }
    }
}

/// All texts are short and without control characters.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Content {
    pub kind: ContentKind,
    /// The name of the action or condition.
    pub action: String,
    /// The name of the setting.
    pub label: String,
    /// Empty for code.
    pub value: String,
}

/// A plugin that is not here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Missing {
    /// Its id, as at the beginning of `Item::action`.
    pub plugin: String,
    /// The names of what is used of it, or the ids.
    pub actions: Vec<String>,
}

/// For showing texts from a file, in a window or a terminal.
pub fn clean(text: &str) -> String {
    let is_hidden = |letter: char| {
        letter.is_control()
            || matches!(
                letter,
                '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
            )
    };
    let mut letters = text.trim().chars();
    let start = letters.by_ref().take(LONGEST);
    let mut start: String = start
        .map(|letter| if is_hidden(letter) { ' ' } else { letter })
        .collect();
    if letters.next().is_some() {
        start.push('…');
    }
    start
}

/// What a text is by itself.
fn classify(text: &str, usual: ContentKind) -> ContentKind {
    let text = text.trim();
    if text.starts_with("file:") || text.starts_with("~/") || is_path(text) {
        ContentKind::Path
    } else if text.contains("://") || text.starts_with("mailto:") {
        ContentKind::Address
    } else {
        usual
    }
}

struct List<'a> {
    shared: &'a Shared,
    known: Known<'a>,
    found: BTreeSet<Content>,
}

impl List<'_> {
    fn add(&mut self, kind: ContentKind, id: &str, label: &str, value: &str) {
        self.found.insert(Content {
            kind,
            action: self.shared.name_of(id, self.known),
            label: clean(label),
            value: clean(value),
        });
    }

    /// What the user calls something.
    fn add_name(&mut self, of: &str, label: &str, name: &str) {
        if !name.trim().is_empty() {
            self.found.insert(Content {
                kind: ContentKind::Text,
                action: of.into(),
                label: label.into(),
                value: clean(name),
            });
        }
    }

    fn look_at(&mut self, id: &str, all: &Value, is_test: bool) {
        let settings = all.as_object().into_iter().flatten();
        let fields = self.known.get(id).map_or(&[][..], |(_, fields)| fields);
        for permission in wants_of(all) {
            self.add(ContentKind::Permission, id, "", &permission.text());
        }
        for (key, value) in settings.filter(|(key, _)| *key != WANTS) {
            let field = fields.iter().find(|field| field.key == *key);
            let is_program =
                field.is_some_and(|field| matches!(field.kind, FieldKind::Program { .. }));
            if id == "builtin/multi" && key.starts_with("with") {
                // Another setting says what it is.
                let what = all.get(key.replacen("with", "do", 1));
                let usual = match what.and_then(Value::as_str) {
                    Some("run") => ContentKind::Command,
                    Some("text" | "open") => ContentKind::Text,
                    _ => continue,
                };
                if usual == ContentKind::Command {
                    self.add(usual, id, "Command", value.as_str().unwrap_or_default());
                } else {
                    self.add_all(id, "With", value, usual);
                }
            } else if id == "builtin/multi" && key.starts_with("do") {
                // The name of a step, which is the same for everybody.
            } else if is_test && id == "when/deck" {
                self.add_all(id, "", value, ContentKind::Deck);
            } else if is_test && is_program {
                self.add_all(id, "", value, ContentKind::Program);
            } else if let Some(field) = field {
                self.add_field(id, field, value);
            } else {
                let label = match key.as_str() {
                    DATA => "What its page keeps",
                    key => key,
                };
                self.add_all(id, label, value, ContentKind::Other);
            }
        }
    }

    fn add_field(&mut self, id: &str, field: &Field, value: &Value) {
        let text = value.as_str().unwrap_or_default();
        let is_default = value.is_null() || *value == field.default;
        if is_default || value.is_string() && text.trim().is_empty() {
            return;
        }
        let label = &field.label;
        match &field.kind {
            FieldKind::Code { language } => {
                let language = match language.as_str() {
                    "js" => "JavaScript".into(),
                    other => other.to_uppercase(),
                };
                self.add(ContentKind::Code, id, &language, "");
            }
            FieldKind::Program { files, .. } => {
                let kind = match files {
                    true => classify(text, ContentKind::Command),
                    false => ContentKind::Command,
                };
                self.add(kind, id, label, text);
            }
            FieldKind::File { .. } | FieldKind::Folder => {
                self.add_all(id, label, value, ContentKind::Path);
            }
            FieldKind::Text { .. } => self.add_all(id, label, value, ContentKind::Text),
            FieldKind::Choice {
                search: Some(_), ..
            } => self.add_all(id, label, value, ContentKind::Place),
            FieldKind::Choice { search: None, .. }
            | FieldKind::Number { .. }
            | FieldKind::Switch
            | FieldKind::Color
            | FieldKind::Shortcut => {}
        }
    }

    /// All texts inside.
    fn add_all(&mut self, id: &str, label: &str, value: &Value, usual: ContentKind) {
        match value {
            Value::String(text) if !text.trim().is_empty() => {
                self.add(classify(text, usual), id, label, text);
            }
            Value::Array(values) => {
                for value in values {
                    self.add_all(id, label, value, usual);
                }
            }
            Value::Object(values) => {
                for (key, value) in values {
                    self.add_all(id, &format!("{label}, {key}"), value, usual);
                }
            }
            _ => {}
        }
    }
}

impl Shared {
    pub(super) fn name_of(&self, id: &str, known: Known) -> String {
        let here = known.get(id).map(|(name, _)| name);
        let there = self.names.get(id).map(String::as_str);
        clean(here.or(there).unwrap_or(id))
    }

    /// The ids and settings of all items, and then of all tests.
    fn everything(&self) -> impl Iterator<Item = (&str, &Value, bool)> {
        let pages = || self.profile.pages.iter();
        let items = pages().flat_map(Page::items).flat_map(Item::with_extras);
        let items = items.map(|item| (item.action.as_str(), &item.settings, false));
        let blocks = pages().flat_map(|page| &page.blocks);
        let tests = blocks.flat_map(Block::tests);
        items.chain(tests.map(|test| (test.kind.as_str(), &test.settings, true)))
    }

    /// Commands, addresses, paths and everything else that can be private or do something, for a
    /// list "This file contains".
    pub fn contents(&self, known: Known) -> Vec<Content> {
        let mut list = List {
            shared: self,
            known,
            found: BTreeSet::new(),
        };
        for (id, settings, is_test) in self.everything() {
            list.look_at(id, settings, is_test);
        }
        let pages = || self.profile.pages.iter();
        let items = || pages().flat_map(Page::items).flat_map(Item::with_extras);
        for item in items() {
            let title = item.look.title.as_deref().unwrap_or_default();
            list.add_name(&self.name_of(&item.action, known), "Title", title);
        }
        for page in pages() {
            list.add_name("Folder", "Name", &page.name);
            for show in &page.shows {
                list.add_name("Slideshow", "Name", &show.name);
            }
            for block in &page.blocks {
                list.add_name("Conditions", "Name", &block.name);
            }
        }
        let icons = items().filter_map(|item| item.look.icon.as_deref());
        let shows = pages().flat_map(|page| &page.shows);
        let slides = shows.flat_map(|show| &show.slides);
        let slides = slides.filter_map(|slide| slide.picture.as_deref());
        let is_picture =
            |name: &&str| name.starts_with("data:") || name.starts_with("image:") || is_path(name);
        let pictures: BTreeSet<&str> = icons.chain(slides).filter(is_picture).collect();
        let mut found: Vec<Content> = list.found.into_iter().collect();
        if !pictures.is_empty() {
            found.push(Content {
                kind: ContentKind::Pictures,
                action: String::new(),
                label: String::new(),
                value: pictures.len().to_string(),
            });
        }
        found
    }

    /// The plugins whose actions or conditions nobody here knows.
    pub fn missing(&self, known: Known) -> Vec<Missing> {
        let mut plugins: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (id, _, _) in self.everything() {
            if known.get(id).is_none() {
                let plugin = id.split('/').next().unwrap_or_default();
                let names = plugins.entry(clean(plugin)).or_default();
                names.insert(self.name_of(id, known));
            }
        }
        let missing = |(plugin, actions): (String, BTreeSet<String>)| Missing {
            plugin,
            actions: actions.into_iter().collect(),
        };
        plugins.into_iter().map(missing).collect()
    }
}
