// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The settings of what is selected, below the deck. All of them change it at once.

use gpui::{AnyElement, Div, Keystroke, KeystrokeEvent, PathPromptOptions, Stateful, div};
use serde_json::{Value, json};
use usrdeck_core::action::{Choice, Field, FieldKind};

use super::*;
use crate::color_picker::Picked;
use crate::icon::Icon;
use crate::theme::{MONO, Theme};
use crate::widgets::{button, heading, keyboard, segment, segments, switch, tip};

const LABEL: f32 = 116.;
const ROW: f32 = 32.;
/// Look and settings are beside each other from this width on.
const TWO_COLUMNS: f32 = 620.;

/// What a text field changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Key {
    Title,
    Color,
    Background,
    X,
    Width,
    Setting(String),
}

impl Key {
    /// Also groups typing into one step for undo.
    fn name(&self) -> String {
        match self {
            Self::Title => "title".into(),
            Self::Color => "color".into(),
            Self::Background => "background".into(),
            Self::X => "x".into(),
            Self::Width => "width".into(),
            Self::Setting(key) => format!("setting {key}"),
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
    pub(super) recording: Option<String>,
    subscriptions: Vec<Subscription>,
}

/// None: not a color. An empty field leaves it to the action.
fn read_color(text: &str) -> Option<Option<String>> {
    let text = text.trim();
    if text.is_empty() {
        return Some(None);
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

fn value_of(item: &Item, field: &Field) -> Value {
    let value = item.settings.get(&field.key);
    value.unwrap_or(&field.default).clone()
}

fn value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.as_f64().map(number_text).unwrap_or_default(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn set_setting(item: &mut Item, key: &str, value: Value) {
    if !item.settings.is_object() {
        item.settings = json!({});
    }
    item.settings[key] = value;
}

impl Editor {
    fn items(&self) -> impl Iterator<Item = &Item> {
        self.selected.iter().filter_map(|spot| self.item(spot))
    }

    fn field_of(&self, key: &str) -> Option<&Field> {
        let info = self.info(&self.only_item()?.action)?;
        info.fields.iter().find(|field| field.key == key)
    }

    fn chosen_widget(&self) -> Option<&usrdeck_core::model::Widget> {
        let [Spot::Widget(id)] = self.selected.as_slice() else {
            return None;
        };
        let mut widgets = self.document.page()?.strip.iter();
        widgets.find(|widget| widget.item.id == *id)
    }

    /// What the document says for a field.
    fn text_of(&self, key: &Key) -> String {
        let look = |part: fn(&Look) -> &Option<String>| {
            let mut items = self.items();
            items
                .next()
                .and_then(|item| part(&item.look).clone())
                .unwrap_or_default()
        };
        match key {
            Key::Title => look(|look| &look.title),
            Key::Color => look(|look| &look.color),
            Key::Background => look(|look| &look.background),
            Key::X => self
                .chosen_widget()
                .map_or_else(String::new, |w| w.x.to_string()),
            Key::Width => {
                let widget = self.chosen_widget();
                widget.map_or_else(String::new, |widget| widget.width.to_string())
            }
            Key::Setting(key) => match (self.only_item(), self.field_of(key)) {
                (Some(item), Some(field)) => value_text(&value_of(item, field)),
                _ => String::new(),
            },
        }
    }

    fn means_the_same(&self, key: &Key, one: &str, other: &str) -> bool {
        let is_number = match key {
            Key::X | Key::Width => true,
            Key::Color | Key::Background => return read_color(one) == read_color(other),
            Key::Title => false,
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
        let mut keys = Vec::new();
        if self.items().next().is_some() {
            keys.extend([Key::Color, Key::Background]);
        }
        if let Some(item) = self.only_item() {
            keys.push(Key::Title);
            if self.chosen_widget().is_some() {
                keys.extend([Key::X, Key::Width]);
            }
            let fields = self.info(&item.action).map(|info| info.fields.as_slice());
            for field in fields.unwrap_or_default() {
                let has_text = !matches!(
                    field.kind,
                    FieldKind::Switch | FieldKind::Choice { .. } | FieldKind::Shortcut
                );
                if has_text {
                    keys.push(Key::Setting(field.key.clone()));
                }
            }
        }
        let ids: Vec<&str> = self.items().map(|item| item.id.as_str()).collect();
        let of = format!("{ids:?} {keys:?}");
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
            Key::Title => "From the action".into(),
            Key::Color | Key::Background => "Automatic".into(),
            Key::Setting(key) => match self.field_of(key).map(|field| &field.kind) {
                Some(FieldKind::Text { placeholder }) => placeholder.clone().into(),
                Some(FieldKind::Color) => "#rrggbb".into(),
                _ => "".into(),
            },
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
            Key::Color | Key::Background => {
                let Some(color) = read_color(text) else {
                    return false;
                };
                let is_color = *key == Key::Color;
                self.change_item(
                    &name,
                    |item| {
                        let part = if is_color {
                            &mut item.look.color
                        } else {
                            &mut item.look.background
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
                        Some(None) => field.default.clone(),
                        None => return false,
                    },
                    _ => Value::String(text.into()),
                };
                self.change_item(&name, |item| set_setting(item, setting, value.clone()), cx);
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
        let page = self.document.page();
        let fits = width >= strip::MIN_WIDTH
            && x.checked_add(width).is_some_and(|end| end <= strip.width)
            && page.is_some_and(|page| page.is_free(x, width, Some(&id)));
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
            let name = format!("setting {key}");
            self.document.end_field();
            self.change_item(&name, |item| set_setting(item, &key, json!(keys)), cx);
        }
    }

    // Popups

    pub(super) fn pick_icon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popups(window, cx);
        let current = self.items().next().and_then(|item| item.look.icon.clone());
        let picker = cx.new(|cx| IconPicker::new(current, window, cx));
        self.popup = vec![cx.subscribe_in(
            &picker,
            window,
            |this, _, event: &crate::icon_picker::Chosen, window, cx| {
                use crate::icon_picker::Chosen;
                if let Chosen::Icon(icon) = event {
                    this.document.end_field();
                    this.change_item("icon", |item| item.look.icon.clone_from(icon), cx);
                    this.document.end_field();
                }
                this.close_popups(window, cx);
            },
        )];
        self.icon_picker = Some(picker);
        cx.notify();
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
        let picker = cx.new(|cx| ColorPicker::new(current, at, window, cx));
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

    fn choose_path(&mut self, key: String, is_folder: bool, cx: &mut Context<Self>) {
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
        let count = self.items().count();
        if count == 0 {
            let text = match self.selected.as_slice() {
                [Spot::Key(_)] => "This key is empty.",
                [Spot::Dial(_)] => "This dial does nothing yet.",
                [Spot::Gap(_)] => "This part of the touch strip is empty.",
                _ => "These places are empty.",
            };
            let hint = "Drag an action here from the list, or press Enter to search for one.";
            return body
                .child(heading(text))
                .child(div().text_color(theme.muted).child(hint))
                .into_any_element();
        }
        let look = self.look_fields(count, theme, window, cx);
        let two = width >= TWO_COLUMNS;
        let Some(item) = self.only_item() else {
            return body
                .child(heading(format!("{count} selected")))
                .child(look.max_w(px(360.)))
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
        let title = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(heading(name.to_string()))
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
        let settings = self.own_fields(item, info, theme, window, cx);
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
        body.child(title).child(columns).into_any_element()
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
            .when(own_icon, |row| {
                row.child(
                    tool("reset icon", Icon::X, theme)
                        .tooltip(tip("Use the icon of the action"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.document.end_field();
                            this.change_item("icon", |item| item.look.icon = None, cx);
                        })),
                )
            });
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(title)
            .child(icon)
            .child(row("Color", "", theme).child(self.color_box(Key::Color, theme, window, cx)))
            .child(row("Background", "", theme).child(self.color_box(
                Key::Background,
                theme,
                window,
                cx,
            )))
            .children(self.place_fields(theme, window, cx))
    }

    /// Only widgets have these.
    fn place_fields(&self, theme: Theme, window: &Window, cx: &mut Context<Self>) -> Vec<Div> {
        let Some(widget) = self.chosen_widget() else {
            return Vec::new();
        };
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
        let place = row("Left edge", "", theme)
            .child(self.number_box(Key::X, theme, window, cx))
            .child(div().pl(px(8.)).text_color(theme.muted).child("Width"))
            .child(self.number_box(Key::Width, theme, window, cx));
        let mut rows = vec![place];
        if !dials.is_empty() {
            rows.push(row("Dials", "", theme).child(segments(theme).children(dials)));
        }
        rows
    }

    fn own_fields(
        &self,
        item: &Item,
        info: Option<&ActionInfo>,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let list = div().flex().flex_col().gap(px(8.));
        let Some(info) = info else { return list };
        let rows: Vec<_> = info
            .fields
            .iter()
            .map(|field| {
                let value = value_of(item, field);
                row(field.label.clone(), field.note.clone(), theme)
                    .child(self.control(field, value, theme, window, cx))
            })
            .collect();
        let page = info.settings_page.as_ref().map(|_| {
            let item = item.id.clone();
            let open = keyboard(button("Open settings…", theme), theme);
            row("More", "", theme).child(open.on_click(cx.listener(move |this, _, _, _| {
                this.save_now();
                this.link
                    .send(Call::OpenSettingsPage { item: item.clone() });
            })))
        });
        list.children(rows).children(page)
    }

    fn control(
        &self,
        field: &Field,
        value: Value,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = field.key.clone();
        let text_key = Key::Setting(key.clone());
        match &field.kind {
            FieldKind::Text { .. } => self
                .text_box(&text_key, theme, window, cx)
                .flex_1()
                .into_any_element(),
            FieldKind::Number { .. } => self
                .number_box(text_key, theme, window, cx)
                .into_any_element(),
            FieldKind::Switch => {
                let on = value.as_bool().unwrap_or_default();
                let id = format!("switch {key}");
                keyboard(switch(id, on, theme), theme)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.document.end_field();
                        let name = format!("setting {key}");
                        this.change_item(&name, |item| set_setting(item, &key, json!(!on)), cx);
                    }))
                    .into_any_element()
            }
            FieldKind::Choice { options } => self.choice(key, options, &value, theme, cx),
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
                        tool(format!("choose {key}"), Icon::FolderOpen, theme)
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
        }
    }

    fn choice(
        &self,
        key: String,
        options: &[Choice],
        value: &Value,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let letters: usize = options
            .iter()
            .map(|option| option.label.chars().count())
            .sum();
        let set = move |this: &mut Self, key: &str, value: &Value, cx: &mut Context<Self>| {
            this.document.end_field();
            let name = format!("setting {key}");
            this.change_item(&name, |item| set_setting(item, key, value.clone()), cx);
        };
        if options.len() <= 3 && letters <= 22 {
            let segments_of = options.iter().map(|option| {
                let (key, new) = (key.clone(), option.value.clone());
                segment(option.label.clone(), option.value == *value, theme)
                    .on_click(cx.listener(move |this, _, _, cx| set(this, &key, &new, cx)))
            });
            let all: Vec<_> = segments_of.collect();
            return segments(theme).children(all).into_any_element();
        }
        let current = options.iter().find(|option| option.value == *value);
        let label = current.map_or_else(|| value_text(value), |option| option.label.clone());
        let options = options.to_vec();
        let current = value.clone();
        let select = div()
            .id(SharedString::from(format!("choice {key}")))
            .debug_selector(|| format!("select {key}"))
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
                            editor.update(cx, |this, cx| set(this, &key, &new, cx));
                        })
                        .checked(option.value == current)
                    });
                    let entries = entries.collect();
                    this.show_menu(entries, event.position(), window, cx);
                }),
            );
        keyboard(select, theme).into_any_element()
    }

    fn shortcut_box(
        &self,
        key: String,
        value: &Value,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_recording = self.fields.recording.as_deref() == Some(&key);
        let keys = value.as_str().unwrap_or_default();
        let (text, color) = match (is_recording, keys) {
            (true, _) => ("Press the keys…".to_string(), theme.accent),
            (false, "") => ("Click to record".to_string(), theme.muted),
            (false, keys) => (shortcut_text(keys), theme.text),
        };
        let clear = (!keys.is_empty() && !is_recording).then(|| {
            let key = key.clone();
            tool(format!("clear {key}"), Icon::X, theme)
                .tooltip(tip("Remove the shortcut"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.document.end_field();
                    this.change_item("clear", |item| set_setting(item, &key, json!("")), cx);
                }))
        });
        let field = div()
            .id(SharedString::from(format!("shortcut {key}")))
            .debug_selector(|| format!("shortcut {key}"))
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
            .children(clear)
            .into_any_element()
    }

    fn text_box(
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
        boxed(SharedString::from(name.clone()), is_focused, theme)
            .debug_selector(|| format!("field {name}"))
            .min_w_0()
            .children(input)
    }

    /// With buttons for one step up and down.
    fn number_box(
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
        let color = theme::color(&self.text_of(&key));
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
        boxed(SharedString::from(name.clone()), is_focused, theme)
            .debug_selector(|| format!("field {name}"))
            .w(px(138.))
            .flex_none()
            .pl(px(7.))
            .font_family(MONO)
            .text_size(px(12.))
            .child(swatch)
            .children(input)
    }
}

fn number_value(number: f64) -> Value {
    // Whole numbers without a fraction, since some plugins want exactly that.
    if number.fract() == 0. && number.abs() < 1e15 {
        json!(number as i64)
    } else {
        json!(number)
    }
}

/// The frame of a text field.
fn boxed(id: SharedString, is_focused: bool, theme: Theme) -> Stateful<Div> {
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

fn row(label: impl Into<SharedString>, note: impl Into<SharedString>, theme: Theme) -> Div {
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
