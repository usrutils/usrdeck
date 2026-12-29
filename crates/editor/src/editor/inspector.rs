// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The settings of what is selected, below the deck. All of them change it at once.

use gpui::{AnyElement, Div, Keystroke, KeystrokeEvent, PathPromptOptions, Stateful, div};
use serde_json::{Value, json};
use usrdeck_core::action::{Choice, Field, FieldKind};

use super::plugins::PLUGIN;
use super::routines::RoutineKey;
use super::*;
use crate::color_picker::Picked;
use crate::icon::Icon;
use crate::programs::{is_unreadable, name_of};
use crate::theme::{MONO, Theme};
use crate::widgets::{
    button, chevron, heading, keyboard, reset_slot, segment, segments, switch, tip,
};

/// A day. A longer time looks like a slideshow that is stuck.
const MOST_SECONDS: u32 = 86_400;

pub(super) const LABEL: f32 = 116.;
pub(super) const ROW: f32 = 32.;
/// Look and settings are beside each other from this width on.
const TWO_COLUMNS: f32 = 620.;

/// What a text field changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Key {
    Title,
    /// Of a button in the menu of a widget, by its id.
    ButtonTitle(String),
    Accent,
    Color,
    IconColor,
    Background,
    X,
    Width,
    ShowName,
    /// Of the page that a folder leads to.
    FolderName,
    /// The seconds of a slideshow.
    Every,
    /// Those of the open slide.
    Stay,
    /// Of the open routine.
    Routine(RoutineKey),
    Setting(SettingKey),
}

/// A setting of the selected item, or of one of its extras.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SettingKey {
    /// The id of the extra.
    pub extra: Option<String>,
    pub key: String,
}

impl SettingKey {
    /// For the names of controls. Several extras can have the same action.
    pub(super) fn name(&self) -> String {
        match &self.extra {
            Some(extra) => format!("{extra} {}", self.key),
            None => self.key.clone(),
        }
    }
}

impl Key {
    /// Also groups typing into one step for undo.
    fn name(&self) -> String {
        match self {
            Self::Title => "title".into(),
            Self::ButtonTitle(id) => format!("title of {id}"),
            Self::Accent => "accent".into(),
            Self::Color => "color".into(),
            Self::IconColor => "icon color".into(),
            Self::Background => "background".into(),
            Self::X => "x".into(),
            Self::Width => "width".into(),
            Self::ShowName => "show name".into(),
            Self::FolderName => "folder name".into(),
            Self::Every => "every".into(),
            Self::Stay => "stay".into(),
            Self::Routine(key) => key.name(),
            Self::Setting(key) => format!("setting {}", key.name()),
        }
    }
}

struct TextField {
    key: Key,
    input: Entity<Input>,
    /// The text at the last look. The field also reports cursor movements.
    seen: String,
}

#[derive(Default)]
pub(super) struct Fields {
    /// The items and settings that the fields were made for.
    of: String,
    text: Vec<TextField>,
    /// The setting that waits for a key combination.
    pub(super) recording: Option<SettingKey>,
    subscriptions: Vec<Subscription>,
}

/// Settings that are typed.
fn text_keys(fields: &[Field], extra: Option<String>) -> impl Iterator<Item = Key> {
    let is_typed = |field: &&Field| {
        !matches!(
            field.kind,
            FieldKind::Switch
                | FieldKind::Choice { .. }
                | FieldKind::Shortcut
                | FieldKind::Code { .. }
        )
    };
    fields.iter().filter(is_typed).map(move |field| {
        Key::Setting(SettingKey {
            extra: extra.clone(),
            key: field.key.clone(),
        })
    })
}

/// None: not a color. An empty field leaves it to the action.
fn read_color(text: &str) -> Option<Option<String>> {
    let text = text.trim();
    if text.is_empty() {
        return Some(None);
    }
    if text.eq_ignore_ascii_case("accent") {
        return Some(Some("accent".into()));
    }
    let text = format!("#{}", text.trim_start_matches('#').to_lowercase());
    theme::color(&text).map(|_| Some(text))
}

fn number_text(number: f64) -> String {
    // Without the noise of binary fractions, such as 0.30000000000000004.
    let text = format!("{number:.4}");
    text.trim_end_matches('0').trim_end_matches('.').into()
}

fn read_number(text: &str) -> Option<f64> {
    let number: f64 = text.trim().replace(',', ".").parse().ok()?;
    number.is_finite().then_some(number)
}

/// `ctrl+shift+m`. None while only modifiers are held.
pub(super) fn shortcut(keystroke: &Keystroke) -> Option<String> {
    let key = keystroke.key.as_str();
    if [
        "control", "shift", "alt", "platform", "function", "super", "ctrl", "",
    ]
    .contains(&key)
    {
        return None;
    }
    let held = keystroke.modifiers;
    let modifiers = [
        (held.control, "ctrl"),
        (held.alt, "alt"),
        (held.shift, "shift"),
        (held.platform, "super"),
    ];
    let mut parts: Vec<_> = modifiers
        .into_iter()
        .filter(|(held, _)| *held)
        .map(|(_, name)| name)
        .collect();
    // A plus would look like the sign between two keys.
    parts.push(if key == "+" { "plus" } else { key });
    Some(parts.join("+"))
}

/// `ctrl+shift+m` as people write it.
fn shortcut_text(shortcut: &str) -> String {
    let part = |part: &str| {
        let mut chars = part.chars();
        let first = chars.next().map(|first| first.to_uppercase().to_string());
        first.unwrap_or_default() + chars.as_str()
    };
    shortcut.split('+').map(part).collect::<Vec<_>>().join("+")
}

pub(super) fn value_of(item: &Item, field: &Field) -> Value {
    let value = item.settings.get(&field.key);
    value.unwrap_or(&field.default).clone()
}

pub(crate) fn value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.as_f64().map(number_text).unwrap_or_default(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

pub(super) fn set_setting(item: &mut Item, key: &str, value: Value) {
    if !item.settings.is_object() {
        item.settings = json!({});
    }
    item.settings[key] = value;
}

impl Editor {
    /// The strip has a background of its own, which shows through widgets that have none.
    fn background_row(&self, theme: Theme, cx: &mut Context<Self>) -> Option<Div> {
        self.shape.strip?;
        if !matches!(
            self.selected.as_slice(),
            [] | [Spot::Gap(_) | Spot::Background]
        ) {
            return None;
        }
        let item = self.item(&Spot::Background);
        let name = item.map_or_else(|| "Choose an action…".into(), |item| self.name_of(item));
        let is_empty = item.is_none();
        let button = button(name, theme)
            .debug_selector(|| "strip background".into())
            .on_click(cx.listener(move |this, _, window, cx| {
                if is_empty {
                    this.find_background(window, cx);
                } else {
                    this.select(vec![Spot::Background], cx);
                }
            }));
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(16.))
                .child(
                    div()
                        .text_color(theme.muted)
                        .child("Behind the touch strip"),
                )
                .child(keyboard(button, theme))
                .when(!is_empty, |row| {
                    row.child(self.background_remover(theme, cx))
                }),
        )
    }

    fn background_remover(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let button = button("Remove", theme)
            .debug_selector(|| "remove background".into())
            .on_click(cx.listener(|this, _, _, cx| this.remove_background(cx)));
        keyboard(button, theme)
    }

    pub(super) fn remove_background(&mut self, cx: &mut Context<Self>) {
        self.document.change_page(None, |page| {
            spot::remove(page, &Spot::Background);
        });
        self.selected.retain(|spot| *spot != Spot::Background);
        self.changed(cx);
    }

    pub(super) fn find_background(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find(
            Place::Strip,
            "Actions for the touch strip",
            window,
            cx,
            |this, info, cx| {
                this.add(info, Some(Spot::Background), cx);
            },
        );
    }

    /// The page that the selected item leads to as a folder.
    pub(super) fn folder(&self) -> Option<&str> {
        crate::folders::page_of(self.only_item()?)
    }

    pub(super) fn items(&self) -> impl Iterator<Item = &Item> {
        self.selected.iter().filter_map(|spot| self.item(spot))
    }

    /// The item that has the setting.
    pub(super) fn owner(&self, extra: Option<&str>) -> Option<&Item> {
        let mut tests = self.test_items.iter();
        if let Some(test) = tests.find(|test| Some(test.id.as_str()) == extra) {
            return Some(test);
        }
        if let Some(plugin) = extra.filter(|id| id.starts_with(PLUGIN)) {
            let mut plugins = self.plugin_items.iter();
            return Some(&plugins.find(|(item, _)| item.id == plugin)?.0);
        }
        let item = self.only_item()?;
        match extra {
            Some(id) => item.with_extras().find(|item| item.id == id),
            None => Some(item),
        }
    }

    pub(super) fn field_of(&self, key: &SettingKey) -> Option<&Field> {
        let info = self.info(&self.owner(key.extra.as_deref())?.action)?;
        info.fields.iter().find(|field| field.key == key.key)
    }

    fn set(&mut self, key: &SettingKey, value: Value, cx: &mut Context<Self>) {
        let Some(id) = self.owner(key.extra.as_deref()).map(|item| item.id.clone()) else {
            return;
        };
        if id.starts_with(PLUGIN) {
            return self.set_option(&id, &key.key, value, cx);
        }
        let name = Key::Setting(key.clone()).name();
        self.change_owner(&name, &id, |item| set_setting(item, &key.key, value), cx);
    }

    /// `id` can also be that of a test in the open branch.
    pub(super) fn change_owner(
        &mut self,
        field: &str,
        id: &str,
        change: impl FnOnce(&mut Item),
        cx: &mut Context<Self>,
    ) {
        if self.is_test(id) {
            self.document.change_item(Some(field), id, change);
        } else {
            self.document.change_page(Some(field), |page| {
                if let Some(item) = page.find_mut(id) {
                    change(item);
                }
            });
        }
        self.changed(cx);
    }

    /// Like `set`, as a step of its own for undo.
    /// Whether this other field has no value yet. Then somebody has to choose one there first.
    pub(super) fn leads_to(
        &mut self,
        key: &SettingKey,
        needed: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let needed = SettingKey {
            extra: key.extra.clone(),
            key: needed.into(),
        };
        let owner = self.owner(needed.extra.as_deref());
        let Some((item, field)) = owner.zip(self.field_of(&needed)) else {
            return false;
        };
        if !value_text(&value_of(item, field)).trim().is_empty() {
            return false;
        }
        let text = format!("Choose this first: {}", field.label);
        let is_searched = matches!(
            field.kind,
            FieldKind::Choice {
                search: Some(_),
                ..
            }
        );
        self.tell_problem(text, cx);
        if is_searched {
            self.open_finder(&needed, None, window, cx);
        }
        true
    }

    fn set_once(&mut self, key: &SettingKey, value: Value, cx: &mut Context<Self>) {
        self.document.end_field();
        self.set(key, value, cx);
    }

    pub(super) fn chosen_widget(&self) -> Option<&usrdeck_core::model::Widget> {
        let [Spot::Widget(id)] = self.selected.as_slice() else {
            return None;
        };
        let mut widgets = self.document.page()?.strip.iter();
        widgets.find(|widget| widget.item.id == *id)
    }

    /// What the document says for a field.
    fn text_of(&self, key: &Key) -> String {
        if let Key::Routine(key) = key {
            return self.routine_text(key).unwrap_or_default();
        }
        let look = |part: fn(&Look) -> &Option<String>| {
            let mut items = self.items();
            items
                .next()
                .and_then(|item| part(&item.look).clone())
                .unwrap_or_default()
        };
        match key {
            Key::Title => look(|look| &look.title),
            Key::Accent => look(|look| &look.accent),
            Key::Color => look(|look| &look.color),
            Key::IconColor => look(|look| &look.icon_color),
            Key::Background => look(|look| &look.background),
            Key::Routine(_) => String::new(),
            Key::X => self
                .chosen_widget()
                .map_or_else(String::new, |w| w.x.to_string()),
            Key::Width => {
                let widget = self.chosen_widget();
                widget.map_or_else(String::new, |widget| widget.width.to_string())
            }
            Key::ButtonTitle(id) => {
                let title = self
                    .owner(Some(id))
                    .and_then(|item| item.look.title.clone());
                title.unwrap_or_default()
            }
            Key::FolderName => {
                let page = self
                    .folder()
                    .and_then(|id| self.document.profile()?.page(id));
                page.map_or_else(String::new, |page| page.name.clone())
            }
            Key::ShowName => {
                let show = self.chosen_show();
                show.map_or_else(String::new, |show| show.name.clone())
            }
            Key::Every => {
                let every = self.chosen_show().and_then(|show| show.every);
                every.map_or_else(String::new, |every| every.to_string())
            }
            Key::Stay => {
                let show = self.chosen_show();
                let stay = show.and_then(|show| show.time_of(self.slide_of(show)));
                stay.map_or_else(String::new, |stay| stay.to_string())
            }
            Key::Setting(key) => match (self.owner(key.extra.as_deref()), self.field_of(key)) {
                (Some(item), Some(field)) => value_text(&value_of(item, field)),
                _ => String::new(),
            },
        }
    }

    fn means_the_same(&self, key: &Key, one: &str, other: &str) -> bool {
        let is_number = match key {
            Key::X | Key::Width | Key::Every | Key::Stay => true,
            Key::Routine(key) => key.is_number(),
            Key::Accent | Key::Color | Key::IconColor | Key::Background => {
                return read_color(one) == read_color(other);
            }
            Key::Title | Key::ButtonTitle(_) | Key::ShowName | Key::FolderName => false,
            Key::Setting(key) => match self.field_of(key).map(|field| &field.kind) {
                Some(FieldKind::Color) => return read_color(one) == read_color(other),
                Some(FieldKind::Number { .. }) => true,
                _ => false,
            },
        };
        if is_number {
            read_number(one) == read_number(other)
        } else {
            one == other
        }
    }

    /// Makes new fields for another item, and shows changes from elsewhere, such as undo.
    pub(super) fn refresh_fields(&mut self, cx: &mut Context<Self>) {
        let has_routine = self.settings_open == Some(settings_page::Category::Routines);
        self.test_items = if has_routine {
            self.routine_items()
        } else {
            self.open_tests()
        };
        self.ask_program_names(cx);
        self.ask_names();
        let mut keys = Vec::new();
        for test in &self.test_items {
            let info = self.info(&test.action).into_iter();
            keys.extend(info.flat_map(|info| text_keys(&info.fields, Some(test.id.clone()))));
        }
        if self.items().next().is_some() {
            keys.extend([Key::Accent, Key::Color, Key::IconColor, Key::Background]);
        }
        let show = self.chosen_show().map(|show| show.id.clone());
        if show.is_some() {
            keys.extend([Key::ShowName, Key::Every, Key::Stay]);
        }
        if let Some(item) = self.only_item() {
            keys.push(Key::Title);
            if self.folder().is_some() {
                keys.push(Key::FolderName);
            }
            if self.chosen_widget().is_some() {
                keys.extend([Key::X, Key::Width]);
            }
            let buttons = item.menu.iter().flat_map(usrdeck_core::model::Menu::items);
            keys.extend(buttons.map(|button| Key::ButtonTitle(button.id.clone())));
            for owner in item.with_extras() {
                let extra = (owner.id != item.id).then(|| owner.id.clone());
                keys.extend(self.info(&owner.action).into_iter().flat_map(|info| {
                    let extra = extra.clone();
                    text_keys(&info.fields, extra)
                }));
            }
        }
        if self.settings_open == Some(settings_page::Category::Plugins) {
            keys.clear();
            for (item, info) in &self.plugin_items {
                keys.extend(text_keys(&info.fields, Some(item.id.clone())));
            }
        }
        let routine = self.routines.open.as_ref().filter(|_| has_routine);
        if has_routine {
            // Those of the deck are not there now.
            let is_here = |key: &Key| {
                let Key::Setting(key) = key else { return false };
                let mut items = self.test_items.iter();
                items.any(|item| Some(&item.id) == key.extra.as_ref())
            };
            keys.retain(is_here);
            keys.extend(self.routine_keys().into_iter().map(Key::Routine));
        }
        let ids: Vec<&str> = self.items().map(|item| item.id.as_str()).collect();
        let of = format!("{ids:?} {show:?} {routine:?} {keys:?}");
        if self.fields.of != of {
            self.fields = Fields {
                of,
                ..Fields::default()
            };
            for key in keys {
                let text = self.text_of(&key);
                self.add_field(key, text, cx);
            }
            return;
        }
        for ix in 0..self.fields.text.len() {
            let field = &self.fields.text[ix];
            let text = self.text_of(&field.key);
            if !self.means_the_same(&field.key, &text, &field.seen) {
                self.show_text(ix, text, cx);
            }
        }
    }

    fn show_text(&mut self, ix: usize, text: String, cx: &mut Context<Self>) {
        let field = &mut self.fields.text[ix];
        field.seen.clone_from(&text);
        field.input.update(cx, |input, cx| input.set_text(text, cx));
    }

    fn add_field(&mut self, key: Key, text: String, cx: &mut Context<Self>) {
        let placeholder: SharedString = match &key {
            Key::Title => self.own_name().into(),
            Key::ButtonTitle(id) => self
                .owner(Some(id))
                .map_or_else(String::new, |item| self.name_of(item))
                .into(),
            Key::Accent | Key::Color | Key::IconColor | Key::Background => "Automatic".into(),
            Key::Setting(key) => match self.field_of(key) {
                Some(field) => match &field.kind {
                    FieldKind::Text { placeholder } | FieldKind::Program { placeholder, .. } => {
                        placeholder.clone().into()
                    }
                    FieldKind::Color if value_text(&field.default).is_empty() => {
                        self.empty_color(key).into()
                    }
                    FieldKind::Color => "#rrggbb".into(),
                    _ => "".into(),
                },
                None => "".into(),
            },
            Key::Routine(key) => key.placeholder().into(),
            _ => "".into(),
        };
        let input = cx.new(|cx| Input::new(text.clone(), placeholder, cx).tab_stop());
        let (typed, done) = (key.clone(), key.clone());
        self.fields.subscriptions.extend([
            cx.observe(&input, move |this, _, cx| this.typed(&typed, cx)),
            cx.subscribe(&input, move |this, _, event, cx| match event {
                InputEvent::Up => this.step_number(&done, 1., cx),
                InputEvent::Down => this.step_number(&done, -1., cx),
                // Text that could not be used does not stay there.
                InputEvent::Submit | InputEvent::Leave => {
                    this.send_options();
                    this.document.end_field();
                    let ix = this.fields.text.iter().position(|field| field.key == done);
                    if let Some(ix) = ix {
                        let text = this.text_of(&done);
                        if this.fields.text[ix].seen != text {
                            this.show_text(ix, text, cx);
                        }
                    }
                }
                InputEvent::Cancel => {}
            }),
        ]);
        self.fields.text.push(TextField {
            key,
            input,
            seen: text,
        });
    }

    /// What a reset would lead to, in words. None: there is nothing to reset.
    fn reset_goal(&self, key: &Key) -> Option<String> {
        let changed = |part: fn(&Look) -> bool| self.items().any(|item| part(&item.look));
        let automatic = |is_changed: bool| is_changed.then(|| "Automatic".to_string());
        match key {
            Key::Title => changed(|look| look.title.is_some()).then(|| self.own_name()),
            Key::Accent => automatic(changed(|look| look.accent.is_some())),
            Key::Color => automatic(changed(|look| look.color.is_some())),
            Key::IconColor => automatic(changed(|look| look.icon_color.is_some())),
            Key::Background => automatic(changed(|look| look.background.is_some())),
            Key::ButtonTitle(id) => {
                let button = self.owner(Some(id))?;
                button.look.title.as_ref()?;
                Some(self.name_of(button))
            }
            Key::Stay => {
                let show = self.chosen_show()?;
                show.slide(self.slide_of(show))?.stay?;
                Some(format!("{} s", show.every?))
            }
            Key::X
            | Key::Width
            | Key::ShowName
            | Key::FolderName
            | Key::Every
            | Key::Routine(_) => None,
            Key::Setting(key) => {
                let (item, field) = (self.owner(key.extra.as_deref())?, self.field_of(key)?);
                // It has a button for that inside.
                if matches!(
                    field.kind,
                    FieldKind::Choice {
                        search: Some(_),
                        ..
                    }
                ) {
                    return None;
                }
                let value = item.settings.get(&field.key)?;
                let is_empty = |value: &Value| value.is_null() || value == "";
                if *value == field.default || is_empty(value) && is_empty(&field.default) {
                    return None;
                }
                Some(self.default_text(key, field))
            }
        }
    }

    fn default_text(&self, key: &SettingKey, field: &Field) -> String {
        let text = value_text(&field.default);
        match &field.kind {
            FieldKind::Switch if field.default == true => "on".into(),
            FieldKind::Switch => "off".into(),
            FieldKind::Choice { options, .. } => {
                let mut options = options.iter();
                let option = options.find(|option| option.value == field.default);
                option.map_or(text, |option| option.label.clone())
            }
            FieldKind::Color if text.is_empty() => self.empty_color(key).into(),
            FieldKind::Shortcut if !text.is_empty() => shortcut_text(&text),
            _ if text.is_empty() => "nothing".into(),
            _ => text,
        }
    }

    /// Takes the value away instead of writing the default, so a later default counts too.
    fn reset(&mut self, key: &Key, cx: &mut Context<Self>) {
        self.document.end_field();
        let name = format!("reset {}", key.name());
        match key {
            Key::Title => self.change_item(&name, |item| item.look.title = None, cx),
            Key::Accent => self.change_item(&name, |item| item.look.accent = None, cx),
            Key::Color => self.change_item(&name, |item| item.look.color = None, cx),
            Key::IconColor => self.change_item(&name, |item| item.look.icon_color = None, cx),
            Key::Background => self.change_item(&name, |item| item.look.background = None, cx),
            Key::ButtonTitle(id) => self.change_button(&name, id, |look| look.title = None, cx),
            Key::Stay => self.set_stay(&name, None, cx),
            Key::X
            | Key::Width
            | Key::ShowName
            | Key::FolderName
            | Key::Every
            | Key::Routine(_) => {}
            Key::Setting(key) => self.unset(&name, key, cx),
        }
        self.document.end_field();
    }

    fn unset(&mut self, name: &str, key: &SettingKey, cx: &mut Context<Self>) {
        let Some(id) = self.owner(key.extra.as_deref()).map(|item| item.id.clone()) else {
            return;
        };
        if id.starts_with(PLUGIN) {
            let default = self.field_of(key).map(|field| field.default.clone());
            return self.set_option(&id, &key.key, default.unwrap_or_default(), cx);
        }
        let unset = |item: &mut Item| {
            if let Some(settings) = item.settings.as_object_mut() {
                settings.remove(&key.key);
            }
        };
        self.change_owner(name, &id, unset, cx);
    }

    /// At the end of a control.
    pub(super) fn reset_slot(
        &self,
        key: Key,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let name = format!("reset {}", key.name());
        let goal = self.reset_goal(&key);
        let run = cx.listener(move |this, _, _, cx| this.reset(&key, cx));
        reset_slot(name, goal, theme, run)
    }

    fn advanced_keys(&self) -> Vec<Key> {
        let mut keys = vec![Key::Accent, Key::Color, Key::IconColor, Key::Background];
        let info = self.only_item().and_then(|item| self.info(&item.action));
        let fields = info.map_or(&[][..], |info| &info.fields);
        keys.extend(fields.iter().filter(|field| field.advanced).map(|field| {
            Key::Setting(SettingKey {
                extra: None,
                key: field.key.clone(),
            })
        }));
        keys
    }

    fn reset_advanced(&mut self, cx: &mut Context<Self>) {
        let keys = self.advanced_keys();
        self.document.end_field();
        self.change_item(
            "reset all",
            |item| {
                item.look.accent = None;
                item.look.color = None;
                item.look.icon_color = None;
                item.look.background = None;
                item.look.font = None;
                item.look.effect = None;
                for key in &keys {
                    if let (Key::Setting(key), Some(settings)) =
                        (key, item.settings.as_object_mut())
                    {
                        settings.remove(&key.key);
                    }
                }
            },
            cx,
        );
        self.document.end_field();
    }

    /// What the deck shows as long as there is no title.
    fn own_name(&self) -> String {
        let name = self.only_item().map(|item| self.name_of(item));
        name.unwrap_or_default()
    }

    /// What a color without a value means. Our own actions take the accent color then.
    fn empty_color(&self, key: &SettingKey) -> &'static str {
        let owner = self.owner(key.extra.as_deref());
        let ours = ["builtin/", "spotify/", "tidal/"];
        if owner.is_some_and(|item| ours.iter().any(|name| item.action.starts_with(name))) {
            "Accent color"
        } else {
            "Automatic"
        }
    }

    fn typed(&mut self, key: &Key, cx: &mut Context<Self>) {
        let mut fields = self.fields.text.iter_mut();
        let Some(field) = fields.find(|field| field.key == *key) else {
            return;
        };
        let text = field.input.read(cx).text().to_string();
        if text == field.seen {
            return;
        }
        field.seen.clone_from(&text);
        let input = field.input.clone();
        if !self.take_text(key, &text, cx) {
            input.update(cx, |input, cx| input.set_error(true, cx));
        }
    }

    /// Returns whether the text can be used.
    fn take_text(&mut self, key: &Key, text: &str, cx: &mut Context<Self>) -> bool {
        let name = key.name();
        match key {
            Key::Title => {
                let title = (!text.is_empty()).then(|| text.to_string());
                self.change_item(&name, |item| item.look.title.clone_from(&title), cx);
            }
            Key::Accent | Key::Color | Key::IconColor | Key::Background => {
                let Some(color) = read_color(text) else {
                    return false;
                };
                self.change_item(
                    &name,
                    |item| {
                        let part = match key {
                            Key::Accent => &mut item.look.accent,
                            Key::Color => &mut item.look.color,
                            Key::IconColor => &mut item.look.icon_color,
                            _ => &mut item.look.background,
                        };
                        part.clone_from(&color);
                    },
                    cx,
                );
            }
            Key::X | Key::Width => {
                let number = text.trim().parse::<u32>().ok();
                return number.is_some_and(|number| self.set_place(key, number, cx));
            }
            Key::ButtonTitle(id) => {
                let title = (!text.is_empty()).then(|| text.to_string());
                self.change_button(&name, id, |look| look.title = title, cx);
            }
            Key::FolderName => {
                let id = self.folder().map(str::to_string);
                if let Some(id) = id.filter(|_| !text.trim().is_empty()) {
                    self.document.rename_folder(&name, &id, text.trim());
                    self.changed(cx);
                }
            }
            Key::Routine(key) => return self.take_routine_text(key, text, cx),
            Key::ShowName => self.change_show(&name, |show| show.name = text.trim().into(), cx),
            Key::Stay => {
                let stay = text.trim().parse::<u32>().ok();
                let Some(stay) = stay.filter(|stay| (1..=MOST_SECONDS).contains(stay)) else {
                    return false;
                };
                self.set_stay(&name, Some(stay), cx);
            }
            Key::Every => {
                let every = text.trim().parse::<u32>().ok();
                let Some(every) = every.filter(|every| (1..=MOST_SECONDS).contains(every)) else {
                    return false;
                };
                self.change_show(&name, |show| show.every = Some(every), cx);
            }
            Key::Setting(setting) => {
                let Some(field) = self.field_of(setting) else {
                    return false;
                };
                let value = match field.kind {
                    FieldKind::Number { min, max, .. } => match read_number(text) {
                        Some(number) if (min..=max).contains(&number) => number_value(number),
                        _ => return false,
                    },
                    FieldKind::Color => match read_color(text) {
                        Some(Some(color)) => Value::String(color),
                        Some(None) => {
                            self.unset(&name, setting, cx);
                            return true;
                        }
                        None => return false,
                    },
                    _ => Value::String(text.into()),
                };
                self.set(setting, value, cx);
            }
        }
        true
    }

    /// Only when the widget fits there.
    fn set_place(&mut self, key: &Key, number: u32, cx: &mut Context<Self>) -> bool {
        let (Some(widget), Some(strip)) = (self.chosen_widget(), self.strip()) else {
            return false;
        };
        let (id, mut x, mut width) = (widget.item.id.clone(), widget.x, widget.width);
        if *key == Key::X {
            x = number;
        } else {
            width = number;
        }
        let gaps = self.document.page();
        let gaps = gaps.map(|page| strip::gaps(page, strip, Some(&id)));
        let mut gaps = gaps.unwrap_or_default().into_iter();
        let fits = width >= strip::MIN_WIDTH
            && x.checked_add(width)
                .is_some_and(|end| gaps.any(|(from, to)| from <= x && end <= to));
        if fits {
            self.document.change_page(Some(&key.name()), |page| {
                strip::place(page, strip, &id, (x, width));
            });
            self.changed(cx);
        }
        fits
    }

    fn step_number(&mut self, key: &Key, by: f64, cx: &mut Context<Self>) {
        let (min, max, step) = match key {
            Key::X => (0., f64::from(u32::MAX), 10.),
            Key::Width => (f64::from(strip::MIN_WIDTH), f64::from(u32::MAX), 10.),
            Key::Every | Key::Stay => (1., f64::from(MOST_SECONDS), 1.),
            Key::Routine(key) => match key.range() {
                Some(range) => range,
                None => return,
            },
            Key::Setting(setting) => match self.field_of(setting).map(|field| &field.kind) {
                Some(FieldKind::Number { min, max, step }) => (*min, *max, *step),
                _ => return,
            },
            _ => return,
        };
        let step = if step > 0. { step } else { 1. };
        let now = read_number(&self.text_of(key)).unwrap_or(min);
        let text = number_text((now + by * step).clamp(min, max));
        if self.take_text(key, &text, cx) {
            self.refresh_fields(cx);
        }
    }

    #[cfg(test)]
    pub(super) fn text_in(&self, is: impl Fn(&Key) -> bool, cx: &gpui::App) -> Option<String> {
        let mut fields = self.fields.text.iter();
        let field = fields.find(|field| is(&field.key))?;
        Some(field.input.read(cx).text().to_string())
    }

    #[cfg(test)]
    pub(super) fn field_texts(&self, cx: &gpui::App) -> Vec<String> {
        let fields = self.fields.text.iter();
        fields
            .map(|field| field.input.read(cx).text().to_string())
            .collect()
    }

    pub(super) fn focus_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut fields = self.fields.text.iter();
        if let Some(field) = fields.find(|field| field.key == Key::Title) {
            let input = field.input.clone();
            input.update(cx, |input, cx| input.select_all_text(cx));
            window.focus(&input.focus_handle(cx), cx);
        }
    }

    /// Gets every key while a shortcut is being recorded.
    pub(super) fn record_shortcut(&mut self, event: &KeystrokeEvent, cx: &mut Context<Self>) {
        let Some(key) = self.fields.recording.clone() else {
            return;
        };
        cx.stop_propagation();
        if let Some(keys) = shortcut(&event.keystroke) {
            self.fields.recording = None;
            self.set_once(&key, json!(keys), cx);
        }
    }

    // Popups

    /// What a button in the menu of the widget looks like.
    pub(super) fn change_button(
        &mut self,
        field: &str,
        id: &str,
        change: impl FnOnce(&mut Look),
        cx: &mut Context<Self>,
    ) {
        self.document.change_page(Some(field), |page| {
            if let Some(item) = page.find_mut(id) {
                change(&mut item.look);
            }
        });
        self.changed(cx);
    }

    pub(super) fn pick_icon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_icon_of(None, window, cx);
    }

    /// `button` is the id of one in the menu of the widget.
    pub(super) fn pick_icon_of(
        &mut self,
        button: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_popups(window, cx);
        let item = match &button {
            Some(id) => self.owner(Some(id)),
            None => self.items().next(),
        };
        let current = item.and_then(|item| item.look.icon.clone());
        let daemon = self.link.clone();
        let ids = self.icon_goals(button.as_deref());
        let picker = cx.new(|cx| IconPicker::new(current, daemon, window, cx));
        self.popup = vec![cx.subscribe_in(
            &picker,
            window,
            move |this, _, event: &crate::icon_picker::Chosen, window, cx| {
                use crate::icon_picker::Chosen;
                if matches!(event, Chosen::OfFile) {
                    return this.ask_for_icon(ids.clone(), cx);
                }
                this.close_popups(window, cx);
                match event {
                    Chosen::Icon(icon) => this.take_icon(&ids, icon.as_deref(), cx),
                    Chosen::OfProgram => this.pick_icon_of_program(ids.clone(), window, cx),
                    Chosen::OfFile | Chosen::Nothing => {}
                }
            },
        )];
        self.icon_picker = Some(picker);
        cx.notify();
    }

    fn pick_icon_of_program(
        &mut self,
        ids: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let take = move |this: &mut Self, program: &Program, cx: &mut Context<Self>| {
            let Some(path) = program.icon.clone() else {
                return this.tell_problem(format!("{} has no icon.", program.name), cx);
            };
            let ids = ids.clone();
            this.keep_files(&[path], cx, move |this, names, cx| {
                this.take_icon(&ids, names.first().map(String::as_str), cx);
            });
        };
        self.pick_program(true, take, window, cx);
    }

    /// Under the label, for a command that nobody can read.
    fn program_name(&self, field: &Field, item: &Item) -> Option<&String> {
        if !matches!(field.kind, FieldKind::Program { .. }) {
            return None;
        }
        let command = item.settings.get(&field.key)?.as_str()?;
        self.program_names.get(command)?.as_ref()
    }

    fn ask_program_names(&mut self, cx: &mut Context<Self>) {
        let own = self.only_item().into_iter().flat_map(Item::with_extras);
        let mut wanted = Vec::new();
        for item in own.chain(&self.test_items) {
            let fields = self.info(&item.action).into_iter();
            let fields = fields.flat_map(|info| &info.fields);
            let commands = fields
                .filter(|field| matches!(field.kind, FieldKind::Program { .. }))
                .filter_map(|field| item.settings.get(&field.key)?.as_str());
            wanted.extend(
                commands
                    .filter(|line| is_unreadable(line))
                    .map(String::from),
            );
        }
        for command in wanted {
            if self.program_names.contains_key(&command) {
                continue;
            }
            self.program_names.insert(command.clone(), None);
            let line = command.clone();
            let name = cx.background_spawn(async move { name_of(&line) });
            cx.spawn(async move |this, cx| {
                let name = name.await;
                this.update(cx, |this, cx| {
                    this.program_names.insert(command, name);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    /// The command, and the name if there is none or it is the one of the program before.
    fn take_program(&mut self, key: &SettingKey, program: &Program, cx: &mut Context<Self>) {
        let Some(owner) = self.owner(key.extra.as_deref()) else {
            return;
        };
        let (id, before) = (owner.id.clone(), owner.settings[&key.key].clone());
        if id.starts_with(PLUGIN) {
            self.set_once(key, json!(program.command), cx);
            return self.refresh_fields(cx);
        }
        let name = SettingKey {
            extra: key.extra.clone(),
            key: "name".into(),
        };
        let has_name = self
            .field_of(&name)
            .is_some_and(|field| matches!(field.kind, FieldKind::Text { .. }));
        let old = value_text(&owner.settings["name"]);
        let is_of_last = self
            .last_program
            .as_ref()
            .is_some_and(|last| old == last.name && before == json!(last.command));
        self.document.end_field();
        let take = |item: &mut Item| {
            set_setting(item, &key.key, json!(program.command));
            if has_name && (old.trim().is_empty() || is_of_last) {
                set_setting(item, "name", json!(program.name));
            }
        };
        self.change_owner("program", &id, take, cx);
        self.document.end_field();
        self.last_program = Some(program.clone());
        self.refresh_fields(cx);
    }

    /// A field with a list of programs, and with files if it can be one.
    fn program_box(
        &self,
        key: SettingKey,
        files: bool,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let name = key.name();
        let small = |what: &str, icon: Icon, size: f32, hover| {
            let id = format!("{what} {name}");
            let button = div()
                .id(SharedString::from(id.clone()))
                .debug_selector(|| id)
                .size(px(24.))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .cursor_pointer()
                .hover(move |button| button.bg(hover))
                .child(icon.draw(size, theme.muted));
            keyboard(button, theme)
        };
        let of_files = files.then(|| {
            let key = key.clone();
            small("files", Icon::FolderOpen, 14., theme.hover)
                .tooltip(tip("Choose a file or folder"))
                .on_click(
                    cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                        let editor = cx.entity();
                        let entry = |label: &'static str, is_folder: bool| {
                            let (editor, key) = (editor.clone(), key.clone());
                            menu::Item::action(label, move |_, cx| {
                                editor.update(cx, |this, cx| {
                                    this.choose_path(key.clone(), is_folder, cx);
                                });
                            })
                        };
                        let entries = vec![entry("File…", false), entry("Folder…", true)];
                        this.show_menu(entries, event.position(), window, cx);
                    }),
                )
        });
        let text_key = Key::Setting(key.clone());
        let programs = small("programs", Icon::CaretDown, 11., theme.track)
            .bg(theme.hover)
            .tooltip(tip("Choose a program"))
            .on_click(cx.listener(move |this, _, window, cx| {
                let key = key.clone();
                let take = move |this: &mut Self, program: &Program, cx: &mut Context<Self>| {
                    this.take_program(&key, program, cx);
                };
                this.pick_program(false, take, window, cx);
            }));
        self.text_box(&text_key, theme, window, cx)
            .pr(px(5.))
            .gap(px(4.))
            .children(of_files)
            .child(programs)
    }

    pub(super) fn pick_color(
        &mut self,
        key: Key,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_popups(window, cx);
        let current = theme::color(&self.text_of(&key));
        let automatic = match &key {
            Key::Setting(key) => {
                let field = self.field_of(key);
                field.map_or_else(String::new, |field| self.default_text(key, field))
            }
            _ => "Automatic".into(),
        };
        let picker = cx.new(|cx| ColorPicker::new(current, automatic, at, window, cx));
        self.popup = vec![cx.subscribe_in(
            &picker,
            window,
            move |this, _, event: &Picked, window, cx| match event {
                Picked::Color(color) => {
                    this.take_text(&key, color.as_deref().unwrap_or_default(), cx);
                    this.refresh_fields(cx);
                }
                Picked::Done => {
                    this.document.end_field();
                    this.close_popups(window, cx);
                }
            },
        )];
        self.color_picker = Some(picker);
        cx.notify();
    }

    fn pick_font(
        &mut self,
        choose: fn(&mut Self, Option<String>, &mut Context<Self>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::quick::{Goal, Quick};
        self.close_popups(window, cx);
        let goals = self.fonts.iter().cloned().map(Goal::Font).collect();
        let quick = cx.new(|cx| Quick::new(goals, "Fonts", window, cx));
        self.popup = vec![cx.subscribe_in(
            &quick,
            window,
            move |this, _, goal: &Option<Goal>, window, cx| {
                this.close_popups(window, cx);
                if let Some(Goal::Font(font)) = goal {
                    choose(this, Some(font.clone()), cx);
                }
                cx.notify();
            },
        )];
        self.quick = Some(quick);
        cx.notify();
    }

    fn choose_path(&mut self, key: SettingKey, is_folder: bool, cx: &mut Context<Self>) {
        let asked = cx.prompt_for_paths(PathPromptOptions {
            files: !is_folder,
            directories: is_folder,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        let ids = self.fields.of.clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = asked.await else {
                return;
            };
            let Some(path) = paths.first() else { return };
            let path = path.to_string_lossy().into_owned();
            this.update(cx, |this, cx| {
                // Something else can be selected by now.
                if this.fields.of == ids {
                    this.take_text(&Key::Setting(key), &path, cx);
                    this.refresh_fields(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    // Drawing

    pub(super) fn inspector(
        &self,
        width: f32,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let body = div()
            .id("inspector")
            .debug_selector(|| "inspector".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.inspector_scroll)
            .px(px(24.))
            .py(px(18.))
            .flex()
            .flex_col()
            .gap(px(16.));
        if let Some(panel) = self.sharing_panel(theme, cx) {
            return body.child(panel).into_any_element();
        }
        let body = body
            .children(self.slide_bar(theme, window, cx))
            .children(self.block_bar(theme, window, cx));
        let count = self.items().count();
        if count == 0 {
            let text = match self.selected.as_slice() {
                [] => "Nothing is selected.",
                [Spot::Key(_)] => "This key is empty.",
                [Spot::Dial(_)] => "This dial has no action of its own.",
                [Spot::Gap(_)] => "This part of the touch strip is empty.",
                [Spot::Background] => "Nothing lies behind the touch strip.",
                _ => "These places are empty.",
            };
            let hint = if self.selected.is_empty() {
                "Click a key, a dial or the touch strip to change what it does."
            } else {
                "Drag an action here from the list, or press Enter to search for one."
            };
            let picture = self.can_show_picture().then(|| {
                let choose = keyboard(button("Show a picture…", theme), theme)
                    .on_click(cx.listener(|this, _, _, cx| this.ask_for_look(cx)));
                div().flex().child(choose)
            });
            return body
                .child(heading(text))
                .children(self.control_line(theme, cx))
                .child(div().text_color(theme.muted).child(hint))
                .children(picture)
                .children(self.background_row(theme, cx))
                .into_any_element();
        }
        let look = self.look_fields(count, theme, window, cx);
        let two = width >= TWO_COLUMNS;
        let Some(item) = self.only_item() else {
            return body
                .child(heading(format!("{count} selected")))
                .child(look.max_w(px(360.)))
                .child(self.advanced(two, theme, window, cx))
                .into_any_element();
        };
        let info = self.info(&item.action);
        let name = info.map_or("Unknown action", |info| info.name.as_str());
        let note = match info {
            Some(info) => info.note.clone(),
            None => format!(
                "No running plugin has {}. Its settings are kept.",
                item.action
            ),
        };
        let help = info.and_then(|info| info.help.clone());
        let help = help.filter(|address| is_web(address));
        let help = help.map(|address| web_link("help", "Help", address, theme));
        let is_behind = self.selected.as_slice() == [Spot::Background];
        let remover = is_behind.then(|| self.background_remover(theme, cx));
        let note = if is_behind {
            format!("Lies behind the whole touch strip. {note}")
        } else {
            note
        };
        let title = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.))
                    .child(heading(name.to_string()))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(16.))
                            .children(help)
                            .children(remover),
                    ),
            )
            .when(!note.is_empty(), |title| {
                title.child(
                    div()
                        .text_size(px(12.))
                        .text_color(if info.is_some() {
                            theme.muted
                        } else {
                            theme.danger
                        })
                        .child(note),
                )
            });
        let settings = self.own_fields(item, None, false, theme, window, cx);
        let columns = div()
            .flex()
            .gap(px(if two { 40. } else { 10. }))
            .when(!two, |columns| columns.flex_col())
            .child(if two { look.flex_1().min_w_0() } else { look })
            .child(if two {
                settings.flex_1().min_w_0()
            } else {
                settings
            });
        body.child(title)
            .children(self.control_line(theme, cx))
            .children(self.item_grants(item, theme, cx))
            .child(columns)
            .children(self.turns(item, theme, cx))
            .children(self.gestures(item, theme, window, cx))
            .children(self.hold_menu(item, theme, window, cx))
            .child(self.advanced(two, theme, window, cx))
            .into_any_element()
    }

    fn look_fields(
        &self,
        count: usize,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let first = self.items().next();
        let hidden = first.is_some_and(|item| item.look.hide_title);
        let own_icon = first.is_some_and(|item| item.look.icon.is_some());
        let icon = first.map(|item| self.icon_of(item)(18., theme.text));
        let title = (count == 1).then(|| {
            let shown = keyboard(switch("show title", !hidden, theme), theme)
                .tooltip(tip(if hidden {
                    "Show the title"
                } else {
                    "Hide the title"
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.document.end_field();
                    this.change_item("hide", |item| item.look.hide_title = !hidden, cx);
                }));
            row("Title", "", theme)
                .child(self.text_box(&Key::Title, theme, window, cx).flex_1())
                .child(self.reset_slot(Key::Title, theme, cx))
                .child(shown)
        });
        let icon = row("Icon", "", theme)
            .child(
                button("Choose icon…", theme)
                    .map(|button| keyboard(button, theme))
                    .gap(px(10.))
                    .px(px(10.))
                    .children(icon)
                    .on_click(cx.listener(|this, _, window, cx| this.pick_icon(window, cx))),
            )
            .child(reset_slot(
                "reset icon",
                own_icon.then(|| "the icon of the action".into()),
                theme,
                cx.listener(|this, _, _, cx| {
                    this.document.end_field();
                    this.change_item("icon", |item| item.look.icon = None, cx);
                }),
            ));
        let folder = self.folder().filter(|_| count == 1).map(|id| {
            let id = id.to_string();
            let open = button("Open folder", theme)
                .on_click(cx.listener(move |this, _, _, cx| this.open_page(&id, cx)));
            row("Name", "Of the folder", theme)
                .child(self.text_box(&Key::FolderName, theme, window, cx).flex_1())
                .child(keyboard(open, theme))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(folder)
            .children(title)
            .child(icon)
            .children(self.span_row(theme, cx))
            .children(self.dial_links(theme, cx))
            .children(self.link_row(theme, cx))
    }

    /// What is rarely needed. Closed at first.
    fn advanced(&self, two: bool, theme: Theme, window: &Window, cx: &mut Context<Self>) -> Div {
        let is_open = self.advanced_open;
        let head = div()
            .id("advanced")
            .debug_selector(|| "advanced".into())
            .h(px(ROW))
            .mx(px(-8.))
            .px(px(8.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .rounded(px(8.))
            .bg(theme.panel)
            .cursor_pointer()
            .hover(|head| head.bg(theme.raised))
            .child(heading("Advanced").text_size(px(13.)))
            .child(chevron("open", is_open, 11., theme.muted))
            .on_click(cx.listener(|this, _, _, cx| {
                this.advanced_open = !this.advanced_open;
                if this.advanced_open {
                    // It is the last part, and what opens should be seen.
                    this.inspector_scroll.scroll_to_bottom();
                }
                cx.notify();
            }));
        let has_own = |item: &Item| item.look.font.is_some() || item.look.effect.is_some();
        let has_own = self.items().any(has_own);
        let mut keys = self.advanced_keys().into_iter();
        let can_reset = is_open && (has_own || keys.any(|key| self.reset_goal(&key).is_some()));
        let all = is_open.then(|| {
            // Stays without its text, because it still has the focus after a click.
            let all = div()
                .when(can_reset, |all| all.debug_selector(|| "reset all".into()))
                .id("reset all")
                .px(px(6.))
                .py(px(2.))
                .rounded(px(5.))
                .bg(theme.panel)
                .text_size(px(12.))
                .text_color(theme.muted);
            keyboard(all, theme)
                .tab_stop(can_reset)
                .when(can_reset, |all| {
                    all.cursor_pointer()
                        .hover(|all| all.text_color(theme.text))
                        .child("Reset all")
                        .on_click(cx.listener(|this, _, _, cx| this.reset_advanced(cx)))
                })
        });
        let section = div().flex().flex_col().gap(px(8.)).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(keyboard(head, theme))
                .children(all),
        );
        if !is_open {
            return section;
        }
        let colors = [
            (
                Key::Accent,
                "Accent color",
                "Automatic: the one of the settings page",
            ),
            (Key::Color, "Color", "Of the title and the icon"),
            (
                Key::IconColor,
                "Icon color",
                "Automatic: the same as the title",
            ),
            (Key::Background, "Background", ""),
        ];
        let colors = colors.map(|(key, name, note)| {
            row(name, note, theme)
                .child(self.color_box(key.clone(), theme, window, cx))
                .child(self.reset_slot(key, theme, cx))
        });
        let font = self.items().next().and_then(|item| item.look.font.clone());
        let font = row("Font", "", theme)
            .child(font_button(
                "font",
                font.clone(),
                theme,
                cx,
                |this, font, cx| {
                    this.document.end_field();
                    this.change_item("font", |item| item.look.font.clone_from(&font), cx);
                },
            ))
            .child(reset_slot(
                "reset font",
                font.is_some().then(|| "Automatic".into()),
                theme,
                cx.listener(|this, _, _, cx| {
                    this.document.end_field();
                    this.change_item("font", |item| item.look.font = None, cx);
                }),
            ));
        let own_effect = self.items().any(|item| item.look.effect.is_some());
        let effect = row("Effect", "When you press, turn or touch it", theme)
            .child(self.item_effect(theme, cx))
            .child(reset_slot(
                "reset effect",
                own_effect.then(|| "As in the settings".into()),
                theme,
                cx.listener(|this, _, _, cx| this.set_item_effect(None, cx)),
            ));
        let colors = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(colors)
            .child(font)
            .child(effect);
        let place =
            self.chosen_widget().map(|_| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        row("Left edge", "In pixels of the touch strip", theme)
                            .child(self.number_box(Key::X, theme, window, cx)),
                    )
                    .child(
                        row("Width", "In pixels of the touch strip", theme).child(self.number_box(
                            Key::Width,
                            theme,
                            window,
                            cx,
                        )),
                    )
            });
        let own = self.only_item();
        let own = own.map(|item| self.own_fields(item, None, true, theme, window, cx));
        let own = own.filter(|_| {
            let info = self.only_item().and_then(|item| self.info(&item.action));
            info.is_some_and(|info| info.fields.iter().any(|field| field.advanced))
        });
        // The settings of the action are on the right, like above.
        let right = match (own, place) {
            (None, None) => None,
            (own, place) => Some(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(own)
                    .children(place),
            ),
        };
        let is_alone = right.is_none();
        section.child(
            div()
                .flex()
                .gap(px(if two { 40. } else { 10. }))
                .when(!two, |parts| parts.flex_col())
                .child(if two {
                    colors.flex_1().min_w_0()
                } else {
                    colors
                })
                .children(right.map(|right| if two { right.flex_1().min_w_0() } else { right }))
                .when(two && is_alone, |parts| parts.child(div().flex_1())),
        )
    }

    /// Only widgets have these.
    fn dial_links(&self, theme: Theme, cx: &mut Context<Self>) -> Option<Div> {
        let widget = self.chosen_widget().filter(|_| self.shape.dials > 0)?;
        let id = widget.item.id.clone();
        let dials = (0..self.shape.dials).map(|dial| {
            let id = id.clone();
            segment(format!("{}", dial + 1), widget.dials.contains(&dial), theme).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.document
                        .change_page(None, |page| strip::toggle_link(page, &id, dial));
                    this.changed(cx);
                }),
            )
        });
        let dials: Vec<_> = dials.collect();
        Some(row("Dials", "", theme).child(segments("dials", theme).children(dials)))
    }

    pub(super) fn own_fields(
        &self,
        item: &Item,
        extra: Option<&str>,
        advanced: bool,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let list = div().flex().flex_col().gap(px(8.));
        let Some(info) = self.info(&item.action) else {
            return list;
        };
        let rows: Vec<_> = info
            .fields
            .iter()
            .filter(|field| field.advanced == advanced)
            .filter(|field| field.counts(&item.settings, &info.fields))
            // The page of a folder comes and goes with the item.
            .filter(|field| item.action != crate::folders::FOLDER || field.key != "page")
            // It has a window of its own.
            .filter(|field| !matches!(field.kind, FieldKind::Code { .. }))
            .map(|field| {
                let value = value_of(item, field);
                let key = SettingKey {
                    extra: extra.map(str::to_string),
                    key: field.key.clone(),
                };
                let name = format!("help {}", key.name());
                let text = if key.key.contains("format") {
                    "All codes and examples"
                } else {
                    "Learn more"
                };
                // The box of a search shows it when it is open.
                let is_search = matches!(
                    field.kind,
                    FieldKind::Choice {
                        search: Some(_),
                        ..
                    }
                );
                let help = field.help.clone();
                let help = help.filter(|address| !is_search && is_web(address));
                let help = help.map(|address| {
                    // Below the control, not below the name.
                    let on_card = extra.is_some_and(|id| id.starts_with(PLUGIN));
                    let link = web_link(name, text, address, theme)
                        .when(on_card, |link| link.bg(theme.raised));
                    div().flex().pl(px(LABEL + 2.)).child(link)
                });
                let reset = self.reset_slot(Key::Setting(key.clone()), theme, cx);
                let play = self.play_button(item, &key, &value, theme, cx);
                let control = self.control(key, field, value, theme, window, cx);
                let note = self.program_name(field, item).unwrap_or(&field.note);
                let row = row(field.label.clone(), note.clone(), theme);
                // The box of a search has a button for that inside.
                let reset = (!is_search).then_some(reset);
                let row = row.child(control).children(play).children(reset);
                div().child(row).children(help)
            })
            .collect();
        let page = info.settings_page.as_ref().filter(|_| !advanced).map(|_| {
            let item = item.id.clone();
            let open = keyboard(button("Open settings…", theme), theme);
            row("More", "", theme).child(open.on_click(cx.listener(move |this, _, _, cx| {
                this.save_now(cx);
                crate::system::let_others_come_forward();
                this.link
                    .send(Call::OpenSettingsPage { item: item.clone() });
            })))
        });
        let code = (!advanced).then(|| self.code_row(item, theme, cx));
        list.children(code.flatten()).children(rows).children(page)
    }

    /// For a list of sounds of our own actions. The file of the user is no part of the list.
    fn settings_to_hear(&self, key: &SettingKey) -> Option<Value> {
        let item = self.owner(key.extra.as_deref())?;
        if key.key != "sound" || !item.action.starts_with("builtin/") {
            return None;
        }
        let mut settings = item.settings.as_object().cloned().unwrap_or_default();
        settings.remove("sound_file");
        let mut fields = self.info(&item.action)?.fields.iter();
        // The default is not in the settings.
        if let Some(volume) = fields.find(|field| field.key == "sound_volume") {
            settings.insert(volume.key.clone(), value_of(item, volume));
        }
        Some(Value::Object(settings))
    }

    /// Plays the sound of a field, or stops it. Plugins can mean something else by these names.
    fn play_button(
        &self,
        item: &Item,
        key: &SettingKey,
        value: &Value,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let is_sound = matches!(key.key.as_str(), "sound" | "sound_file");
        if !is_sound || !item.action.starts_with("builtin/") {
            return None;
        }
        // Without a sound its place stays, so that nothing moves.
        if value.as_str().is_none_or(|value| value.trim().is_empty()) {
            return Some(div().size(px(ROW)).flex_none().into_any_element());
        }
        let is_playing = self.trying.as_ref() == Some(key);
        let (icon, text) = if is_playing {
            (Icon::Stop, "Stop")
        } else {
            (Icon::Play, "Listen")
        };
        let mut settings = item.settings.as_object().cloned().unwrap_or_default();
        // The file wins over the sound of the list, which would never be heard.
        if key.key == "sound" {
            settings.remove("sound_file");
        }
        // The default is not in the settings.
        settings.insert(key.key.clone(), value.clone());
        let own = key.clone();
        let play = tool(format!("play {}", key.name()), icon, theme)
            .tooltip(tip(text))
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.connection != Connection::Online {
                    return;
                }
                let is_playing = this.trying.as_ref() == Some(&own);
                this.trying = (!is_playing).then(|| own.clone());
                this.sounds += 1;
                let settings = if is_playing {
                    json!({})
                } else {
                    Value::Object(settings.clone())
                };
                this.link.send(Call::TrySound { settings });
                cx.notify();
            }));
        Some(play.into_any_element())
    }

    fn control(
        &self,
        key: SettingKey,
        field: &Field,
        value: Value,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let text_key = Key::Setting(key.clone());
        match &field.kind {
            FieldKind::Text { .. } => self
                .text_box(&text_key, theme, window, cx)
                .flex_1()
                .into_any_element(),
            FieldKind::Program { files, .. } => self
                .program_box(key, *files, theme, window, cx)
                .flex_1()
                .into_any_element(),
            FieldKind::Number { .. } => self
                .number_box(text_key, theme, window, cx)
                .into_any_element(),
            FieldKind::Switch => {
                let on = value.as_bool().unwrap_or_default();
                let id = format!("switch {}", key.name());
                let needs = field.needs.clone().filter(|_| !on);
                keyboard(switch(id, on, theme), theme)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(needed) = &needs
                            && this.leads_to(&key, needed, window, cx)
                        {
                            return;
                        }
                        this.set_once(&key, json!(!on), cx);
                    }))
                    .into_any_element()
            }
            FieldKind::Choice {
                search: Some(search),
                ..
            } => self.search_box(key, field, search, theme, cx),
            FieldKind::Choice { options, .. } => self.choice(key, options, &value, theme, cx),
            FieldKind::Color => self
                .color_box(text_key, theme, window, cx)
                .into_any_element(),
            FieldKind::File { .. } | FieldKind::Folder => {
                let is_folder = matches!(field.kind, FieldKind::Folder);
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(self.text_box(&text_key, theme, window, cx).flex_1())
                    .child(
                        tool(format!("choose {}", key.name()), Icon::FolderOpen, theme)
                            .tooltip(tip(if is_folder {
                                "Choose a folder"
                            } else {
                                "Choose a file"
                            }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.choose_path(key.clone(), is_folder, cx);
                            })),
                    )
                    .into_any_element()
            }
            FieldKind::Shortcut => self.shortcut_box(key, &value, theme, cx),
            FieldKind::Code { .. } => div().into_any_element(),
        }
    }

    fn choice(
        &self,
        key: SettingKey,
        options: &[Choice],
        value: &Value,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = key.name();
        let letters: usize = options
            .iter()
            .map(|option| option.label.chars().count())
            .sum();
        // Extras have less room.
        let mut extra = key.extra.iter();
        let is_narrow = extra.any(|id| !id.starts_with(PLUGIN) && !self.is_test(id));
        let most = if is_narrow { 14 } else { 22 };
        if options.len() <= 3 && letters <= most {
            let segments_of = options.iter().map(|option| {
                let (key, new) = (key.clone(), option.value.clone());
                segment(option.label.clone(), option.value == *value, theme).on_click(
                    cx.listener(move |this, _, _, cx| this.set_once(&key, new.clone(), cx)),
                )
            });
            let all: Vec<_> = segments_of.collect();
            return segments(name, theme).children(all).into_any_element();
        }
        let current = options.iter().find(|option| option.value == *value);
        let label = current.map_or_else(|| value_text(value), |option| option.label.clone());
        let is_empty = label.trim().is_empty();
        let label = if is_empty { "Choose…".into() } else { label };
        let options = options.to_vec();
        let current = value.clone();
        let select = div()
            .id(SharedString::from(format!("choice {name}")))
            .debug_selector(|| format!("select {name}"))
            .h(px(ROW))
            .min_w(px(150.))
            .max_w_full()
            .pl(px(12.))
            .pr(px(10.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(8.))
            .bg(theme.hover)
            .cursor_pointer()
            .hover(|select| select.bg(theme.track))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(is_empty, |label| label.text_color(theme.muted))
                    .child(SharedString::from(label)),
            )
            .child(Icon::CaretDown.draw(11., theme.muted))
            .on_click(
                cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    let editor = cx.entity();
                    let entries = options.iter().map(|option| {
                        let (editor, key) = (editor.clone(), key.clone());
                        let new = option.value.clone();
                        menu::Item::action(option.label.clone(), move |_, cx| {
                            editor.update(cx, |this, cx| this.set_once(&key, new.clone(), cx));
                        })
                        .checked(option.value == current)
                    });
                    let entries = entries.collect();
                    this.show_menu(entries, event.position(), window, cx);
                    if let Some(settings) = this.settings_to_hear(&key) {
                        let sounds = options.iter().map(|option| option.value.clone());
                        this.hear_rows(sounds.collect(), settings, cx);
                    }
                }),
            );
        keyboard(select, theme).into_any_element()
    }

    fn shortcut_box(
        &self,
        key: SettingKey,
        value: &Value,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_recording = self.fields.recording.as_ref() == Some(&key);
        let name = key.name();
        let keys = value.as_str().unwrap_or_default();
        let (text, color) = match (is_recording, keys) {
            (true, _) => ("Press the keys…".to_string(), theme.accent),
            (false, "") => ("Click to record".to_string(), theme.muted),
            (false, keys) => (shortcut_text(keys), theme.text),
        };
        let field = div()
            .id(SharedString::from(format!("shortcut {name}")))
            .debug_selector(|| format!("shortcut {name}"))
            .h(px(ROW))
            .min_w(px(170.))
            .px(px(10.))
            .flex()
            .items_center()
            .rounded(px(8.))
            .bg(theme.panel)
            .border_1()
            .border_color(if is_recording {
                theme.accent
            } else {
                theme.track
            })
            .font_family(MONO)
            .text_size(px(12.))
            .text_color(color)
            .cursor_pointer()
            .child(text)
            .on_click(cx.listener(move |this, _, _, cx| {
                let recording = &mut this.fields.recording;
                *recording = if is_recording {
                    None
                } else {
                    Some(key.clone())
                };
                cx.notify();
            }))
            .on_mouse_down_out(cx.listener(move |this, _, _, cx| {
                if is_recording {
                    this.fields.recording = None;
                    cx.notify();
                }
            }));
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(keyboard(field, theme))
            .into_any_element()
    }

    pub(super) fn text_box(
        &self,
        key: &Key,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let name = key.name();
        let field = self.fields.text.iter().find(|field| field.key == *key);
        let input = field.map(|field| field.input.clone());
        let focus = input.as_ref().map(|input| input.focus_handle(cx));
        let is_focused = focus.is_some_and(|focus| focus.is_focused(window));
        self.boxed(SharedString::from(name.clone()), is_focused, theme, cx)
            .debug_selector(|| format!("field {name}"))
            .min_w_0()
            .children(input)
    }

    /// With buttons for one step up and down.
    pub(super) fn number_box(
        &self,
        key: Key,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let step = |icon: Icon, by: f64| {
            let (name, key) = (key.name(), key.clone());
            div()
                .id(SharedString::from(format!("{name} {by}")))
                .debug_selector(|| format!("{name} {by}"))
                .size(px(22.))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .cursor_pointer()
                .hover(|button| button.bg(theme.hover))
                .child(icon.draw(11., theme.muted))
                .on_click(cx.listener(move |this, _, _, cx| this.step_number(&key, by, cx)))
        };
        let (less, more) = (step(Icon::Minus, -1.), step(Icon::Plus, 1.));
        self.text_box(&key, theme, window, cx)
            .w(px(112.))
            .flex_none()
            .pr(px(4.))
            .font_family(MONO)
            .text_size(px(12.))
            .child(less)
            .child(more)
    }

    fn color_box(
        &self,
        key: Key,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let color = match self.text_of(&key).as_str() {
            "accent" => Some(theme.accent),
            text => theme::color(text),
        };
        let name = key.name();
        let swatch = div()
            .id(SharedString::from(format!("swatch {name}")))
            .debug_selector(|| format!("swatch {name}"))
            .size(px(18.))
            .flex_none()
            .rounded(px(4.))
            .border_1()
            .border_color(theme.muted)
            .cursor_pointer()
            .map(|swatch| match color {
                Some(color) => swatch.bg(color),
                // Nothing chosen: a line through the empty square.
                None => swatch
                    .bg(theme.panel)
                    .child(crate::widgets::window_glyph("M0 12L12 0", theme.muted).size_full()),
            })
            .on_click(cx.listener({
                let key = key.clone();
                move |this, event: &gpui::ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.pick_color(key.clone(), event.position(), window, cx);
                }
            }));
        let field = self.fields.text.iter().find(|field| field.key == key);
        let input = field.map(|field| field.input.clone());
        let focus = input.as_ref().map(|input| input.focus_handle(cx));
        let is_focused = focus.is_some_and(|focus| focus.is_focused(window));
        self.boxed(SharedString::from(name.clone()), is_focused, theme, cx)
            .debug_selector(|| format!("field {name}"))
            .w(px(138.))
            .flex_none()
            .pl(px(7.))
            .font_family(MONO)
            .text_size(px(12.))
            .child(swatch)
            .children(input)
    }

    /// The frame of a text field.
    fn boxed(
        &self,
        id: SharedString,
        is_focused: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .h(px(ROW))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(8.))
            .bg(theme.panel)
            .border_1()
            .border_color(if is_focused {
                theme.accent
            } else {
                theme.track
            })
            .cursor_text()
            // Most of the window does not take the focus away.
            .when(is_focused, |field| {
                field.on_mouse_down_out(cx.listener(|this, _, window, cx| {
                    window.focus(&this.deck_focus, cx);
                    this.document.end_field();
                }))
            })
    }
}

/// Shows the name in the font itself. `choose` gets none for the usual one.
pub(super) fn font_button(
    id: &'static str,
    current: Option<String>,
    theme: Theme,
    cx: &mut Context<Editor>,
    choose: fn(&mut Editor, Option<String>, &mut Context<Editor>),
) -> Stateful<Div> {
    let name = current.clone().unwrap_or_else(|| "Automatic".into());
    drop_button(id, name, current, theme)
        .on_click(cx.listener(move |this, _, window, cx| this.pick_font(choose, window, cx)))
}

/// Shows what is chosen, and opens a list.
pub(super) fn drop_button(
    id: impl Into<SharedString>,
    text: impl Into<SharedString>,
    font: Option<String>,
    theme: Theme,
) -> Stateful<Div> {
    let (id, text): (SharedString, SharedString) = (id.into(), text.into());
    let button = div()
        .debug_selector(|| id.to_string())
        .id(id)
        .h(px(ROW))
        .min_w(px(138.))
        .max_w(px(240.))
        .pl(px(12.))
        .pr(px(10.))
        .flex()
        .items_center()
        .gap(px(10.))
        .rounded(px(8.))
        .bg(theme.hover)
        .cursor_pointer()
        .hover(|button| button.bg(theme.track))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .when_some(font, |text, font| text.font_family(font))
                .child(text),
        )
        .child(Icon::CaretDown.draw(11., theme.muted));
    keyboard(button, theme)
}

/// Opens in the browser.
pub(crate) fn web_link(
    id: impl Into<SharedString>,
    text: impl Into<SharedString>,
    address: String,
    theme: Theme,
) -> Stateful<Div> {
    let id = id.into();
    let link = div()
        .debug_selector(|| id.to_string())
        .id(id)
        .px(px(6.))
        .py(px(2.))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .rounded(px(5.))
        .bg(theme.panel)
        .text_size(px(12.))
        .text_color(theme.muted)
        .cursor_pointer()
        .hover(|link| link.text_color(theme.text))
        .child(text.into())
        .child(Icon::ArrowSquareOut.draw(13., theme.muted))
        .tooltip(tip(address.clone()))
        .on_click(move |_, _, cx| cx.open_url(&address));
    keyboard(link, theme)
}

/// Plugins name the address, so nothing else is opened.
pub(super) fn is_web(address: &str) -> bool {
    address.starts_with("https://") || address.starts_with("http://")
}

fn number_value(number: f64) -> Value {
    // Whole numbers without a fraction, since some plugins want exactly that.
    if number.fract() == 0. && number.abs() < 1e15 {
        json!(number as i64)
    } else {
        json!(number)
    }
}

/// A small button with only an icon.
pub(super) fn tool(id: impl Into<SharedString>, icon: Icon, theme: Theme) -> Stateful<Div> {
    let id = id.into();
    let button = div()
        .debug_selector(|| id.to_string())
        .id(id)
        .size(px(ROW))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .bg(theme.panel)
        .cursor_pointer()
        .hover(|button| button.bg(theme.hover))
        .child(icon.draw(15., theme.muted));
    keyboard(button, theme)
}

pub(super) fn row(
    label: impl Into<SharedString>,
    note: impl Into<SharedString>,
    theme: Theme,
) -> Div {
    let (label, note): (SharedString, SharedString) = (label.into(), note.into());
    let label = div()
        .id(label.clone())
        .w(px(LABEL))
        .flex_none()
        .text_color(theme.muted)
        .child(label);
    div()
        .min_h(px(ROW))
        .flex()
        .items_center()
        .gap(px(8.))
        .child(if note.is_empty() {
            label
        } else {
            label.tooltip(tip(note))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_shortcuts() {
        let keys = |text: &'static str| shortcut(&Keystroke::parse(text).unwrap());
        assert_eq!(keys("ctrl-shift-m").as_deref(), Some("ctrl+shift+m"));
        assert_eq!(keys("cmd-f5").as_deref(), Some("super+f5"));
        assert_eq!(shortcut_text("ctrl+shift+m"), "Ctrl+Shift+M");
    }

    #[test]
    fn reads_numbers_and_colors() {
        assert_eq!(number_text(0.1 + 0.2), "0.3");
        assert_eq!(number_text(20.), "20");
        assert_eq!(read_number("1,5"), Some(1.5));
        assert_eq!(read_number("inf"), None);
        assert_eq!(number_value(3.), json!(3));
        assert_eq!(read_color(" FFAA00"), Some(Some("#ffaa00".into())));
        assert_eq!(read_color("red"), None);
        assert_eq!(read_color(""), Some(None));
    }
}
