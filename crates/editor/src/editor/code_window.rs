// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The window for the code of an item. It stays open beside the main one, which owns the item:
//! this window only keeps what is typed until it is applied.

use std::collections::BTreeMap;

use gpui::{
    AnyElement, App, Div, FontWeight, MouseButton, Stateful, TitlebarOptions, WeakEntity,
    WindowBounds, WindowDecorations, WindowOptions, div, img, size,
};
use usrdeck_core::action::FieldKind;
use usrdeck_core::grant::{CodeState, Permission, SubjectKind};
use usrdeck_core::provider::{Level, Line};

use super::code::Console;
use super::inspector::tool;
use super::view::panel;
use super::*;
use crate::code::{CodeEvent, CodeField, Files, Language, MOST_BYTES};
use crate::frame::{frame, window_buttons};
use crate::icon::Icon;
use crate::system::{on_title_bar, title_bar};
use crate::theme::{MONO, SANS, Theme};
use crate::widgets::{
    action_button, button, keyboard, mono, segment, segments, setting_label, switch, tip,
};

/// Changes are applied after this long without another one.
const APPLY_AFTER: Duration = Duration::from_millis(600);
/// How often the files of another editor are looked at.
const LOOK_AGAIN: Duration = Duration::from_millis(500);
const HELP: &str = "https://deck.usrutils.org/customize/html-widgets/#custom";
const PERMISSIONS: &str = "Permissions";
const TITLE_BAR: f32 = 48.;
const CONSOLE: f32 = 150.;
/// A wider picture goes above the code.
const BESIDE: f32 = 240.;
const MARGIN: f32 = 8.;

struct Part {
    key: String,
    label: SharedString,
    /// As the console names it.
    file: &'static str,
    /// What the item has, as far as it is known here.
    seen: String,
    field: Entity<CodeField>,
}

/// The files of another editor.
struct Elsewhere {
    folder: PathBuf,
    /// Waits for changes, and gives the files back at the end.
    ends: async_channel::Sender<()>,
}

pub struct CodeWindow {
    editor: WeakEntity<Editor>,
    console: Entity<Console>,
    item: String,
    name: SharedString,
    /// The item was deleted. Undo can bring it back.
    is_gone: bool,
    /// Code of a condition or a routine, which has no picture.
    is_condition: bool,
    parts: Vec<Part>,
    /// The number of a part. The one behind the last is the page with the permissions.
    open: usize,
    applies: bool,
    applying: Option<Task<()>>,
    find: Option<Entity<Input>>,
    find_heard: Option<Subscription>,
    elsewhere: Option<Elsewhere>,
    problem: Option<SharedString>,
    /// The user is asked about it before it is switched on.
    asks: Option<Permission>,
    server: Entity<Input>,
    console_scroll: ScrollHandle,
    permissions_scroll: ScrollHandle,
    moving: bool,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

/// These need nothing else to be chosen.
const PLAIN: [Permission; 9] = [
    Permission::System,
    Permission::Player,
    Permission::Sound,
    Permission::Notify,
    Permission::Deck,
    Permission::Actions,
    Permission::Open,
    Permission::Profiles,
    Permission::Commands,
];

/// Data can leave the computer, or the whole account is given away.
fn needs_a_question(permission: &Permission) -> bool {
    permission.is_dangerous() || matches!(permission, Permission::Network(_))
}

/// Which file a line of the console is about, and what it says.
fn file_and_text(line: &Line) -> (&'static str, &str) {
    for file in ["index.html", "style.css"] {
        let text = line.text.strip_prefix(file);
        if let Some(text) = text.and_then(|text| text.strip_prefix(": ")) {
            return (file, text);
        }
    }
    ("script.js", &line.text)
}

impl CodeWindow {
    pub(super) fn options(cx: &App) -> WindowOptions {
        let bounds = Bounds::centered(None, size(px(980.), px(720.)), cx);
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(620.), px(440.))),
            titlebar: Some(TitlebarOptions {
                title: Some("Code".into()),
                appears_transparent: true,
                ..Default::default()
            }),
            window_decorations: Some(WindowDecorations::Client),
            app_id: Some("org.usrutils.usrdeck".into()),
            ..Default::default()
        }
    }

    pub(super) fn new(
        editor: Entity<Editor>,
        item: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let console = editor.update(cx, |editor, cx| editor.console(cx));
        let server = cx.new(|cx| Input::new("", "example.org", cx).tab_stop());
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            this.update(cx, |this, cx| this.finish(cx)).ok();
            true
        });
        let subscriptions = vec![
            cx.observe(&editor, |this, _, cx| this.look(cx)),
            cx.observe(&console, |this, _, cx| this.console_changed(cx)),
            cx.observe_window_appearance(window, |_, _, cx| cx.notify()),
            cx.subscribe(&server, |this, _, event, cx| {
                if *event == InputEvent::Submit {
                    this.add_server(cx);
                }
            }),
        ];
        let mut this = Self {
            editor: editor.downgrade(),
            console,
            item,
            name: SharedString::default(),
            is_gone: true,
            is_condition: false,
            parts: Vec::new(),
            open: 0,
            applies: true,
            applying: None,
            find: None,
            find_heard: None,
            elsewhere: None,
            problem: None,
            asks: None,
            server,
            console_scroll: ScrollHandle::new(),
            permissions_scroll: ScrollHandle::new(),
            moving: false,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        this.look(cx);
        for ix in 0..this.parts.len() {
            let field = this.parts[ix].field.clone();
            this._subscriptions.push(cx.subscribe_in(
                &field,
                window,
                |this, _, event, window, cx| match event {
                    CodeEvent::Changed => this.typed(cx),
                    CodeEvent::Leave if this.find.is_some() => this.end_find(window, cx),
                    // From here on Tab goes through the controls.
                    CodeEvent::Leave => window.focus(&this.focus, cx),
                },
            ));
        }
        this.open_part(0, window, cx);
        this
    }

    /// Before the main window goes away.
    pub(super) fn finish_all(editor: &WeakEntity<Editor>, cx: &mut App) {
        let windows = editor.read_with(cx, |editor, _| {
            let windows = editor.own_code.windows.values();
            windows.copied().collect::<Vec<_>>()
        });
        for window in windows.unwrap_or_default() {
            window.update(cx, |this, _, cx| this.finish(cx)).ok();
        }
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        self.end_elsewhere(cx);
        self.apply(cx);
    }

    // The item

    /// Takes over what changed in the main window, for example with undo.
    fn look(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.upgrade() else {
            return;
        };
        let known = editor.read_with(cx, |editor, _| {
            let item = editor.document.item(&self.item)?;
            let info = editor.info(&item.action);
            let fields = info.map_or(&[][..], |info| &info.fields);
            let code: Vec<_> = fields
                .iter()
                .filter_map(|field| {
                    let FieldKind::Code { language } = &field.kind else {
                        return None;
                    };
                    let own = item.settings.get(&field.key);
                    let own = own.and_then(|own| own.as_str()).map(str::to_string);
                    let default = field.default.as_str().unwrap_or_default().to_string();
                    Some((
                        field.key.clone(),
                        field.label.clone(),
                        language.clone(),
                        own.unwrap_or(default),
                    ))
                })
                .collect();
            let is_condition = item.action.starts_with(crate::document::TEST)
                || item.action == crate::document::SCRIPT;
            Some((editor.name_of(&item), code, is_condition))
        });
        self.is_gone = known.is_none();
        if let Some((name, code, is_condition)) = known {
            self.is_condition = is_condition;
            self.name = name.into();
            for (key, label, language, text) in code {
                if let Some(part) = self.parts.iter_mut().find(|part| part.key == key) {
                    if part.seen != text {
                        part.seen.clone_from(&text);
                        part.field.update(cx, |field, cx| field.set_text(&text, cx));
                    }
                    continue;
                }
                let (language, file) = match language.as_str() {
                    "css" => (Language::Css, "style.css"),
                    "js" => (Language::Js, "script.js"),
                    _ => (Language::Html, "index.html"),
                };
                self.parts.push(Part {
                    key,
                    label: label.into(),
                    file,
                    field: cx.new(|cx| CodeField::new(&text, language, cx)),
                    seen: text,
                });
            }
        }
        cx.notify();
    }

    fn is_changed(&self, cx: &App) -> bool {
        let mut parts = self.parts.iter();
        parts.any(|part| part.field.read(cx).text() != part.seen)
    }

    fn typed(&mut self, cx: &mut Context<Self>) {
        self.applying = self.applies.then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(APPLY_AFTER).await;
                this.update(cx, |this, cx| this.apply(cx)).ok();
            })
        });
        cx.notify();
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        self.applying = None;
        let fields = self.parts.iter().map(|part| part.field.read(cx).text());
        if fields.map(str::len).sum::<usize>() > MOST_BYTES {
            let text = "This is not saved: the texts together can have 512 KiB";
            self.problem = Some(text.into());
            return cx.notify();
        }
        self.problem = None;
        let mut texts = Vec::new();
        for part in &mut self.parts {
            let text = part.field.read(cx).text();
            if text != part.seen {
                part.seen = text.into();
                texts.push((part.key.clone(), part.seen.clone()));
            }
        }
        if !texts.is_empty() && !self.is_gone {
            let item = self.item.clone();
            self.editor
                .update(cx, |editor, cx| editor.set_code(&item, &texts, cx))
                .ok();
        }
        cx.notify();
    }

    fn save(&mut self, _: &SaveCode, _: &mut Window, cx: &mut Context<Self>) {
        self.apply(cx);
        self.editor
            .update(cx, |editor, cx| editor.save_now(cx))
            .ok();
    }

    // Tabs

    fn open_part(&mut self, open: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.open = open.min(self.parts.len());
        self.asks = None;
        match self.parts.get(self.open) {
            Some(part) => window.focus(&part.field.focus_handle(cx), cx),
            None => {
                self.find = None;
                window.focus(&self.focus, cx);
            }
        }
        self.search(cx);
        cx.notify();
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn shoot(&mut self, part: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.open_part(part, window, cx);
        if part == 2 {
            self.start_find(&FindAction, window, cx);
            let find = self.find.clone();
            find.unwrap()
                .update(cx, |find, cx| find.set_text("count", cx));
        }
    }

    fn step(&mut self, by: usize, window: &mut Window, cx: &mut Context<Self>) {
        let open = (self.open + by) % (self.parts.len() + 1);
        self.open_part(open, window, cx);
    }

    // Finding

    fn start_find(&mut self, _: &FindAction, window: &mut Window, cx: &mut Context<Self>) {
        let Some(part) = self.parts.get(self.open) else {
            return;
        };
        let chosen = part.field.read(cx).selected_text();
        let chosen = Some(chosen).filter(|text| !text.is_empty() && !text.contains('\n'));
        let chosen = chosen.map(str::to_string);
        let input = match &self.find {
            Some(input) => {
                if let Some(chosen) = chosen {
                    input.update(cx, |input, cx| input.set_text(chosen, cx));
                }
                input.clone()
            }
            None => {
                let input =
                    cx.new(|cx| Input::new(chosen.unwrap_or_default(), "Find", cx).tab_stop());
                self.find_heard = Some(cx.subscribe_in(
                    &input,
                    window,
                    |this, _, event, window, cx| match event {
                        InputEvent::Submit | InputEvent::Down => this.find_next(true, cx),
                        InputEvent::Up => this.find_next(false, cx),
                        InputEvent::Cancel => this.end_find(window, cx),
                        InputEvent::Leave => {}
                    },
                ));
                self._subscriptions
                    .push(cx.observe(&input, |this, _, cx| this.search(cx)));
                self.find = Some(input.clone());
                input
            }
        };
        input.update(cx, |input, cx| input.select_all_text(cx));
        window.focus(&input.focus_handle(cx), cx);
        self.search(cx);
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let query = self
            .find
            .as_ref()
            .map(|find| find.read(cx).text().to_string());
        let query = query.unwrap_or_default();
        for (ix, part) in self.parts.iter().enumerate() {
            let query = if ix == self.open { &*query } else { "" };
            part.field.update(cx, |field, cx| field.find(query, cx));
        }
        cx.notify();
    }

    fn find_next(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Some(part) = self.parts.get(self.open) {
            part.field
                .update(cx, |field, cx| field.find_next(forward, cx));
        }
        cx.notify();
    }

    fn end_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find = None;
        self.find_heard = None;
        self.search(cx);
        if let Some(part) = self.parts.get(self.open) {
            window.focus(&part.field.focus_handle(cx), cx);
        }
    }

    // Console

    /// The lines with errors get a color in the code.
    fn console_changed(&mut self, cx: &mut Context<Self>) {
        for part in &self.parts {
            let mut marks = BTreeMap::new();
            for line in self.console.read(cx).of(&self.item) {
                let (file, text) = file_and_text(line);
                if line.level == Level::Error
                    && file == part.file
                    && let Some(number) = line.line.and_then(|line| line.checked_sub(1))
                {
                    marks.insert(number as usize, SharedString::from(text.to_string()));
                }
            }
            part.field
                .update(cx, |field, cx| field.set_marks(marks, cx));
        }
        self.console_scroll.scroll_to_bottom();
        cx.notify();
    }

    fn go_to(&mut self, line: &Line, window: &mut Window, cx: &mut Context<Self>) {
        let (file, _) = file_and_text(line);
        let Some(number) = line.line else { return };
        let Some(ix) = self.parts.iter().position(|part| part.file == file) else {
            return;
        };
        self.open_part(ix, window, cx);
        let column = line.column.unwrap_or(1) as usize;
        self.parts[ix]
            .field
            .update(cx, |field, cx| field.go_to(number as usize, column, cx));
    }

    // Another editor

    fn start_elsewhere(&mut self, cx: &mut Context<Self>) {
        // The id of the item may come from an import, so it is no good name for a folder.
        let folder = usrdeck_core::paths::state()
            .join("code")
            .join(spot::new_id());
        self.start_elsewhere_in(folder, cx);
    }

    fn start_elsewhere_in(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        self.apply(cx);
        let parts = self.parts.iter();
        let texts: Vec<_> = parts
            .map(|part| (part.file.into(), part.field.read(cx).text().into()))
            .collect();
        let (ends, ended) = async_channel::bounded(1);
        self.elsewhere = Some(Elsewhere {
            folder: folder.clone(),
            ends,
        });
        self.problem = None;
        for part in &self.parts {
            part.field
                .update(cx, |field, cx| field.set_read_only(true, cx));
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            let executor = cx.background_executor().clone();
            let written = executor.spawn({
                let folder = folder.clone();
                async move { Files::write(folder, texts) }
            });
            let mut files = match written.await {
                Ok(files) => files,
                Err(error) => {
                    let text = format!("Cannot write to {}: {error}", folder.display());
                    this.update(cx, |this, cx| {
                        this.end_elsewhere(cx);
                        this.problem = Some(text.into());
                    })
                    .ok();
                    return;
                }
            };
            cx.update(|cx| cx.open_with_system(&folder));
            loop {
                executor.timer(LOOK_AGAIN).await;
                // Reads once more after the end, so the last change is not lost.
                let is_over = ended.is_closed() || !ended.is_empty();
                let (new, same) = executor.spawn(async move { (files.read(), files) }).await;
                files = same;
                let is_heard = this.update(cx, |this, cx| this.take_over(new, cx)).is_ok();
                if is_over || !is_heard {
                    break;
                }
            }
            executor.spawn(async move { files.remove() }).await;
        })
        .detach();
    }

    fn take_over(&mut self, new: Result<Vec<(String, String)>, String>, cx: &mut Context<Self>) {
        match new {
            Ok(texts) if texts.is_empty() => return,
            Ok(texts) => {
                for (file, text) in texts {
                    if let Some(part) = self.parts.iter().find(|part| part.file == file) {
                        part.field.update(cx, |field, cx| field.set_text(&text, cx));
                    }
                }
                self.apply(cx);
            }
            Err(problem) => self.problem = Some(problem.into()),
        }
        cx.notify();
    }

    fn end_elsewhere(&mut self, cx: &mut Context<Self>) {
        let Some(elsewhere) = self.elsewhere.take() else {
            return;
        };
        elsewhere.ends.try_send(()).ok();
        for part in &self.parts {
            part.field
                .update(cx, |field, cx| field.set_read_only(false, cx));
        }
        cx.notify();
    }

    // Permissions

    fn state(&self, cx: &App) -> Option<CodeState> {
        let editor = self.editor.upgrade()?;
        let editor = editor.read(cx);
        let state = editor.code_state(editor.kind_of(&self.item), &self.item);
        state.cloned()
    }

    fn permit(&mut self, permission: &Permission, on: bool, cx: &mut Context<Self>) {
        if on && needs_a_question(permission) && self.asks.as_ref() != Some(permission) {
            self.asks = Some(permission.clone());
            return cx.notify();
        }
        self.asks = None;
        // The daemon has to know the newest code first, or the answer is about an old one.
        self.apply(cx);
        let item = self.item.clone();
        self.editor
            .update(cx, |editor, cx| {
                editor.set_permission(&item, permission, on, cx);
            })
            .ok();
        cx.notify();
    }

    fn add_server(&mut self, cx: &mut Context<Self>) {
        let text = self.server.read(cx).text().trim().to_string();
        // People paste whole addresses.
        let server = text.split_once("://").map_or(&*text, |(_, rest)| rest);
        let server = server.split('/').next().unwrap_or_default();
        match format!("network:{}", server.to_lowercase()).parse() {
            Ok(permission) => {
                self.server.update(cx, |input, cx| input.set_text("", cx));
                self.asks = Some(permission);
            }
            Err(_) => self
                .server
                .update(cx, |input, cx| input.set_error(true, cx)),
        }
        cx.notify();
    }
}

// Drawing

impl Focusable for CodeWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for CodeWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window);
        window.set_window_title(&format!("{} - Code", self.name));
        let picture = self.picture(cx);
        let is_beside = picture.as_ref().is_none_or(|(_, width)| *width <= BESIDE);
        let picture = self.picture_box(picture, is_beside, theme, window);
        let (above, beside) = if is_beside {
            (None, Some(picture))
        } else {
            (Some(picture), None)
        };
        let page = match self.parts.get(self.open) {
            Some(part) => panel(theme)
                .children(self.find_bar(part, theme, cx))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .py(px(8.))
                        .child(part.field.clone()),
                )
                .into_any_element(),
            None => self.permissions(theme, window, cx),
        };
        let body = div()
            .flex_1()
            .min_h_0()
            .px(px(MARGIN))
            .flex()
            .gap(px(MARGIN))
            .child(page)
            .children(beside);
        let content = div()
            .key_context("CodeWindow")
            .track_focus(&self.focus)
            .relative()
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::start_find))
            .on_action(cx.listener(|this, _: &NextPage, window, cx| this.step(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousPage, window, cx| {
                this.step(this.parts.len(), window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseWindow, window, cx| {
                this.finish(cx);
                window.remove_window();
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, _| {
                if std::mem::take(&mut this.moving) && event.dragging() {
                    window.start_window_move();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.moving = false),
            )
            .size_full()
            .flex()
            .flex_col()
            .rounded(crate::frame::rounding(window))
            .bg(theme.frame)
            .text_color(theme.text)
            .font_family(SANS)
            .text_size(px(13.))
            .child(self.title_bar(theme, window, cx))
            .children(self.question(theme, cx))
            .children(self.elsewhere_bar(theme, cx))
            .children(above)
            .child(body)
            .child(self.console_box(theme, cx));
        frame(content, theme, window)
    }
}

/// A line of text with buttons, below the title bar.
fn bar(theme: Theme) -> Div {
    div()
        .flex_none()
        .mx(px(MARGIN))
        .mb(px(MARGIN))
        .px(px(16.))
        .py(px(10.))
        .rounded(px(12.))
        .bg(theme.raised)
}

impl CodeWindow {
    fn title_bar(&self, theme: Theme, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut names: Vec<SharedString> =
            self.parts.iter().map(|part| part.label.clone()).collect();
        names.push(PERMISSIONS.into());
        let tabs = names.into_iter().enumerate().map(|(ix, name)| {
            segment(name, ix == self.open, theme)
                .on_click(cx.listener(move |this, _, window, cx| this.open_part(ix, window, cx)))
        });
        let tabs = on_title_bar(segments("code parts", theme).children(tabs));
        let is_code = self.open < self.parts.len();
        let bar_tool = |id: &'static str, icon: Icon, text: &str| {
            on_title_bar(
                div()
                    .id(id)
                    .debug_selector(|| id.into())
                    .size(px(32.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .bg(theme.frame)
                    .cursor_pointer()
                    .hover(|button| button.bg(theme.hover))
                    .child(icon.draw(17., theme.text)),
            )
            .map(|button| keyboard(button, theme))
            .tooltip(tip(text))
        };
        div()
            .id("code title bar")
            .h(px(TITLE_BAR))
            .flex_none()
            .pl(px(16.))
            .pr(px(10.))
            .flex()
            .items_center()
            .gap(px(2.))
            .map(|bar| title_bar(bar, cx.listener(|this, _, _, _| this.moving = true)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(MONO)
                    .font_weight(FontWeight::BOLD)
                    .child(self.name.clone()),
            )
            .child(tabs.mx(px(10.)))
            .when(is_code, |bar| {
                bar.child(
                    bar_tool(
                        "find",
                        Icon::MagnifyingGlass,
                        &with_key("Find", "code-find"),
                    )
                    .on_click(
                        cx.listener(|this, _, window, cx| this.start_find(&FindAction, window, cx)),
                    ),
                )
            })
            .when(self.elsewhere.is_none() && !self.is_gone, |bar| {
                bar.child(
                    bar_tool("elsewhere", Icon::FolderOpen, "Open in another editor")
                        .on_click(cx.listener(|this, _, _, cx| this.start_elsewhere(cx))),
                )
            })
            .child(
                bar_tool("code help", Icon::Info, "How widgets work, in the browser")
                    .on_click(|_, _, cx| cx.open_url(HELP)),
            )
            .children(window_buttons(theme, window).map(|buttons| div().ml(px(8.)).child(buttons)))
    }

    /// Whatever has to be known before anything else.
    fn question(&self, theme: Theme, cx: &mut Context<Self>) -> Option<Div> {
        if self.is_gone {
            let text = "This item is deleted. Undo in the main window brings it back.";
            return Some(bar(theme).child(text));
        }
        let state = self.state(cx).filter(|state| state.granted.is_none())?;
        let text = if state.kind == SubjectKind::Routine {
            "The script does not run until you allow it."
        } else {
            "This widget brings its own code. Look at it before it runs."
        };
        let name = match state.kind {
            SubjectKind::Routine => "Allow",
            _ => "Run it",
        };
        let run =
            action_button(name, true, true, theme).on_click(cx.listener(move |this, _, _, cx| {
                let grant = Call::Grant {
                    kind: state.kind,
                    subject: state.subject.clone(),
                    // Only what is shown here. What it asks for is on the page of permissions.
                    hash: state.hash.clone(),
                    permissions: Vec::new(),
                };
                this.editor
                    .update(cx, |editor, _| editor.link.send(grant))
                    .ok();
            }));
        Some(
            bar(theme)
                .flex()
                .items_center()
                .gap(px(16.))
                .child(div().flex_1().min_w_0().child(text))
                .child(run),
        )
    }

    fn elsewhere_bar(&self, theme: Theme, cx: &mut Context<Self>) -> Option<Div> {
        let elsewhere = self.elsewhere.as_ref()?;
        let folder = elsewhere.folder.clone();
        let open = keyboard(button("Open the folder", theme), theme)
            .on_click(move |_, _, cx| cx.open_with_system(&folder));
        let stop = keyboard(button("Edit here again", theme), theme).on_click(cx.listener(
            |this, _, window, cx| {
                this.end_elsewhere(cx);
                this.open_part(this.open, window, cx);
            },
        ));
        let path = elsewhere.folder.display().to_string();
        Some(
            bar(theme)
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child("The code is in a folder now. Whatever you save there comes here.")
                        .child(
                            mono(path)
                                .truncate()
                                .text_size(px(12.))
                                .text_color(theme.muted),
                        ),
                )
                .child(open)
                .child(stop),
        )
    }

    fn picture(&self, cx: &App) -> Option<(Arc<RenderImage>, f32)> {
        let editor = self.editor.upgrade()?;
        let picture = editor.read(cx).pictures.get(&self.item)?;
        Some((Arc::clone(&picture.image), picture.pixels.width() as f32))
    }

    /// In the size of the deck. A widget that is wider than the window is shown smaller.
    fn picture_box(
        &self,
        picture: Option<(Arc<RenderImage>, f32)>,
        is_beside: bool,
        theme: Theme,
        window: &Window,
    ) -> Div {
        let room = f32::from(window.viewport_size().width) - 80.;
        let inside = match picture {
            Some((image, width)) => {
                let size = image.size(0);
                let height = size.height.0 as f32;
                let part = (room / width).min(1.);
                img(image)
                    .w(px(width * part))
                    .h(px(height * part))
                    .rounded(px(if height == width { 12. } else { 4. }))
                    .into_any_element()
            }
            // A condition has none.
            None if self.is_condition => div().into_any_element(),
            None => div()
                .w(px(130.))
                .text_size(px(12.))
                .text_color(theme.muted)
                .child("Its picture comes when the deck shows it.")
                .into_any_element(),
        };
        div()
            .flex_none()
            .flex()
            .justify_center()
            .when(is_beside, |side| side.px(px(16.)).pt(px(16.)))
            .when(!is_beside, |top| top.pb(px(16.)).pt(px(4.)))
            .child(inside)
    }

    fn find_bar(&self, part: &Part, theme: Theme, cx: &mut Context<Self>) -> Option<Div> {
        let input = self.find.as_ref()?;
        let (chosen, all) = part.field.read(cx).found();
        let count = match (chosen, all) {
            _ if input.read(cx).text().is_empty() => String::new(),
            (_, 0) => "Not found".into(),
            (Some(chosen), all) => format!("{} of {all}", chosen + 1),
            (None, all) => all.to_string(),
        };
        let field = div()
            .flex_1()
            .min_w_0()
            .h(px(32.))
            .px(px(10.))
            .flex()
            .items_center()
            .rounded(px(8.))
            .bg(theme.raised)
            .border_1()
            .border_color(theme.border)
            .font_family(MONO)
            .child(input.clone());
        let next = |id: &'static str, icon, text, forward| {
            tool(id, icon, theme)
                .tooltip(tip(text))
                .on_click(cx.listener(move |this, _, _, cx| this.find_next(forward, cx)))
        };
        let (before, after) = (
            next("find previous", Icon::ArrowUp, "Previous, Up", false),
            next("find next", Icon::ArrowDown, "Next, Enter", true),
        );
        let close = tool("find close", Icon::X, theme)
            .tooltip(tip("Close, Escape"))
            .on_click(cx.listener(|this, _, window, cx| this.end_find(window, cx)));
        Some(
            div()
                .flex_none()
                .p(px(8.))
                .flex()
                .items_center()
                .gap(px(4.))
                .border_b_1()
                .border_color(theme.border)
                .child(field)
                .child(
                    div()
                        .w(px(92.))
                        .flex_none()
                        .text_center()
                        .text_color(theme.muted)
                        .child(count),
                )
                .child(before)
                .child(after)
                .child(close),
        )
    }

    fn console_box(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
        let lines: Vec<Line> = self.console.read(cx).of(&self.item).cloned().collect();
        let is_empty = lines.is_empty();
        let lines = lines.into_iter().enumerate().map(|(ix, line)| {
            let (file, text) = file_and_text(&line);
            let color = match line.level {
                Level::Error => theme.danger,
                Level::Warning => theme.text,
                Level::Log => theme.muted,
            };
            let place = line.line.map(|number| format!("{file}:{number}"));
            let row = div()
                .id(ix)
                .debug_selector(|| format!("console {ix}"))
                .px(px(16.))
                .py(px(2.))
                .flex()
                .gap(px(16.))
                .text_color(color)
                .child(div().flex_1().min_w_0().child(text.to_string()))
                .children(
                    place.map(|place| div().flex_none().text_color(theme.muted).child(place)),
                );
            if line.line.is_none() {
                return row;
            }
            row.cursor_pointer()
                .hover(|row| row.bg(theme.hover))
                .on_click(cx.listener(move |this, _, window, cx| this.go_to(&line, window, cx)))
        });
        let lines: Vec<_> = lines.collect();
        let is_changed = self.is_changed(cx);
        let apply = (!self.applies && self.elsewhere.is_none()).then(|| {
            action_button("Apply", true, is_changed, theme)
                .when_some(first_key("code-apply"), |button, keys| {
                    button.tooltip(tip(keys))
                })
                .when(is_changed, |button| {
                    button.on_click(cx.listener(|this, _, window, cx| {
                        this.save(&SaveCode, window, cx);
                    }))
                })
        });
        let applies = self.applies;
        let toggle = keyboard(switch("apply while typing", applies, theme), theme).on_click(
            cx.listener(move |this, _, _, cx| {
                this.applies = !applies;
                if this.applies {
                    this.apply(cx);
                } else {
                    this.applying = None;
                }
                cx.notify();
            }),
        );
        let clear = (!is_empty).then(|| {
            tool("clear console", Icon::Trash, theme)
                .bg(theme.frame)
                .tooltip(tip("Clear the console"))
                .on_click(cx.listener(|this, _, _, cx| {
                    let item = this.item.clone();
                    this.console.update(cx, |console, cx| {
                        console.clear(&item);
                        cx.notify();
                    });
                }))
        });
        let head = div()
            .h(px(44.))
            .flex_none()
            .pl(px(24.))
            .pr(px(16.))
            .flex()
            .items_center()
            .gap(px(10.))
            .child("Console")
            .children(clear)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(theme.danger)
                    .children(self.problem.clone()),
            )
            .child("Apply while typing")
            .child(toggle)
            .children(apply);
        let empty = is_empty.then(|| {
            div()
                .px(px(16.))
                .py(px(2.))
                .text_color(theme.muted)
                .child("Errors and console.log show up here.")
        });
        div()
            .flex_none()
            .h(px(CONSOLE + 44.))
            .flex()
            .flex_col()
            .child(head)
            .child(
                panel(theme).mx(px(MARGIN)).child(
                    div()
                        .id("console")
                        .debug_selector(|| "console".into())
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.console_scroll)
                        .py(px(8.))
                        .font_family(MONO)
                        .text_size(px(12.))
                        .children(empty)
                        .children(lines),
                ),
            )
    }

    fn permissions(&self, theme: Theme, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let state = self.state(cx);
        let wants = state.as_ref().map_or(&[][..], |state| &state.wants);
        let granted = state.as_ref().and_then(|state| state.granted.as_deref());
        let mut all: Vec<Permission> = PLAIN.to_vec();
        let plugins = self.editor.upgrade().map_or_else(Vec::new, |editor| {
            let plugins = editor.read(cx).plugins.iter();
            let plugins = plugins.filter(|plugin| !plugin.apis.is_empty());
            plugins
                .map(|plugin| Permission::Plugin(plugin.id.clone()))
                .collect()
        });
        all.extend(plugins);
        for want in wants.iter().chain(&self.asks) {
            if !all.contains(want) {
                all.push(want.clone());
            }
        }
        // What is not running can still be prepared: it is asked about before it runs.
        let is_on = |permission: &Permission| granted.unwrap_or(wants).contains(permission);
        let rows = all.iter().map(|permission| {
            let on = is_on(permission);
            let one = permission.clone();
            let toggle = keyboard(switch(format!("allow {permission}"), on, theme), theme)
                .on_click(cx.listener(move |this, _, _, cx| this.permit(&one, !on, cx)));
            let question = (self.asks.as_ref() == Some(permission)).then(|| {
                let one = permission.clone();
                let (yes, no) = (
                    action_button("Switch it on", true, true, theme)
                        .on_click(cx.listener(move |this, _, _, cx| this.permit(&one, true, cx))),
                    keyboard(button("Cancel", theme), theme).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.asks = None;
                            cx.notify();
                        },
                    )),
                );
                let text = if permission.is_dangerous() {
                    "This gives your whole account to the code. Only do this when you know \
                     what every line of it does."
                } else {
                    "The code can send whatever it can read to this server."
                };
                let color = if permission.is_dangerous() {
                    theme.danger
                } else {
                    theme.text
                };
                div()
                    .pl(px(54.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(div().text_color(color).child(text))
                    .child(div().flex().gap(px(8.)).child(yes).child(no))
            });
            div()
                .flex()
                .flex_none()
                .flex_col()
                .gap(px(10.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(14.))
                        .child(toggle)
                        .child(setting_label(
                            permission.text(),
                            permission.to_string(),
                            theme.muted,
                        )),
                )
                .children(question)
        });
        let rows: Vec<_> = rows.collect();
        let is_focused = self.server.focus_handle(cx).is_focused(window);
        let server = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .child("Talk to a server")
            .child(
                div()
                    .debug_selector(|| "server".into())
                    .ml(px(8.))
                    .w(px(220.))
                    .h(px(32.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .rounded(px(8.))
                    .bg(theme.raised)
                    .border_1()
                    .border_color(if is_focused {
                        theme.accent
                    } else {
                        theme.border
                    })
                    .font_family(MONO)
                    .child(self.server.clone()),
            )
            .child(
                keyboard(button("Add…", theme), theme)
                    .on_click(cx.listener(|this, _, _, cx| this.add_server(cx))),
            );
        panel(theme)
            .child(
                div()
                    .id("permissions")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.permissions_scroll)
                    .px(px(24.))
                    .py(px(20.))
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(div().flex_none().text_color(theme.muted).child(
                        "What the code of this widget may do besides drawing. \
                         The code can use nothing that is off here.",
                    ))
                    .children(rows)
                    .child(server),
            )
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "code_window_tests.rs"]
mod tests;
