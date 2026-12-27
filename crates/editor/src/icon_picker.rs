// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Chooses an icon from all packs, or a picture.

use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    Context, Div, Entity, EventEmitter, FocusHandle, Focusable, KeyDownEvent, MouseButton,
    PathPromptOptions, ScrollHandle, ScrollStrategy, SharedString, Subscription, Task,
    UniformListScrollHandle, Window, deferred, div, prelude::*, px, uniform_list,
};
use usrdeck_core::ipc::Call;
use usrdeck_pictures::packs;
use usrdeck_render::PackInfo;

use crate::icon::Icon;
use crate::input::{Input, InputEvent};
use crate::link::Link;
use crate::motion::drop_in;
use crate::pack::{HasIcons, Icons, is_file};
use crate::theme::{MONO, Theme};
use crate::widgets::{button, heading, keyboard, segment, segments};

const COLUMNS: usize = 10;
const CELL: f32 = 48.;
/// The icons that most users look at first.
const FIRST_PACK: &str = "ph-bold";

pub enum Chosen {
    /// None: the one of the action.
    Icon(Option<String>),
    /// The user wants the one of a program and has to choose it.
    OfProgram,
    Nothing,
}

/// A line of text above the icons.
enum Line {
    /// Whether it is a problem.
    Text(String, bool),
    Replace {
        path: PathBuf,
        name: String,
    },
    Remove {
        family: String,
        name: String,
    },
}

pub struct IconPicker {
    /// The daemon draws with the same packs.
    daemon: Link,
    line: Option<Line>,
    /// The packs that the user added.
    own: Vec<packs::Pack>,
    packs: Rc<Vec<PackInfo>>,
    /// Empty: all of them.
    pack: String,
    query: String,
    names: Rc<Vec<String>>,
    /// Set while the names are read.
    reading: Option<Task<()>>,
    icons: Icons,
    current: Option<String>,
    cursor: usize,
    input: Entity<Input>,
    grid: FocusHandle,
    scroll: UniformListScrollHandle,
    packs_scroll: ScrollHandle,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<Chosen> for IconPicker {}

impl HasIcons for IconPicker {
    fn icons(&mut self) -> &mut Icons {
        &mut self.icons
    }
}

impl IconPicker {
    pub fn new(
        current: Option<String>,
        daemon: Link,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| Input::new("", "Search icons", cx).tab_stop());
        window.focus(&input.focus_handle(cx), cx);
        let subscriptions = [
            cx.observe(&input, |this, input, cx| {
                let text = input.read(cx).text().trim().to_string();
                if text != this.query {
                    this.query = text;
                    this.read(cx);
                }
            }),
            cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
                InputEvent::Submit => this.choose(this.cursor, cx),
                InputEvent::Down => window.focus(&this.grid, cx),
                InputEvent::Cancel => cx.emit(Chosen::Nothing),
                InputEvent::Up | InputEvent::Leave => {}
            }),
        ];
        let named = current.as_ref().filter(|name| !is_file(name));
        let pack = named.and_then(|name| Some(name.split_once(':')?.0.to_string()));
        let mut this = Self {
            daemon,
            line: None,
            own: Vec::new(),
            packs: Rc::default(),
            pack: pack.unwrap_or_else(|| FIRST_PACK.into()),
            query: String::new(),
            names: Rc::default(),
            reading: None,
            icons: Icons::default(),
            current,
            cursor: 0,
            input,
            grid: cx.focus_handle().tab_index(0).tab_stop(true),
            scroll: UniformListScrollHandle::new(),
            packs_scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        cx.spawn(async move |this, cx| {
            let packs = cx
                .background_spawn(async { (usrdeck_render::icon_packs().to_vec(), packs::own()) });
            let (packs, own) = packs.await;
            this.update(cx, |this, cx| {
                let family = this.family_ix(&packs);
                this.packs = Rc::new(packs);
                this.own = own;
                this.packs_scroll.scroll_to_item(family);
                cx.notify();
            })
            .ok();
        })
        .detach();
        this.read(cx);
        this
    }

    /// Where the family of the open pack is in the list, after "All packs".
    fn family_ix(&self, packs: &[PackInfo]) -> usize {
        let open = packs.iter().find(|pack| pack.id == self.pack);
        let Some(open) = open else { return 0 };
        let families = families(packs);
        let ix = families.iter().position(|pack| pack.family == open.family);
        ix.map_or(0, |ix| ix + 1)
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let (pack, query) = (self.pack.clone(), self.query.clone());
        self.reading = Some(cx.spawn(async move |this, cx| {
            let names =
                cx.background_spawn(async move { usrdeck_render::icon_names(&pack, &query) });
            let names = names.await;
            this.update(cx, |this, cx| {
                this.reading = None;
                let current = this.current.as_ref();
                let place = names.iter().position(|name| Some(name) == current);
                this.cursor = place.unwrap_or(0);
                this.names = Rc::new(names);
                let strategy = if place.is_some() {
                    ScrollStrategy::Center
                } else {
                    ScrollStrategy::Top
                };
                this.scroll.scroll_to_item(this.cursor / COLUMNS, strategy);
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn open_pack(&mut self, pack: &str, cx: &mut Context<Self>) {
        if self.pack != pack {
            self.pack = pack.into();
            self.read(cx);
        }
    }

    fn choose(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(name) = self.names.get(ix) {
            cx.emit(Chosen::Icon(Some(name.clone())));
        }
    }

    fn choose_file(&mut self, cx: &mut Context<Self>) {
        let asked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = asked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let kept =
                cx.background_spawn(
                    async move { usrdeck_pictures::Store::default().add_file(&path) },
                );
            let kept = kept.await;
            this.update(cx, |this, cx| match kept {
                Ok(name) => cx.emit(Chosen::Icon(Some(name))),
                Err(error) => this.say(error, true, cx),
            })
            .ok();
        })
        .detach();
    }

    // Packs of the user

    fn say(&mut self, text: impl Into<String>, is_problem: bool, cx: &mut Context<Self>) {
        self.line = Some(Line::Text(text.into(), is_problem));
        cx.notify();
    }

    fn choose_pack(&mut self, cx: &mut Context<Self>) {
        let asked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: false,
            prompt: Some("Add".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = asked.await else {
                return;
            };
            if let Some(path) = paths.into_iter().next() {
                this.update(cx, |this, cx| this.add_pack(path, false, cx))
                    .ok();
            }
        })
        .detach();
    }

    fn add_pack(&mut self, path: PathBuf, replace: bool, cx: &mut Context<Self>) {
        self.say("Reading the icons…", false, cx);
        let daemon = self.daemon.clone();
        cx.spawn(async move |this, cx| {
            let source = path.clone();
            let added = cx.background_spawn(async move {
                let added = packs::add(&source, replace);
                if added.is_ok() {
                    daemon.send(Call::ReloadIcons);
                }
                (added, usrdeck_render::icon_packs().to_vec(), packs::own())
            });
            let (added, all, own) = added.await;
            this.update(cx, |this, cx| {
                this.packs = Rc::new(all);
                this.own = own;
                match added {
                    Ok(added) => {
                        let mut text = format!("Added {}.", added.pack.name);
                        for note in added.notes {
                            text = format!("{text} {note}");
                        }
                        this.say(text, false, cx);
                        this.pack = added.pack.family;
                        this.icons = Icons::default();
                        this.read(cx);
                    }
                    Err(packs::Problem::Exists(name)) => {
                        this.line = Some(Line::Replace { path, name });
                    }
                    Err(packs::Problem::Other(error)) => this.say(error, true, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn remove_pack(&mut self, family: String, cx: &mut Context<Self>) {
        self.line = None;
        let daemon = self.daemon.clone();
        cx.spawn(async move |this, cx| {
            let removed = cx.background_spawn(async move {
                let removed = packs::remove(&family);
                if removed.is_ok() {
                    daemon.send(Call::ReloadIcons);
                }
                (removed, usrdeck_render::icon_packs().to_vec(), packs::own())
            });
            let (removed, all, own) = removed.await;
            this.update(cx, |this, cx| {
                this.packs = Rc::new(all);
                this.own = own;
                match removed {
                    Ok(()) => this.open_pack(FIRST_PACK, cx),
                    Err(error) => this.say(error, true, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// What happened, or a question.
    fn line(&self, theme: Theme, cx: &mut Context<Self>) -> Option<Div> {
        let (text, is_problem) = match self.line.as_ref()? {
            Line::Text(text, is_problem) => (text.clone(), *is_problem),
            Line::Replace { name, .. } => (
                format!("There is a pack named {name} already. Replace it?"),
                false,
            ),
            Line::Remove { name, .. } => (
                format!("Remove {name}? Items with its icons lose them."),
                false,
            ),
        };
        let answer = match self.line.as_ref()? {
            Line::Text(..) => None,
            Line::Replace { path, .. } => {
                let path = path.clone();
                let replace =
                    button("Replace", theme).on_click(cx.listener(move |this, _, _, cx| {
                        this.add_pack(path.clone(), true, cx);
                    }));
                Some(replace)
            }
            Line::Remove { family, .. } => {
                let family = family.clone();
                let remove = button("Remove", theme).text_color(theme.danger).on_click(
                    cx.listener(move |this, _, _, cx| this.remove_pack(family.clone(), cx)),
                );
                Some(remove)
            }
        };
        let close = if answer.is_some() { "Cancel" } else { "Close" };
        let close = button(close, theme).on_click(cx.listener(|this, _, _, cx| {
            this.line = None;
            cx.notify();
        }));
        Some(
            div()
                .debug_selector(|| "pack line".into())
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.))
                        .text_color(if is_problem { theme.danger } else { theme.text })
                        .child(text),
                )
                .children(answer.map(|answer| keyboard(answer, theme)))
                .child(keyboard(close, theme)),
        )
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let last = self.names.len().saturating_sub(1);
        self.cursor = match event.keystroke.key.as_str() {
            "left" => self.cursor.saturating_sub(1),
            "right" => (self.cursor + 1).min(last),
            "up" if self.cursor < COLUMNS => return window.focus(&self.input.focus_handle(cx), cx),
            "up" => self.cursor - COLUMNS,
            "down" => (self.cursor + COLUMNS).min(last),
            "enter" => return self.choose(self.cursor, cx),
            _ => return,
        };
        cx.stop_propagation();
        self.scroll
            .scroll_to_item(self.cursor / COLUMNS, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::Div> {
        let theme = Theme::of(window);
        let names = Rc::clone(&self.names);
        let shown = range.start * COLUMNS..(range.end * COLUMNS).min(names.len());
        self.icons.want(names[shown].iter().map(String::as_str), cx);
        let has_focus =
            self.grid.is_focused(window) || self.input.focus_handle(cx).is_focused(window);
        range
            .map(|row| {
                let first = row * COLUMNS;
                let cells = (first..(first + COLUMNS).min(names.len())).map(|ix| {
                    let name = &names[ix];
                    let is_current = self.current.as_ref() == Some(name);
                    let is_cursor = has_focus && ix == self.cursor;
                    let color = if is_current { theme.accent } else { theme.text };
                    div()
                        .id(ix)
                        .debug_selector(|| format!("icon {ix}"))
                        .size(px(CELL - 4.))
                        .m(px(2.))
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(if is_cursor { theme.muted } else { theme.raised })
                        .cursor_pointer()
                        .hover(|cell| cell.bg(theme.hover))
                        .child(self.icons.get(name)(24., color))
                        .tooltip(crate::widgets::tip(name.clone()))
                        .on_click(cx.listener(move |this, _, _, cx| this.choose(ix, cx)))
                });
                div().h(px(CELL)).flex().children(cells.collect::<Vec<_>>())
            })
            .collect()
    }

    fn pack_list(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let open = self.packs.iter().find(|pack| pack.id == self.pack);
        let open_family = open.map(|pack| pack.family.clone());
        let entry = |id: String, name: String, is_open: bool, cx: &mut Context<Self>| {
            let row = div()
                .id(SharedString::from(format!("pack {id}")))
                .debug_selector(|| format!("pack {id}"))
                .h(px(32.))
                .px(px(10.))
                .flex()
                .flex_none()
                .items_center()
                .rounded(px(8.))
                .cursor_pointer()
                .map(|row| {
                    if is_open {
                        row.bg(theme.hover)
                    } else {
                        row.bg(theme.raised)
                            .text_color(theme.muted)
                            .hover(|row| row.text_color(theme.text))
                    }
                })
                .child(div().min_w_0().truncate().child(name))
                .on_click(cx.listener(move |this, _, _, cx| this.open_pack(&id, cx)));
            keyboard(row, theme)
        };
        let mut rows = vec![entry(
            String::new(),
            "All packs".into(),
            self.pack.is_empty(),
            cx,
        )];
        for pack in families(&self.packs) {
            let is_open = open_family.as_ref() == Some(&pack.family);
            rows.push(entry(pack.id.clone(), pack.name.clone(), is_open, cx));
        }
        div()
            .id("packs")
            .w(px(186.))
            .flex_none()
            .p(px(8.))
            .flex()
            .flex_col()
            .gap(px(1.))
            .overflow_y_scroll()
            .track_scroll(&self.packs_scroll)
            .border_r_1()
            .border_color(theme.border)
            .children(rows)
            .child(
                keyboard(button("Add icon pack…", theme), theme)
                    .mt(px(8.))
                    .on_click(cx.listener(|this, _, _, cx| this.choose_pack(cx))),
            )
    }
}

/// The first style of every pack.
fn families(packs: &[PackInfo]) -> Vec<&PackInfo> {
    let mut families: Vec<&PackInfo> = Vec::new();
    for pack in packs {
        if !families.iter().any(|other| other.family == pack.family) {
            families.push(pack);
        }
    }
    families
}

impl Render for IconPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window);
        let open = self.packs.iter().find(|pack| pack.id == self.pack);
        let styles: Vec<_> = open.map_or_else(Vec::new, |open| {
            let packs = self.packs.iter();
            packs.filter(|pack| pack.family == open.family).collect()
        });
        let styles = (styles.len() > 1).then(|| {
            segments("styles", theme).children(styles.into_iter().map(|pack| {
                let id = pack.id.clone();
                segment(pack.style.clone(), pack.id == self.pack, theme)
                    .on_click(cx.listener(move |this, _, _, cx| this.open_pack(&id, cx)))
            }))
        });
        let about = match open {
            Some(pack) if pack.author.is_empty() => String::new(),
            Some(pack) => format!("{}, {}", pack.author, pack.license),
            None => String::new(),
        };
        let family = open.map(|pack| pack.family.clone());
        let own = self
            .own
            .iter()
            .find(|pack| Some(&pack.family) == family.as_ref());
        let remove = own.map(|pack| {
            let (family, name) = (pack.family.clone(), pack.name.clone());
            let remove = button("Remove pack", theme)
                .h(px(24.))
                .px(px(8.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.line = Some(Line::Remove {
                        family: family.clone(),
                        name: name.clone(),
                    });
                    cx.notify();
                }));
            keyboard(remove, theme)
        });
        let count = self.names.len();
        let is_empty = count == 0 && self.reading.is_none();
        let is_focused = self.input.focus_handle(cx).is_focused(window);
        let search = div()
            .id("icon search")
            .debug_selector(|| "icon search".into())
            .h(px(36.))
            .flex_1()
            .min_w_0()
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
            .child(Icon::MagnifyingGlass.draw(15., theme.muted))
            .child(self.input.clone());
        let grid = div()
            .id("icons")
            .flex_1()
            .min_h_0()
            .track_focus(&self.grid)
            .on_key_down(cx.listener(Self::key_down))
            .child(
                uniform_list(
                    "icon rows",
                    count.div_ceil(COLUMNS),
                    cx.processor(Self::rows),
                )
                .size_full()
                .track_scroll(&self.scroll),
            );
        let head = div()
            .h(px(52.))
            .px(px(18.))
            .pr(px(10.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .border_b_1()
            .border_color(theme.border)
            .child(heading("Icon").flex_1())
            .child(
                keyboard(button("Picture from a file…", theme), theme)
                    .on_click(cx.listener(|this, _, _, cx| this.choose_file(cx))),
            )
            .child(
                keyboard(button("From a program…", theme), theme)
                    .debug_selector(|| "icon of program".into())
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Chosen::OfProgram))),
            )
            .child(
                keyboard(button("Use the one of the action", theme), theme)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Chosen::Icon(None)))),
            );
        let right = div()
            .flex_1()
            .min_w_0()
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(div().flex().flex_none().child(search))
            .children(styles.map(|styles| div().flex().flex_none().child(styles)))
            .children(self.line(theme, cx))
            .child(if is_empty {
                div()
                    .flex_1()
                    .px(px(4.))
                    .text_color(theme.muted)
                    .child("No icon has this name here. Try all packs.")
                    .into_any_element()
            } else {
                grid.into_any_element()
            })
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(px(12.))
                    .text_color(theme.muted)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(about)
                            .children(remove),
                    )
                    .child(div().font_family(MONO).child(match count {
                        1 => "1 icon".to_string(),
                        _ => format!("{count} icons"),
                    })),
            );
        let card = div()
            .id("icon picker")
            .debug_selector(|| "icon picker".into())
            .occlude()
            .w(px(186. + CELL * COLUMNS as f32 + 28.))
            .h(px(560.))
            .max_h_full()
            .flex()
            .flex_col()
            .rounded(px(12.))
            .overflow_hidden()
            .bg(theme.raised)
            .border_1()
            .border_color(theme.border)
            .shadow_lg()
            .child(head)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.pack_list(theme, cx))
                    .child(right),
            );
        deferred(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(gpui::black().opacity(0.4))
                .p(px(24.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, _, _, cx| cx.emit(Chosen::Nothing)),
                )
                .child(
                    div()
                        .max_h_full()
                        .flex()
                        .flex_col()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(drop_in(card, 8., "picker in")),
                ),
        )
        .with_priority(1)
    }
}
