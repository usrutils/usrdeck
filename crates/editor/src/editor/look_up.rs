// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Choices that a plugin searches for, such as the place of the weather. The box is the same in
//! the settings of an item, of a condition and of a plugin.

use std::cell::RefCell;

use gpui::{AnyElement, BoxShadow, KeyDownEvent, canvas, div};
use serde_json::Value;
use usrdeck_core::action::{Choice, Field, FieldKind, Found, Search};

use super::inspector::{ROW, SettingKey, is_web, set_setting, value_of, value_text};
use super::plugins::PLUGIN;
use super::*;
use crate::document::TEST;
use crate::finder::{About, Finder, Finding, Next};
use crate::icon::Icon;
use crate::pack::Drawn;
use crate::theme::Theme;
use crate::widgets::tip;

const MOST_KNOWN: usize = 20;

/// The action, the key of the field and the value.
type Name = (String, String, String);

struct Closed {
    focus: FocusHandle,
    place: Rc<Cell<Bounds<Pixels>>>,
}

#[derive(Default)]
pub(super) struct LookUps {
    /// The last number of a search.
    last: u64,
    /// How values are called. None: asked for.
    names: HashMap<Name, Option<Choice>>,
    /// Searches that only want names.
    asked: HashMap<u64, (String, String)>,
    /// By the name of the setting.
    boxes: RefCell<HashMap<String, Closed>>,
    open: Option<SettingKey>,
}

/// As plugins know it. Settings of plugins and conditions are items here.
fn known_id(action: &str) -> &str {
    let id = action.strip_prefix(PLUGIN);
    id.or_else(|| action.strip_prefix(TEST)).unwrap_or(action)
}

fn action_of(item: &Item) -> &str {
    known_id(&item.action)
}

fn provider_of(action: &str) -> &str {
    action.split('/').next().unwrap_or_default()
}

fn searches(info: &ActionInfo) -> impl Iterator<Item = (&Field, &Search, &[Choice])> {
    info.fields.iter().filter_map(|field| match &field.kind {
        FieldKind::Choice {
            search: Some(search),
            options,
        } => Some((field, search, options.as_slice())),
        _ => None,
    })
}

fn chosen(item: &Item, field: &Field) -> Option<Value> {
    Some(value_of(item, field)).filter(|value| !value_text(value).is_empty())
}

impl Editor {
    fn next_number(&mut self) -> u64 {
        // The numbers of an open box go on by themselves, far away from the next ones.
        self.look_ups.last += 1 << 20;
        self.look_ups.last
    }

    /// What people read for a value.
    pub(super) fn name_of_value(
        &self,
        action: &str,
        field: &Field,
        value: &Value,
    ) -> Option<Choice> {
        let FieldKind::Choice { options, .. } = &field.kind else {
            return None;
        };
        let name = (
            known_id(action).to_string(),
            field.key.clone(),
            value_text(value),
        );
        let own = self.look_ups.names.get(&name).cloned().flatten();
        own.or_else(|| {
            options
                .iter()
                .find(|option| option.value == *value)
                .cloned()
        })
    }

    /// Asks how the values in the visible settings are called. A place on a slide that is not
    /// shown now is not among the options.
    pub(super) fn ask_names(&mut self) {
        if self.connection != Connection::Online {
            return;
        }
        let is_plugins = self.settings_open == Some(settings_page::Category::Plugins);
        let plugins = self.plugin_items.iter().filter(|_| is_plugins);
        let own = self.only_item().into_iter().flat_map(Item::with_extras);
        let items = plugins.map(|(item, _)| item).chain(own);
        let mut wanted: Vec<(Name, Value)> = Vec::new();
        for item in items.chain(&self.test_items) {
            let Some(info) = self.info(&item.action) else {
                continue;
            };
            for (field, ..) in searches(info) {
                let Some(value) = chosen(item, field) else {
                    continue;
                };
                let action = action_of(item);
                let name = (action.to_string(), field.key.clone(), value_text(&value));
                if self.name_of_value(action, field, &value).is_none()
                    && !self.look_ups.names.contains_key(&name)
                {
                    wanted.push((name, value));
                }
            }
        }
        for (name, value) in wanted {
            let number = self.next_number();
            let (action, key) = (name.0.clone(), name.1.clone());
            self.look_ups.names.insert(name, None);
            self.look_ups
                .asked
                .insert(number, (action.clone(), key.clone()));
            let call = Call::LookUp {
                action,
                key,
                text: String::new(),
                known: vec![value],
            };
            self.link.look_up(number, call);
        }
    }

    /// What was asked on the old connection gets no answer.
    pub(super) fn look_ups_connected(&mut self, cx: &mut Context<Self>) {
        self.look_ups.asked.clear();
        self.look_ups.names.retain(|_, name| name.is_some());
        if let Some(finder) = &self.finder {
            finder.update(cx, |finder, cx| finder.ask_again(cx));
        }
    }

    pub(super) fn hear_found(
        &mut self,
        number: u64,
        result: Result<Found, String>,
        cx: &mut Context<Self>,
    ) {
        if let Some((action, key)) = self.look_ups.asked.remove(&number) {
            for option in result.into_iter().flat_map(|found| found.options) {
                let name = (action.clone(), key.clone(), value_text(&option.value));
                if let Some(own @ None) = self.look_ups.names.get_mut(&name) {
                    *own = Some(option);
                }
            }
            return;
        }
        let found = result.unwrap_or_else(|problem| Found {
            problem: Some(problem),
            ..Found::default()
        });
        if let Some(finder) = &self.finder {
            finder.update(cx, |finder, cx| finder.answer(number, found, cx));
        }
    }

    /// The values that this field has elsewhere, in all profiles.
    fn known_values(&self, key: &SettingKey) -> Vec<Value> {
        let Some(owner) = self.owner(key.extra.as_deref()) else {
            return Vec::new();
        };
        let provider = provider_of(action_of(owner));
        let profiles = self.document.profiles().iter();
        let pages = profiles.flat_map(|profile| profile.pages.iter().chain([&profile.pinned]));
        let items = pages.flat_map(Page::items).flat_map(Item::with_extras);
        let plugins = self.plugin_items.iter().map(|(item, _)| item);
        let mut known: Vec<Value> = Vec::new();
        for item in std::iter::once(owner).chain(plugins).chain(items) {
            if known.len() == MOST_KNOWN {
                break;
            }
            if provider_of(action_of(item)) != provider {
                continue;
            }
            let value = item.settings.get(&key.key);
            if let Some(value) = value.filter(|value| !value_text(value).is_empty())
                && !known.contains(value)
            {
                known.push(value.clone());
            }
        }
        known
    }

    /// What was typed before there was this box, as long as nothing is chosen.
    fn old_text(item: &Item, field: &Field, search: &Search) -> Option<String> {
        if chosen(item, field).is_some() {
            return None;
        }
        let text = item.settings.get(search.old_text.as_ref()?)?.as_str()?;
        Some(text.trim().to_string()).filter(|text| !text.is_empty())
    }

    /// `typed` is the first letter. None: the box was only opened.
    pub(super) fn open_finder(
        &mut self,
        key: &SettingKey,
        typed: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_popups(window, cx);
        let number = self.next_number();
        let (Some(item), Some(field)) = (self.owner(key.extra.as_deref()), self.field_of(key))
        else {
            return;
        };
        let FieldKind::Choice {
            options,
            search: Some(search),
        } = &field.kind
        else {
            return;
        };
        let value = chosen(item, field);
        let name = value.as_ref().map(|value| {
            let name = self.name_of_value(&item.action, field, value);
            name.map_or_else(|| value_text(value), |name| name.full_name())
        });
        let is_usual = |option: &&Choice| value_text(&option.value).is_empty();
        let help = field.help.clone().filter(|address| is_web(address));
        let help = help.map(|address| {
            let text = match &*search.help_label {
                "" => "Learn more",
                text => text,
            };
            (SharedString::from(text.to_string()), address)
        });
        let icon = self.search_icon(search);
        let about = About {
            icon,
            placeholder: name.unwrap_or_else(|| search.placeholder.clone()).into(),
            usual: options.iter().filter(is_usual).cloned().collect(),
            current: value_of(item, field),
            credit: field.note.clone().into(),
            help,
            place: self.closed(&key.name(), cx).1,
        };
        let old = Self::old_text(item, field, search);
        let is_old = typed.is_none();
        let text = typed.or(old).unwrap_or_default();
        let finder = cx.new(|cx| Finder::new(about, text, number, window, cx));
        if is_old {
            finder.update(cx, |finder, cx| finder.select_text(cx));
        }
        let own = key.clone();
        self.popup = vec![cx.subscribe_in(
            &finder,
            window,
            move |this, _, event: &Finding, window, cx| match event {
                Finding::Ask(number, text) => this.look_up(&own, *number, text, cx),
                Finding::Choose(option) => {
                    this.take_found(&own, option, cx);
                    this.close_finder(&own, Next::Box, window, cx);
                }
                Finding::Close(next) => this.close_finder(&own, *next, window, cx),
            },
        )];
        self.finder = Some(finder);
        self.look_ups.open = Some(key.clone());
        cx.notify();
    }

    fn close_finder(
        &mut self,
        key: &SettingKey,
        next: Next,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.drop_popups();
        let focus = self.closed(&key.name(), cx).0;
        if next != Next::Elsewhere {
            window.focus(&focus, cx);
        }
        match next {
            Next::After => window.focus_next(cx),
            Next::Before => window.focus_prev(cx),
            Next::Box | Next::Elsewhere => {}
        }
        cx.notify();
    }

    fn look_up(&mut self, key: &SettingKey, number: u64, text: &str, cx: &mut Context<Self>) {
        if self.connection != Connection::Online {
            let problem = "There is no connection to usrdeckd";
            return self.hear_found(number, Err(problem.into()), cx);
        }
        let Some(owner) = self.owner(key.extra.as_deref()) else {
            return;
        };
        let call = Call::LookUp {
            action: action_of(owner).to_string(),
            key: key.key.clone(),
            text: text.into(),
            known: match text {
                "" => self.known_values(key),
                _ => Vec::new(),
            },
        };
        self.link.look_up(number, call);
    }

    /// One step for undo, with the text from before.
    fn take_found(&mut self, key: &SettingKey, option: &Choice, cx: &mut Context<Self>) {
        let old = match self.field_of(key).map(|field| &field.kind) {
            Some(FieldKind::Choice {
                search: Some(search),
                ..
            }) => search.old_text.clone(),
            _ => return,
        };
        let Some(item) = self.owner(key.extra.as_deref()) else {
            return;
        };
        let id = item.id.clone();
        let name = (
            action_of(item).to_string(),
            key.key.clone(),
            value_text(&option.value),
        );
        if !name.2.is_empty() {
            self.look_ups.names.insert(name, Some(option.clone()));
        }
        self.document.end_field();
        let value = option.value.clone();
        if id.starts_with(PLUGIN) {
            return self.set_option(&id, &key.key, value, cx);
        }
        let change = |item: &mut Item| {
            set_setting(item, &key.key, value);
            if let Some(old) = old
                && let Some(settings) = item.settings.as_object_mut()
            {
                settings.remove(&old);
            }
        };
        self.change_owner("found", &id, change, cx);
        self.document.end_field();
    }

    #[cfg(test)]
    pub(super) fn is_box_focused(&self, name: &str, window: &Window) -> bool {
        let boxes = self.look_ups.boxes.borrow();
        boxes
            .get(name)
            .is_some_and(|own| own.focus.is_focused(window))
    }

    fn closed(&self, name: &str, cx: &gpui::App) -> (FocusHandle, Rc<Cell<Bounds<Pixels>>>) {
        let mut boxes = self.look_ups.boxes.borrow_mut();
        let own = boxes.entry(name.into()).or_insert_with(|| Closed {
            focus: cx.focus_handle().tab_index(0).tab_stop(true),
            place: Rc::default(),
        });
        (own.focus.clone(), own.place.clone())
    }

    fn search_icon(&self, search: &Search) -> Drawn {
        match search.icon.as_str() {
            "" => Rc::new(|size, color| Icon::MagnifyingGlass.draw(size, color).into_any_element()),
            icon => self.icons.get(icon),
        }
    }

    /// Before they are drawn for the first time.
    pub(super) fn want_search_icons(&mut self, cx: &mut Context<Self>) {
        let infos = self.actions.iter().chain(&self.condition_infos);
        let infos = infos.chain(self.plugin_items.iter().map(|(_, info)| info));
        let icons: Vec<String> = infos
            .flat_map(searches)
            .map(|(_, search, _)| search.icon.clone())
            .filter(|icon| !icon.is_empty())
            .collect();
        self.icons.want(icons.iter().map(String::as_str), cx);
    }

    /// The closed box.
    pub(super) fn search_box(
        &self,
        key: SettingKey,
        field: &Field,
        search: &Search,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = key.name();
        let Some(item) = self.owner(key.extra.as_deref()) else {
            return div().into_any_element();
        };
        let (focus, place) = self.closed(&name, cx);
        let value = value_of(item, field);
        let is_chosen = !value_text(&value).is_empty();
        let old = Self::old_text(item, field, search);
        let shown = self.name_of_value(&item.action, field, &value);
        // Muted: this is not what somebody chose here.
        let (label, note, is_muted) = match (shown, &old) {
            (_, Some(old)) => (old.clone(), "choose which one".into(), false),
            (Some(one), _) => (one.label, one.note, !is_chosen),
            (None, _) if is_chosen => (value_text(&value), String::new(), false),
            (None, _) => (search.placeholder.clone(), String::new(), true),
        };
        let whole = match &*note {
            "" => label.clone(),
            note => format!("{label}, {note}"),
        };
        let color = if is_muted { theme.muted } else { theme.text };
        let can_clear = is_chosen || old.is_some();
        let text = div()
            .id(SharedString::from(format!("chosen {name}")))
            .flex_1()
            .min_w_0()
            .flex()
            .gap(px(6.))
            .child(
                div()
                    .flex_shrink_0()
                    .max_w_full()
                    .truncate()
                    .text_color(color)
                    .child(SharedString::from(label)),
            )
            .when(!note.is_empty(), |text| {
                text.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(match old {
                            Some(_) => theme.danger,
                            None => theme.muted,
                        })
                        .child(SharedString::from(note)),
                )
            })
            .when(can_clear, |text| text.tooltip(tip(whole)));
        let empty = Choice {
            value: field.default.clone(),
            label: String::new(),
            note: String::new(),
        };
        let clear = can_clear.then(|| {
            let (key, empty) = (key.clone(), empty.clone());
            let focus = focus.clone();
            div()
                .id(SharedString::from(format!("clear {name}")))
                .debug_selector(|| format!("clear {name}"))
                .size(px(22.))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .border_1()
                .border_color(gpui::transparent_black())
                .tab_index(0)
                .focus_visible(|button| button.border_color(theme.text))
                .hover(|button| button.bg(theme.hover))
                .child(Icon::X.draw(11., theme.muted))
                .tooltip(tip("Clear"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    // The box around it would open.
                    cx.stop_propagation();
                    this.take_found(&key, &empty, cx);
                    window.focus(&focus, cx);
                }))
        });
        let measure = canvas(move |bounds, _, _| place.set(bounds), |_, _, _, _| {})
            .absolute()
            .top(px(-1.))
            .left(px(-1.))
            .right(px(-1.))
            .bottom(px(-1.));
        let ring = BoxShadow::new(px(0.), px(0.), theme.text.into()).spread_radius(px(2.));
        let typed = key.clone();
        div()
            .id(SharedString::from(format!("search {name}")))
            .debug_selector(|| format!("search {name}"))
            .relative()
            .track_focus(&focus)
            .focus_visible(|control| control.shadow(vec![ring]))
            .h(px(ROW))
            .flex_1()
            .min_w_0()
            .pl(px(10.))
            .pr(px(6.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(8.))
            .bg(theme.panel)
            .border_1()
            .border_color(theme.track)
            .cursor_pointer()
            .hover(|control| control.border_color(theme.muted))
            .child(measure)
            .child(self.search_icon(search)(14., theme.muted))
            .child(text)
            .children(clear)
            .child(
                div()
                    .pr(px(4.))
                    .flex_none()
                    .child(Icon::CaretDown.draw(11., theme.muted)),
            )
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                let keystroke = &event.keystroke;
                let held = keystroke.modifiers;
                // Some systems report AltGr like this. It makes letters.
                let is_alt_gr = held.control && held.alt && keystroke.key_char.is_some();
                if (held.control || held.alt) && !is_alt_gr || held.platform {
                    return;
                }
                let letter = keystroke.key_char.clone().filter(|text| {
                    let mut letters = text.chars();
                    letters.all(|letter| !letter.is_control() && !letter.is_whitespace())
                        && !text.is_empty()
                });
                match keystroke.key.as_str() {
                    "down" => this.open_finder(&typed, None, window, cx),
                    "delete" | "backspace" if can_clear => this.take_found(&typed, &empty, cx),
                    _ if letter.is_some() => this.open_finder(&typed, letter, window, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_finder(&key, None, window, cx);
            }))
            .into_any_element()
    }
}
