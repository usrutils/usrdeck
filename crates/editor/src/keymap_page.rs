// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The settings page for shortcuts.

use std::time::Duration;

use gpui::{
    AnyElement, AnyWindowHandle, Context, Div, Entity, EventEmitter, FocusHandle, Focusable,
    FontWeight, Keystroke, KeystrokeEvent, ScrollHandle, SharedString, Stateful, Subscription,
    Task, Window, div, prelude::*, px,
};

use crate::icon::Icon;
use crate::input::{Input, InputEvent};
use crate::keymap::{self, Keymap};
use crate::keys::{COMMANDS, Command, MOUSE};
use crate::theme::{MONO, Theme};
use crate::widgets::{heading, keyboard, mono, reset_slot, window_glyph};

/// How long to wait for another key, so `g g` can be recorded.
const SEQUENCE: Duration = Duration::from_millis(700);
/// Width of the command names. The keys of all rows start at the same place.
const NAMES: f32 = 270.;
/// Below this width of the window, the keys are under the names.
const NARROW: f32 = 860.;
const CONTEXT: &str = "Keymap";
const PLUS: &str = "M6 1.5V10.5M1.5 6H10.5";
const CROSS: &str = "M2 2L10 10M10 2L2 10";

/// The user changed the keymap. Saving it is up to the editor.
pub struct Changed(pub Keymap);

struct Recording {
    command: &'static Command,
    /// The key that is replaced. None: a new one is added.
    replaces: Option<usize>,
    pressed: Vec<Keystroke>,
    /// Ends the recording when no other key follows.
    wait: Option<Task<()>>,
    /// Other commands that have the pressed keys.
    taken_by: Vec<&'static Command>,
    problem: Option<&'static str>,
}

pub struct KeymapPage {
    keymap: Keymap,
    recording: Option<Recording>,
    search: Entity<Input>,
    query: String,
    /// "Find by keys" is on, with the keys pressed so far.
    find: Option<Vec<Keystroke>>,
    window: AnyWindowHandle,
    focus: FocusHandle,
    scroll: ScrollHandle,
    _subscriptions: [Subscription; 4],
}

impl EventEmitter<Changed> for KeymapPage {}

impl Focusable for KeymapPage {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl KeymapPage {
    pub fn new(keymap: Keymap, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        // Runs before any shortcut. It does nothing while the focus is outside this page.
        let this = cx.weak_entity();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            this.update(cx, |this, cx| this.key_pressed(event, window, cx))
                .ok();
        });
        let left = cx.on_focus_out(&focus, window, |this, _, _, cx| {
            this.recording = None;
            this.find = None;
            cx.notify();
        });
        let search = cx.new(|cx| Input::new("", "Search by command or key", cx).tab_stop());
        let typed = cx.observe(&search, |this, search, cx| {
            let query = search.read(cx).text().trim().to_lowercase();
            if query != this.query {
                this.query = query;
                this.scroll.scroll_to_item(0);
                cx.notify();
            }
        });
        let ended = cx.subscribe(&search, |_, search, event, cx| {
            if matches!(event, InputEvent::Cancel) {
                search.update(cx, |search, cx| search.set_text("", cx));
            }
        });
        Self {
            keymap,
            recording: None,
            search,
            query: String::new(),
            find: None,
            window: window.window_handle(),
            focus,
            scroll: ScrollHandle::new(),
            _subscriptions: [keys, left, typed, ended],
        }
    }

    fn change(&mut self, change: impl FnOnce(&mut Keymap), cx: &mut Context<Self>) {
        let old = self.keymap.clone();
        change(&mut self.keymap);
        self.recording = None;
        if self.keymap != old {
            cx.emit(Changed(self.keymap.clone()));
        }
        cx.notify();
    }

    fn remove_key(&mut self, command: &'static Command, ix: usize, cx: &mut Context<Self>) {
        let mut keys = keymap::keys_of(&self.keymap, command);
        if ix < keys.len() {
            keys.remove(ix);
        }
        self.change(|keymap| keymap::set_keys(keymap, command, keys), cx);
    }

    /// Something of everything, for pictures.
    #[cfg(all(test, target_os = "linux"))]
    pub fn shoot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = "find-action = [\"ctrl-f\", \"g f\"]\nredo = [\"entr\"]\nnew-page = []\nfly = [\"f1\"]\ncopy = [\"ctrl-t\"]\ncut = [\"ctrl-t\"]";
        self.keymap = toml_edit::de::from_str(text).unwrap();
        self.record(keymap::command("undo").unwrap(), Some(0), window, cx);
        self.record_key(Keystroke::parse("ctrl-d").unwrap(), cx);
        self.finish(false, cx);
    }

    // Recording

    fn record(
        &mut self,
        command: &'static Command,
        replaces: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        self.recording = Some(Recording {
            command,
            replaces,
            pressed: Vec::new(),
            wait: None,
            taken_by: Vec::new(),
            problem: None,
        });
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        self.recording = None;
        cx.notify();
    }

    fn key_pressed(&mut self, event: &KeystrokeEvent, window: &mut Window, cx: &mut Context<Self>) {
        // The context is only there while the page is drawn and has the focus.
        let here = event.context_stack.iter().any(|c| c.contains(CONTEXT));
        if window.window_handle() != self.window || !here {
            return;
        }
        let key = &event.keystroke;
        if self.recording.is_some() {
            cx.stop_propagation();
            if !key.is_modifier_key() {
                self.record_key(key.clone(), cx);
            }
        } else if self.find.is_some() {
            cx.stop_propagation();
            if !key.is_modifier_key() {
                self.find_key(key.clone(), cx);
            }
        }
    }

    fn record_key(&mut self, key: Keystroke, cx: &mut Context<Self>) {
        let Some(recording) = &mut self.recording else {
            return;
        };
        let bare = !key.modifiers.modified();
        if bare && key.key == "escape" {
            return self.cancel(cx);
        }
        if !recording.taken_by.is_empty() {
            if bare && key.key == "enter" {
                self.finish(true, cx);
            }
            return;
        }
        if bare
            && key.key == "backspace"
            && recording.pressed.is_empty()
            && let Some(ix) = recording.replaces
        {
            let command = recording.command;
            return self.remove_key(command, ix, cx);
        }
        if keymap::write(std::slice::from_ref(&key)).is_none() {
            recording.pressed.clear();
            recording.wait = None;
            recording.problem = Some("This key cannot be used. Press another one.");
            return cx.notify();
        }
        recording.problem = None;
        recording.pressed.push(key);
        recording.wait = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SEQUENCE).await;
            this.update(cx, |this, cx| this.finish(false, cx)).ok();
        }));
        cx.notify();
    }

    /// For the keys that have their own meaning while recording.
    fn use_key(&mut self, key: &'static str, cx: &mut Context<Self>) {
        if let (Some(recording), Ok(key)) = (&mut self.recording, Keystroke::parse(key)) {
            recording.pressed = vec![key];
            self.finish(false, cx);
        }
    }

    /// Stores the pressed keys. With `take` they are removed from other commands.
    fn finish(&mut self, take: bool, cx: &mut Context<Self>) {
        let Some(recording) = &mut self.recording else {
            return;
        };
        let Some(pressed) = keymap::write(&recording.pressed) else {
            return self.cancel(cx);
        };
        let command = recording.command;
        let others = keymap::others(&self.keymap, command, &pressed);
        if !others.is_empty() && !take {
            recording.wait = None;
            recording.taken_by = others;
            return cx.notify();
        }
        let mut keys = keymap::keys_of(&self.keymap, command);
        let old = recording.replaces.filter(|ix| *ix < keys.len());
        let has = keys.iter().position(|keys| keymap::same(keys, &pressed));
        match (old, has) {
            // It has the key already, so only the replaced one goes.
            (Some(old), Some(has)) if old != has => {
                keys.remove(old);
            }
            (_, Some(_)) => {}
            (Some(old), None) => keys[old] = pressed.clone(),
            (None, None) => keys.push(pressed.clone()),
        }
        self.change(
            |keymap| {
                for other in others {
                    let mut keys = keymap::keys_of(keymap, other);
                    keys.retain(|keys| !keymap::same(keys, &pressed));
                    keymap::set_keys(keymap, other, keys);
                }
                keymap::set_keys(keymap, command, keys);
            },
            cx,
        );
    }

    // Search

    fn find_key(&mut self, key: Keystroke, cx: &mut Context<Self>) {
        let Some(pressed) = &mut self.find else {
            return;
        };
        pressed.push(key);
        let known = COMMANDS.iter().any(|command| {
            let keys = keymap::keys_of(&self.keymap, command);
            keys.iter().any(|keys| keymap::starts_with(keys, pressed))
        });
        if !known {
            // Not the next key of a sequence, so a new search starts.
            pressed.drain(..pressed.len() - 1);
        }
        cx.notify();
    }

    fn toggle_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find = match self.find {
            Some(_) => None,
            None => Some(Vec::new()),
        };
        self.search.update(cx, |search, cx| search.set_text("", cx));
        self.recording = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn is_shown(&self, command: &Command) -> bool {
        // The row must not disappear while its keys are recorded.
        if self
            .recording
            .as_ref()
            .is_some_and(|recording| recording.command.id == command.id)
        {
            return true;
        }
        let keys = keymap::keys_of(&self.keymap, command);
        if let Some(pressed) = &self.find {
            return pressed.is_empty() || keys.iter().any(|k| keymap::starts_with(k, pressed));
        }
        command.name.to_lowercase().contains(&self.query)
            || keys.iter().any(|keys| keymap::is_found(keys, &self.query))
    }

    // View

    fn header(&self, theme: Theme, window: &Window, cx: &mut Context<Self>) -> Div {
        let changed = keymap::changes(&self.keymap);
        let reset = (changed > 0).then(|| {
            let count = match changed {
                1 => "1 change".to_string(),
                n => format!("{n} changes"),
            };
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(div().text_color(theme.muted).child(count))
                .child(text_button("Reset all", false, theme).on_click(cx.listener(
                    |this, _, _, cx| {
                        // What another version of usrdeck knows stays in the file.
                        this.change(
                            |keymap| keymap.retain(|id, _| keymap::command(id).is_none()),
                            cx,
                        );
                    },
                )))
        });
        let finding = self.find.is_some();
        let find = control("Find by keys", theme)
            .h(px(34.))
            .px(px(14.))
            .border_1()
            .map(|button| {
                if finding {
                    button
                        .bg(theme.selected)
                        .border_color(theme.accent)
                        .text_color(theme.text)
                } else {
                    button
                        .bg(theme.hover)
                        .border_color(theme.hover)
                        .hover(|button| button.bg(theme.track).border_color(theme.track))
                }
            })
            .child("Find by keys")
            .on_click(cx.listener(|this, _, window, cx| this.toggle_find(window, cx)));
        div()
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .h(px(28.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        mono("Shortcuts")
                            .text_size(px(18.))
                            .line_height(px(24.))
                            .font_weight(FontWeight::BOLD),
                    )
                    .children(reset),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(self.search_field(theme, window, cx))
                    .child(find),
            )
    }

    /// Shows the pressed keys while "Find by keys" is on.
    fn search_field(&self, theme: Theme, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let field = div()
            .id("search")
            .debug_selector(|| "search".into())
            .flex_1()
            .min_w_0()
            .h(px(34.))
            .px(px(12.))
            .flex()
            .items_center()
            .rounded(px(8.))
            .bg(theme.raised)
            .border_1()
            .border_color(theme.border);
        let hint = |text| div().truncate().text_color(theme.muted).child(text);
        if let Some(pressed) = &self.find {
            return field
                .border_color(theme.accent)
                .map(|field| match keymap::write(pressed) {
                    Some(keys) => field.child(mono(keymap::display(&keys)).truncate()),
                    None if pressed.is_empty() => {
                        field.child(hint("Press a shortcut to see what it does"))
                    }
                    None => field.child(hint("This key cannot be used")),
                });
        }
        let is_searching = self.search.focus_handle(cx).is_focused(window);
        field
            .gap(px(8.))
            .cursor_text()
            .when(is_searching, |field| field.border_color(theme.accent))
            .on_click(cx.listener(|this, _, window, cx| {
                this.recording = None;
                window.focus(&this.search.focus_handle(cx), cx);
                cx.notify();
            }))
            .child(Icon::MagnifyingGlass.draw(15., theme.muted))
            .child(self.search.clone())
            .when(!self.query.is_empty(), |field| {
                field.child(
                    control("clear search", theme)
                        .size(px(20.))
                        .justify_center()
                        .bg(theme.raised)
                        .hover(|button| button.bg(theme.track))
                        .child(window_glyph(CROSS, theme.muted).size(px(10.)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.search.update(cx, |search, cx| search.set_text("", cx));
                        })),
                )
            })
    }

    fn commands(&self, narrow: bool, theme: Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut groups: Vec<(&'static str, Vec<&'static Command>)> = Vec::new();
        for command in COMMANDS.iter().filter(|command| self.is_shown(command)) {
            match groups.last_mut() {
                Some((group, commands)) if *group == command.group => commands.push(command),
                _ => groups.push((command.group, vec![command])),
            }
        }
        let mouse = self.mouse(narrow, theme);
        if groups.is_empty() && mouse.is_none() {
            let text = match &self.find {
                Some(pressed) => match keymap::write(pressed) {
                    Some(keys) => format!("No command uses {}", keymap::display(&keys)),
                    None => "No command uses this key".into(),
                },
                None => format!(
                    "No command or key matches “{}”",
                    self.search.read(cx).text().trim()
                ),
            };
            let empty = div()
                .debug_selector(|| "nothing found".into())
                .py(px(48.))
                .flex()
                .justify_center()
                .text_color(theme.muted)
                .child(text);
            return vec![empty.into_any_element()];
        }
        groups
            .into_iter()
            .map(|(group, commands)| {
                let rows = commands.into_iter().enumerate().map(|(ix, command)| {
                    self.row(command, narrow, theme, cx)
                        .when(ix > 0, |row| row.border_t_1().border_color(theme.border))
                });
                div()
                    .flex()
                    .flex_none()
                    .flex_col()
                    .gap(px(10.))
                    .child(heading(group))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .rounded(px(12.))
                            .bg(theme.raised)
                            .children(rows),
                    )
                    .into_any_element()
            })
            .chain(mouse)
            .collect()
    }

    /// Fixed, so without buttons.
    fn mouse(&self, narrow: bool, theme: Theme) -> Option<AnyElement> {
        if self.find.is_some() {
            return None;
        }
        let is_shown = |text: &str| text.to_lowercase().contains(&self.query);
        let shown = MOUSE
            .iter()
            .filter(|(name, keys)| is_shown(name) || is_shown(keys));
        let rows = shown.enumerate().map(|(ix, (name, keys))| {
            let name = div().flex_none().child(*name);
            div()
                .min_h(px(44.))
                .px(px(20.))
                .py(px(8.))
                .flex()
                .items_center()
                .when(ix > 0, |row| row.border_t_1().border_color(theme.border))
                .child(if narrow {
                    name.flex_1()
                } else {
                    name.w(px(NAMES))
                })
                .child(mono(*keys).text_size(px(12.)).text_color(theme.muted))
        });
        let rows: Vec<_> = rows.collect();
        if rows.is_empty() {
            return None;
        }
        let rows = div()
            .flex()
            .flex_col()
            .rounded(px(12.))
            .bg(theme.raised)
            .children(rows);
        let mouse = div().flex().flex_none().flex_col().gap(px(10.));
        let mouse = mouse.child(heading("Mouse")).child(rows);
        Some(mouse.into_any_element())
    }

    fn row(
        &self,
        command: &'static Command,
        narrow: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = command.id;
        let changed = self.keymap.contains_key(id);
        let recording = self.recording.as_ref().filter(|r| r.command.id == id);
        let keys = keymap::keys_of(&self.keymap, command);
        let count = keys.len();
        let mut caps = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.));
        for (ix, keys) in keys.into_iter().enumerate() {
            caps = match recording {
                Some(recording) if recording.replaces == Some(ix) => {
                    caps.child(recording_cap(recording, theme))
                }
                _ => caps.child(self.cap(command, ix, keys, theme, cx)),
            };
        }
        caps = match recording {
            Some(recording) if recording.replaces.is_none_or(|ix| ix >= count) => {
                caps.child(recording_cap(recording, theme))
            }
            _ => caps.child(
                control(format!("add {id}"), theme)
                    .size(px(24.))
                    .justify_center()
                    .rounded(px(6.))
                    .bg(theme.raised)
                    .hover(|button| button.bg(theme.track))
                    .child(window_glyph(PLUS, theme.muted).size(px(10.)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.record(command, None, window, cx);
                    })),
            ),
        };
        let usual: Vec<_> = command.keys.iter().map(|k| keymap::display(k)).collect();
        let reset = reset_slot(
            format!("reset {id}"),
            changed.then(|| usual.join(" or ")),
            theme,
            cx.listener(move |this, _, _, cx| {
                this.change(
                    |keymap| {
                        keymap.remove(id);
                    },
                    cx,
                );
            }),
        )
        .mr(px(-6.));
        let name = div().flex_none().truncate().child(command.name);
        let line = div().min_h(px(44.)).py(px(8.)).flex().items_center();
        let line = if narrow {
            let names = div().flex_1().min_w_0().flex().flex_col().gap(px(6.));
            line.child(names.child(name).child(caps.flex_none()))
        } else {
            line.child(name.w(px(NAMES)).pr(px(12.))).child(caps)
        };
        let line = line.child(reset);
        div()
            .id(id)
            .debug_selector(|| format!("command {id}"))
            .relative()
            .flex()
            .flex_col()
            .px(px(20.))
            .when(changed, |row| {
                row.child(
                    div()
                        .debug_selector(|| format!("changed {id}"))
                        .absolute()
                        .left(px(8.))
                        .top(px(if narrow { 16. } else { 19. }))
                        .size(px(6.))
                        .bg(theme.accent),
                )
            })
            .child(line)
            .children(keymap::problem(&self.keymap, command).map(|problem| {
                div()
                    .debug_selector(|| format!("problem {id}"))
                    .pl(px(if narrow { 0. } else { NAMES }))
                    .pb(px(12.))
                    .text_size(px(12.))
                    .text_color(theme.danger)
                    .child(problem)
            }))
            .when_some(recording, |row, recording| {
                // A click beside the row ends the recording, one inside does not.
                row.on_click(|_, _, cx| cx.stop_propagation())
                    .child(self.recording_help(recording, narrow, theme, cx))
            })
    }

    fn cap(
        &self,
        command: &'static Command,
        ix: usize,
        keys: String,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = command.id;
        let group = SharedString::from(format!("{id} {ix}"));
        let others = keymap::others(&self.keymap, command, &keys);
        let note = (!others.is_empty()).then(|| format!("also {}", names(&others)));
        let border = if note.is_some() {
            theme.danger
        } else {
            theme.track
        };
        let cap = control(format!("key {id} {ix}"), theme)
            .h(px(26.))
            .min_w(px(28.))
            .px(px(8.))
            .justify_center()
            .rounded(px(6.))
            .bg(theme.panel)
            .border_1()
            .border_color(border)
            .font_family(MONO)
            .text_size(px(12.))
            .hover(|cap| cap.bg(theme.hover))
            .child(keymap::display(&keys))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.record(command, Some(ix), window, cx);
            }));
        // On the corner of the cap, so showing it moves nothing.
        let remove = div()
            .id(("remove", ix))
            .debug_selector(|| format!("remove {id} {ix}"))
            .absolute()
            .top(px(-6.))
            .right(px(-6.))
            .size(px(16.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(5.))
            .bg(theme.text)
            .cursor_pointer()
            .invisible()
            .group_hover(group.clone(), |button| button.visible())
            .child(window_glyph(CROSS, theme.panel).size(px(8.)))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.remove_key(command, ix, cx);
            }));
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .child(div().group(group).relative().child(cap).child(remove))
            .children(note.map(|note| {
                div()
                    .text_size(px(12.))
                    .text_color(theme.danger)
                    .child(note)
            }))
    }

    /// The line below a row while its keys are recorded.
    fn recording_help(
        &self,
        recording: &Recording,
        narrow: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let conflict = !recording.taken_by.is_empty();
        let replaces = recording.replaces.is_some();
        let text = if conflict {
            format!("Already used by {}", names(&recording.taken_by))
        } else if let Some(problem) = recording.problem {
            problem.into()
        } else if replaces {
            "Esc cancels, Backspace removes it".into()
        } else {
            "Esc cancels".into()
        };
        let special = |name: &'static str, key: &'static str, cx: &mut Context<Self>| {
            text_button(name, false, theme).on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.use_key(key, cx);
            }))
        };
        let buttons = if conflict {
            vec![
                text_button("Cancel", false, theme).on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.cancel(cx);
                })),
                text_button("Use here", true, theme).on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.finish(true, cx);
                })),
            ]
        } else {
            let mut buttons = vec![special("Use Esc", "escape", cx)];
            if replaces {
                buttons.push(special("Use Backspace", "backspace", cx));
            }
            buttons
        };
        let color = if conflict || recording.problem.is_some() {
            theme.danger
        } else {
            theme.muted
        };
        div()
            .debug_selector(|| if conflict { "conflict" } else { "recording" }.into())
            .pl(px(if narrow { 0. } else { NAMES }))
            .pb(px(12.))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(div().text_size(px(12.)).text_color(color).child(text))
            .child(div().flex().flex_none().gap(px(8.)).children(buttons))
    }
}

impl Render for KeymapPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window);
        let narrow = f32::from(window.viewport_size().width) < NARROW;
        let unknown = keymap::unknown(&self.keymap);
        // The header stays while the commands scroll.
        div()
            .id("keymap page")
            .track_focus(&self.focus)
            .key_context(CONTEXT)
            .size_full()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .on_click(cx.listener(|this, _, _, cx| {
                if this.recording.is_some() {
                    this.cancel(cx);
                }
            }))
            .child(
                div()
                    .flex_none()
                    .px(px(24.))
                    .pt(px(24.))
                    .pb(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .border_b_1()
                    .border_color(theme.border)
                    .child(self.header(theme, window, cx).max_w(px(760.))),
            )
            .child(
                div()
                    .id("commands")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .px(px(24.))
                    .py(px(20.))
                    .child(
                        div()
                            .max_w(px(760.))
                            .flex()
                            .flex_col()
                            .gap(px(24.))
                            .children(self.commands(narrow, theme, cx))
                            .when(!unknown.is_empty(), |page| {
                                page.child(
                                    div()
                                        .debug_selector(|| "unknown commands".into())
                                        .text_size(px(12.))
                                        .line_height(px(18.))
                                        .text_color(theme.muted)
                                        .child(format!(
                                            "editor.toml also has keys for {}. This version does not know them and leaves them there.",
                                            unknown.join(", ")
                                        )),
                                )
                            }),
                    ),
            )
    }
}

fn recording_cap(recording: &Recording, theme: Theme) -> Div {
    let done = !recording.taken_by.is_empty();
    let text = match keymap::write(&recording.pressed) {
        Some(keys) if done => keymap::display(&keys),
        Some(keys) => keymap::display(&keys) + " …",
        None => "Press keys…".into(),
    };
    let border = if done { theme.danger } else { theme.accent };
    mono(text)
        .debug_selector(|| "recording cap".into())
        .h(px(26.))
        .px(px(8.))
        .flex()
        .flex_none()
        .items_center()
        .rounded(px(6.))
        .bg(theme.selected)
        .border_1()
        .border_color(border)
        .text_size(px(12.))
}

/// The names of commands in a sentence.
fn names(commands: &[&'static Command]) -> String {
    let names: Vec<_> = commands.iter().map(|command| command.name).collect();
    names.join(" and ")
}

/// Something to click, also with Tab and Enter. Needs a background, the ring is drawn below it.
fn control(name: impl Into<SharedString>, theme: Theme) -> Stateful<Div> {
    let name = name.into();
    let control = div()
        .debug_selector(|| name.to_string())
        .id(name)
        .flex()
        .flex_none()
        .items_center()
        .rounded(px(6.))
        .cursor_pointer();
    keyboard(control, theme)
}

fn text_button(name: &'static str, primary: bool, theme: Theme) -> Stateful<Div> {
    let (fill, hover, text) = if primary {
        (theme.accent, theme.accent.alpha(0.85), theme.panel)
    } else {
        (theme.hover, theme.track, theme.text)
    };
    control(name, theme)
        .h(px(28.))
        .px(px(12.))
        .bg(fill)
        .text_color(text)
        .text_size(px(12.))
        .hover(|button| button.bg(hover))
        .child(name)
}

#[cfg(test)]
#[path = "keymap_page_tests.rs"]
mod tests;
