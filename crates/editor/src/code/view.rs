// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Draws the code and hears the keyboard and the mouse. Only the rows on the screen cost
//! anything, so a large file is as quick as a small one.

use std::collections::BTreeMap;
use std::ops::Range;

use gpui::{
    Action, App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId,
    InspectorElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Rgba, ScrollHandle, ShapedLine, SharedString, Size, Style,
    TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, div, fill, font, point, prelude::*,
    px, relative, size,
};

use super::rows::{Row, Shown, rows};
use super::syntax::{Colors, Kind, Language};
use super::text::{Text, To};
use crate::theme::{MONO, Theme};

const FONT: Pixels = px(13.);
const ROW: Pixels = px(20.);
const EDGE: Pixels = px(10.);
const CURSOR_WIDTH: Pixels = px(2.);
/// The gutter does not jump at line 100.
const DIGITS: usize = 3;
const MOST_FOUND: usize = 9999;
const CONTEXT: Option<&str> = Some("Code");

#[derive(Clone, PartialEq, Action)]
#[action(namespace = code, no_json)]
struct Move {
    to: Go,
    selecting: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Go {
    To(To),
    /// Rows, down is more.
    Rows(isize),
    Pages(isize),
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = code, no_json)]
struct Erase(To);

#[derive(Clone, Copy, PartialEq, Action)]
#[action(namespace = code, no_json)]
enum Do {
    NewLine,
    Indent,
    Outdent,
    Undo,
    Redo,
    Copy,
    Cut,
    Paste,
    SelectAll,
    Leave,
}

pub fn keys() -> Vec<KeyBinding> {
    let mut keys = Vec::new();
    let moves = [
        ("left", "shift-left", Go::To(To::Left)),
        ("right", "shift-right", Go::To(To::Right)),
        ("ctrl-left", "ctrl-shift-left", Go::To(To::WordLeft)),
        ("ctrl-right", "ctrl-shift-right", Go::To(To::WordRight)),
        ("home", "shift-home", Go::To(To::LineStart)),
        ("end", "shift-end", Go::To(To::LineEnd)),
        ("ctrl-home", "ctrl-shift-home", Go::To(To::Start)),
        ("ctrl-end", "ctrl-shift-end", Go::To(To::End)),
        ("up", "shift-up", Go::Rows(-1)),
        ("down", "shift-down", Go::Rows(1)),
        ("pageup", "shift-pageup", Go::Pages(-1)),
        ("pagedown", "shift-pagedown", Go::Pages(1)),
    ];
    for (key, selecting, to) in moves {
        let go = |selecting| Move { to, selecting };
        keys.push(KeyBinding::new(key, go(false), CONTEXT));
        keys.push(KeyBinding::new(selecting, go(true), CONTEXT));
    }
    for (key, to) in [
        ("backspace", To::Left),
        ("shift-backspace", To::Left),
        ("delete", To::Right),
        ("ctrl-backspace", To::WordLeft),
        ("ctrl-delete", To::WordRight),
    ] {
        keys.push(KeyBinding::new(key, Erase(to), CONTEXT));
    }
    for (key, what) in [
        ("enter", Do::NewLine),
        ("shift-enter", Do::NewLine),
        ("tab", Do::Indent),
        ("shift-tab", Do::Outdent),
        ("ctrl-z", Do::Undo),
        ("ctrl-shift-z", Do::Redo),
        ("ctrl-y", Do::Redo),
        ("ctrl-c", Do::Copy),
        ("ctrl-x", Do::Cut),
        ("ctrl-v", Do::Paste),
        ("ctrl-a", Do::SelectAll),
        ("escape", Do::Leave),
    ] {
        keys.push(KeyBinding::new(key, what, CONTEXT));
    }
    keys
}

pub enum CodeEvent {
    /// Somebody typed something.
    Changed,
    /// Escape. Tab belongs to the code, so this is the way out for the keyboard.
    Leave,
}

pub struct CodeField {
    text: Text,
    colors: Colors,
    rows: Vec<Row>,
    /// Letters that fit into a row, and the width of one.
    width: usize,
    letter: Pixels,
    read_only: bool,
    /// Errors by their line, counted from 0.
    marks: BTreeMap<usize, SharedString>,
    query: String,
    found: Vec<usize>,
    /// Text that an input method is still composing.
    marked: Option<Range<usize>>,
    /// Where the cursor wants to be while it moves up and down.
    column: Option<Pixels>,
    /// The last double click selected this, and the mouse goes on by words or lines.
    held: Option<Held>,
    scroll: ScrollHandle,
    /// The cursor has to be on the screen in the next picture.
    reveals: bool,
    /// Where the rows were drawn last.
    bounds: Bounds<Pixels>,
    focus: FocusHandle,
}

struct Held {
    clicks: usize,
    first: Range<usize>,
}

impl EventEmitter<CodeEvent> for CodeField {}

impl Focusable for CodeField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn letter_width(window: &Window) -> Pixels {
    let run = plain_run(1, Theme::of(window).text);
    let line = window
        .text_system()
        .shape_line("0".into(), FONT, &[run], None);
    line.width.max(px(1.))
}

fn plain_run(len: usize, color: Rgba) -> TextRun {
    TextRun {
        len,
        font: font(MONO),
        color: color.into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

impl CodeField {
    pub fn new(text: &str, language: Language, cx: &mut Context<Self>) -> Self {
        let text = Text::new(text);
        Self {
            rows: rows(&text, 80),
            text,
            colors: Colors::new(language),
            width: 80,
            letter: px(8.),
            read_only: false,
            marks: BTreeMap::new(),
            query: String::new(),
            found: Vec::new(),
            marked: None,
            column: None,
            held: None,
            scroll: ScrollHandle::new(),
            reveals: false,
            bounds: Bounds::default(),
            focus: cx.focus_handle().tab_index(0).tab_stop(true),
        }
    }

    pub fn text(&self) -> &str {
        self.text.as_str()
    }

    /// From somewhere else. It can be undone here.
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.text.replace_all(text);
        self.after_edit(cx);
    }

    pub fn set_read_only(&mut self, read_only: bool, cx: &mut Context<Self>) {
        self.read_only = read_only;
        cx.notify();
    }

    pub fn set_marks(&mut self, marks: BTreeMap<usize, SharedString>, cx: &mut Context<Self>) {
        if self.marks != marks {
            self.marks = marks;
            cx.notify();
        }
    }

    /// Line and column are counted from 1.
    pub fn go_to(&mut self, line: usize, column: usize, cx: &mut Context<Self>) {
        let line = line.clamp(1, self.text.line_count()) - 1;
        let range = self.text.line(line);
        let code = &self.text.as_str()[range.clone()];
        let at = code.char_indices().nth(column.saturating_sub(1));
        let at = range.start + at.map_or(code.len(), |(at, _)| at);
        self.text.select(at, at);
        self.moved(cx);
    }

    // Finding

    pub fn selected_text(&self) -> &str {
        &self.text.as_str()[self.text.selection()]
    }

    /// Marks all places with this text, and goes to the first one from the cursor.
    pub fn find(&mut self, query: &str, cx: &mut Context<Self>) {
        if self.query == query {
            return;
        }
        self.query = query.into();
        self.found = self.text.find_all(query, MOST_FOUND);
        let from = self.text.selection().start;
        if let Some(at) = self
            .found
            .iter()
            .find(|at| **at >= from)
            .or(self.found.first())
        {
            self.text.select(*at, at + query.len());
        }
        self.moved(cx);
    }

    pub fn find_next(&mut self, forward: bool, cx: &mut Context<Self>) {
        let from = self.text.selection().start;
        let next = if forward {
            let next = self.found.iter().find(|at| **at > from);
            next.or(self.found.first())
        } else {
            let before = self.found.iter().rev().find(|at| **at < from);
            before.or(self.found.last())
        };
        if let Some(at) = next {
            self.text.select(*at, at + self.query.len());
            self.moved(cx);
        }
    }

    /// The number of the chosen place, and of all.
    pub fn found(&self) -> (Option<usize>, usize) {
        let selection = self.text.selection();
        let is_chosen = selection.len() == self.query.len();
        let chosen = self.found.binary_search(&selection.start).ok();
        (chosen.filter(|_| is_chosen), self.found.len())
    }

    // After something changed

    fn after_edit(&mut self, cx: &mut Context<Self>) {
        let Some(line) = self.text.take_changed() else {
            return self.moved(cx);
        };
        self.colors.changed(line);
        self.rows = rows(&self.text, self.width);
        self.marks.retain(|mark, _| *mark < line);
        if !self.query.is_empty() {
            self.found = self.text.find_all(&self.query, MOST_FOUND);
        }
        self.marked = None;
        self.moved(cx);
    }

    fn moved(&mut self, cx: &mut Context<Self>) {
        self.column = None;
        self.reveals = true;
        cx.notify();
    }

    fn edited(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.after_edit(cx);
        window.notify_text_input_changed(&self.focus);
        cx.emit(CodeEvent::Changed);
    }

    fn select(&mut self, anchor: usize, cursor: usize, window: &Window, cx: &mut Context<Self>) {
        self.text.select(anchor, cursor);
        window.notify_text_selection_changed(&self.focus);
        self.moved(cx);
    }

    // Places

    fn gutter(&self) -> Pixels {
        let digits = self.text.line_count().to_string().len().max(DIGITS);
        self.letter * (digits as f32 + 2.) + EDGE
    }

    fn row_of(&self, offset: usize) -> usize {
        let after = self.rows.partition_point(|row| row.range.start <= offset);
        after.saturating_sub(1)
    }

    fn row_text(&self, row: usize) -> &str {
        &self.text.as_str()[self.rows[row].range.clone()]
    }

    fn shape(&self, row: usize, window: &Window) -> (Shown, ShapedLine) {
        let shown = Shown::new(self.row_text(row));
        let run = plain_run(shown.text.len(), Theme::of(window).text);
        let line = window
            .text_system()
            .shape_line(shown.text.clone().into(), FONT, &[run], None);
        (shown, line)
    }

    fn x_of(&self, offset: usize, window: &Window) -> Pixels {
        let row = self.row_of(offset);
        let (shown, line) = self.shape(row, window);
        line.x_for_index(shown.shown_at(offset - self.rows[row].range.start))
    }

    /// `x` counts from the start of the code.
    fn offset_in(&self, row: usize, x: Pixels, window: &Window) -> usize {
        let range = self.rows[row].range.clone();
        let (shown, line) = self.shape(row, window);
        let mut at = range.start + shown.code_at(line.closest_index_for_x(x));
        while !self.text.as_str().is_char_boundary(at) {
            at -= 1;
        }
        // The end of a broken line is the start of the next row.
        let is_broken = self.rows.get(row + 1).is_some_and(|next| !next.is_first);
        if is_broken && at >= range.end && !range.is_empty() {
            at = self.text.previous(range.end);
        }
        at
    }

    fn offset_at(&self, place: Point<Pixels>, window: &Window) -> usize {
        let row = ((place.y - self.bounds.top()) / ROW).floor();
        if row < 0. {
            return 0;
        }
        let row = row as usize;
        if row >= self.rows.len() {
            return self.text.as_str().len();
        }
        let x = place.x - self.bounds.left() - self.gutter();
        self.offset_in(row, x, window)
    }

    fn page(&self) -> isize {
        let rows = (self.scroll.bounds().size.height / ROW).floor();
        (rows as isize - 2).max(1)
    }

    // Keys

    fn go(&mut self, action: &Move, window: &mut Window, cx: &mut Context<Self>) {
        let selection = self.text.selection();
        let by = match action.to {
            Go::To(to) => {
                let goal = match to {
                    // The selection ends on the side where the cursor goes.
                    To::Left if !action.selecting && !selection.is_empty() => selection.start,
                    To::Right if !action.selecting && !selection.is_empty() => selection.end,
                    to => self.text.goal(to),
                };
                let anchor = if action.selecting {
                    self.text.anchor
                } else {
                    goal
                };
                return self.select(anchor, goal, window, cx);
            }
            Go::Rows(by) => by,
            Go::Pages(by) => by * self.page(),
        };
        let cursor = self.text.cursor;
        let x = match self.column {
            Some(x) => x,
            None => self.x_of(cursor, window),
        };
        let row = self.row_of(cursor) as isize + by;
        let goal = if row < 0 {
            0
        } else if row >= self.rows.len() as isize {
            self.text.as_str().len()
        } else {
            self.offset_in(row as usize, x, window)
        };
        let anchor = if action.selecting {
            self.text.anchor
        } else {
            goal
        };
        self.select(anchor, goal, window, cx);
        self.column = Some(x);
    }

    fn erase(&mut self, action: &Erase, window: &mut Window, cx: &mut Context<Self>) {
        if !self.read_only {
            self.text.erase(action.0);
            self.edited(window, cx);
        }
    }

    fn act(&mut self, action: &Do, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            Do::Copy | Do::Cut => {
                let mut range = self.text.selection();
                // Without a selection it is the line.
                if range.is_empty() {
                    range = self.text.lines_at(self.text.cursor);
                }
                if range.is_empty() {
                    return;
                }
                let code = self.text.as_str()[range.clone()].to_string();
                cx.write_to_clipboard(ClipboardItem::new_string(code));
                if *action == Do::Cut && !self.read_only {
                    self.text.replace(range, "");
                    self.edited(window, cx);
                }
                return;
            }
            Do::SelectAll => return self.select(0, self.text.as_str().len(), window, cx),
            Do::Leave => return cx.emit(CodeEvent::Leave),
            _ if self.read_only => return,
            Do::NewLine => self.text.new_line(),
            Do::Indent => self.text.indent(),
            Do::Outdent => self.text.outdent(),
            Do::Undo => _ = self.text.undo(),
            Do::Redo => _ = self.text.redo(),
            Do::Paste => {
                let item = cx.read_from_clipboard();
                let Some(text) = item.and_then(|item| item.text()) else {
                    return;
                };
                self.text.replace(self.text.selection(), &text);
            }
        }
        self.edited(window, cx);
    }

    // Mouse

    fn part_at(&self, clicks: usize, offset: usize) -> Range<usize> {
        match clicks {
            1 => offset..offset,
            2 => self.text.word_at(offset),
            _ => self.text.lines_at(offset),
        }
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        window.focus(&self.focus, cx);
        let at = self.offset_at(event.position, window);
        if event.modifiers.shift {
            let anchor = self.text.anchor;
            self.held = Some(Held {
                clicks: 1,
                first: anchor..anchor,
            });
            return self.select(anchor, at, window, cx);
        }
        let first = self.part_at(event.click_count, at);
        self.select(first.start, first.end, window, cx);
        self.held = Some(Held {
            clicks: event.click_count,
            first,
        });
    }

    fn mouse_moved(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        // The button may have been released outside of the window.
        if !event.dragging() {
            self.held = None;
        }
        let at = self.offset_at(event.position, window);
        let Some(held) = &self.held else { return };
        let part = self.part_at(held.clicks, at);
        let (anchor, cursor) = if part.start < held.first.start {
            (held.first.end, part.start)
        } else {
            (held.first.start, part.end.max(held.first.end))
        };
        if (anchor, cursor) != (self.text.anchor, self.text.cursor) {
            self.select(anchor, cursor, window, cx);
        }
    }

    // Input methods count in UTF-16

    fn to_bytes(&self, range: &Range<usize>) -> Range<usize> {
        let code = self.text.as_str();
        let mut passed = 0;
        let mut find = |goal: usize| {
            let mut found = code.len();
            passed = 0;
            for (at, letter) in code.char_indices() {
                if passed >= goal {
                    found = at;
                    break;
                }
                passed += letter.len_utf16();
            }
            found
        };
        let start = find(range.start);
        start..find(range.end).max(start)
    }

    fn to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let code = self.text.as_str();
        let start = code[..range.start].encode_utf16().count();
        start..start + code[range.clone()].encode_utf16().count()
    }

    fn input_range(&self, range: Option<Range<usize>>) -> Range<usize> {
        range
            .map(|range| self.to_bytes(&range))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.text.selection())
    }
}

impl EntityInputHandler for CodeField {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.to_bytes(&range);
        actual_range.replace(self.to_utf16(&range));
        Some(self.text.as_str()[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.to_utf16(&self.text.selection()),
            reversed: self.text.cursor < self.text.anchor,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.to_bytes(&range);
        self.select(range.start, range.end, window, cx);
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.text.as_str().encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|range| self.to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn paste(&mut self, item: ClipboardItem, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = item.text().filter(|_| !self.read_only) {
            self.text.replace(self.input_range(None), &text);
            self.edited(window, cx);
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.read_only {
            self.text.type_text(self.input_range(range), text);
            self.edited(window, cx);
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let new = self.text.replace(self.input_range(range), text);
        self.edited(window, cx);
        if let Some(selected) = selected {
            let code = &self.text.as_str()[new.clone()];
            let place = |utf16: usize| {
                let mut passed = 0;
                let mut letters = code.char_indices();
                let found = letters.find(|(_, letter)| {
                    let is_there = passed >= utf16;
                    passed += letter.len_utf16();
                    is_there
                });
                new.start + found.map_or(code.len(), |(at, _)| at)
            };
            let (start, end) = (place(selected.start), place(selected.end));
            self.text.select(start, end);
        }
        self.marked = (!new.is_empty()).then_some(new);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.to_bytes(&range);
        let left = bounds.left() + self.gutter();
        let top = bounds.top() + ROW * self.row_of(range.start) as f32;
        let start = self.x_of(range.start, window);
        let is_one_row = self.row_of(range.end) == self.row_of(range.start);
        let end = if is_one_row {
            self.x_of(range.end, window)
        } else {
            start
        };
        Some(Bounds::from_corners(
            point(left + start, top),
            point(left + end, top + ROW),
        ))
    }

    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range, bounds, window, cx)
            .into_iter()
            .collect()
    }

    fn character_index_for_point(
        &mut self,
        place: Point<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let at = self
            .bounds
            .contains(&place)
            .then(|| self.offset_at(place, window))?;
        Some(self.text.as_str()[..at].encode_utf16().count())
    }
}

impl Render for CodeField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window);
        div()
            .id("code")
            .debug_selector(|| "code".into())
            .key_context("Code")
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .bg(theme.panel)
            .on_action(cx.listener(Self::go))
            .on_action(cx.listener(Self::erase))
            .on_action(cx.listener(Self::act))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .child(Rows(cx.entity()))
    }
}

/// Draws the rows that can be seen.
struct Rows(Entity<CodeField>);

impl Element for Rows {
    type RequestLayoutState = ();
    type PrepaintState = Range<usize>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.flex_shrink = 0.;
        let field = self.0.clone();
        let layout = window.request_measured_layout(style, move |known, available, window, cx| {
            let width = known.width.or(match available.width {
                gpui::AvailableSpace::Definite(width) => Some(width),
                _ => None,
            });
            field.update(cx, |field, _| {
                if let Some(width) = width {
                    field.letter = letter_width(window);
                    let room = width - field.gutter() - EDGE - CURSOR_WIDTH;
                    let letters = (room / field.letter).floor().max(8.) as usize;
                    if letters != field.width {
                        field.width = letters;
                        field.rows = rows(&field.text, letters);
                    }
                }
                Size {
                    width: width.unwrap_or_default(),
                    height: ROW * field.rows.len() as f32,
                }
            })
        });
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Range<usize> {
        let view = window.content_mask().bounds;
        self.0.update(cx, |field, _| {
            field.bounds = bounds;
            if std::mem::take(&mut field.reveals) {
                let top = bounds.top() + ROW * field.row_of(field.text.cursor) as f32;
                let offset = field.scroll.offset();
                let above = view.top() - top;
                let below = top + ROW - view.bottom();
                let by = if above > px(0.) {
                    above
                } else if below > px(0.) {
                    -below
                } else {
                    px(0.)
                };
                if by != px(0.) && view.size.height > ROW {
                    field.scroll.set_offset(point(offset.x, offset.y + by));
                    window.on_next_frame(|window, _| window.refresh());
                }
            }
            let row = |y: Pixels| ((y - bounds.top()) / ROW).max(0.);
            let first = row(view.top()).floor() as usize;
            let last = row(view.bottom()).ceil() as usize;
            let last = last.min(field.rows.len());
            first.min(last)..last
        })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        visible: &mut Range<usize>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.0.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        // On the window, so the mouse can leave the field while it selects.
        let field = self.0.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase.bubble() && field.read(cx).held.is_some() {
                field.update(cx, |field, cx| field.mouse_moved(event, window, cx));
            }
        });
        let field = self.0.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase.capture() && event.button == MouseButton::Left {
                field.update(cx, |field, _| field.held = None);
            }
        });
        let is_active = focus.is_focused(window) && window.is_window_active();
        let rows = visible.clone();
        let mut lines = Vec::new();
        self.0.update(cx, |field, _| {
            field.paint(bounds, rows, is_active, window, &mut lines);
        });
        for (line, origin) in lines {
            if let Err(error) = line.paint(origin, ROW, TextAlign::Left, None, window, cx) {
                eprintln!("usrdeck: cannot draw the code: {error:#}");
            }
        }
    }
}

impl CodeField {
    /// Everything but the letters, which are left for the end.
    fn paint(
        &mut self,
        bounds: Bounds<Pixels>,
        visible: Range<usize>,
        is_active: bool,
        window: &mut Window,
        lines: &mut Vec<(ShapedLine, Point<Pixels>)>,
    ) {
        let theme = Theme::of(window);
        let left = bounds.left() + self.gutter();
        let selection = self.text.selection();
        let cursor = self.text.cursor;
        let cursor_row = self.row_of(cursor);
        let cursor_line = self.text.line_of(cursor);
        let pair = if is_active && selection.is_empty() {
            self.colors.pair(&self.text, cursor)
        } else {
            None
        };
        for row in visible {
            let Row {
                range,
                line,
                is_first,
            } = self.rows[row].clone();
            let top = bounds.top() + ROW * row as f32;
            let is_marked = self.marks.contains_key(&line);
            if is_marked {
                let all = Bounds::new(point(bounds.left(), top), size(bounds.size.width, ROW));
                window.paint_quad(fill(all, theme.danger.alpha(0.14)));
            }
            let (shown, shaped) = self.shape_colored(row, theme, window);
            let start = range.start;
            let x = |offset: usize| {
                let inside = offset.clamp(range.start, range.end) - start;
                left + shaped.x_for_index(shown.shown_at(inside))
            };
            let mut paint = |from: usize, to: usize, color: Rgba, breaks: bool| {
                let end = if breaks {
                    x(range.end) + self.letter / 2.
                } else {
                    x(to)
                };
                let area = Bounds::from_corners(point(x(from), top), point(end, top + ROW));
                window.paint_quad(fill(area, color));
            };
            let first = self
                .found
                .partition_point(|at| at + self.query.len() <= range.start);
            for at in self.found[first..].iter().take_while(|at| **at < range.end) {
                paint(*at, at + self.query.len(), theme.track, false);
            }
            if !selection.is_empty() && selection.start <= range.end && selection.end > range.start
            {
                let is_last = self.rows.get(row + 1).is_none_or(|next| next.is_first);
                let breaks = is_last && selection.end > range.end;
                paint(selection.start, selection.end, theme.selected, breaks);
            }
            for at in pair.into_iter().flat_map(|(one, two)| [one, two]) {
                if range.contains(&at) {
                    paint(at, at + 1, theme.track, false);
                }
            }
            if is_active && row == cursor_row && selection.is_empty() && !self.read_only {
                let place = Bounds::new(point(x(cursor), top), size(CURSOR_WIDTH, ROW));
                window.paint_quad(fill(place, theme.accent));
            }
            if is_first {
                let color = if is_marked {
                    theme.danger
                } else if line == cursor_line {
                    theme.text
                } else {
                    theme.muted
                };
                let number = SharedString::from((line + 1).to_string());
                let run = plain_run(number.len(), color);
                let number = window.text_system().shape_line(number, FONT, &[run], None);
                let x = left - self.letter * 2. - number.width;
                lines.push((number, point(x, top)));
            }
            lines.push((shaped, point(left, top)));
        }
    }

    fn shape_colored(&mut self, row: usize, theme: Theme, window: &Window) -> (Shown, ShapedLine) {
        let Row { range, line, .. } = self.rows[row].clone();
        let tokens = self.colors.of_line(&self.text, line);
        let shown = Shown::new(&self.text.as_str()[range.clone()]);
        // Tokens count from the start of the line.
        let from = range.start - self.text.line(line).start;
        let to = from + range.len();
        let mut runs: Vec<TextRun> = Vec::new();
        let mut done = 0;
        let mut add = |until: usize, kind: Kind| {
            let until = shown.shown_at(until.clamp(from, to) - from);
            if until > done {
                runs.push(plain_run(until - done, theme.code(kind_color(kind))));
                done = until;
            }
        };
        let first = tokens.partition_point(|(token, _)| token.end <= from);
        for (token, kind) in tokens[first..]
            .iter()
            .take_while(|(token, _)| token.start < to)
        {
            add(token.start, Kind::Plain);
            add(token.end, *kind);
        }
        add(to, Kind::Plain);
        if let Some(marked) = &self.marked {
            let inside = |at: usize| shown.shown_at(at.clamp(range.start, range.end) - range.start);
            runs = underlined(runs, inside(marked.start)..inside(marked.end), theme);
        }
        let text = SharedString::from(shown.text.clone());
        let shaped = window.text_system().shape_line(text, FONT, &runs, None);
        (shown, shaped)
    }
}

fn kind_color(kind: Kind) -> crate::theme::CodeColor {
    use crate::theme::CodeColor;
    match kind {
        Kind::Plain => CodeColor::Plain,
        Kind::Comment => CodeColor::Comment,
        Kind::Text => CodeColor::Text,
        Kind::Number => CodeColor::Number,
        Kind::Word => CodeColor::Word,
        Kind::Name => CodeColor::Name,
    }
}

/// Cuts the runs at the edges of a part, and draws a line below it.
fn underlined(runs: Vec<TextRun>, part: Range<usize>, theme: Theme) -> Vec<TextRun> {
    let mut cut = Vec::new();
    let mut start = 0;
    for run in runs {
        let end = start + run.len;
        let mut from = start;
        for to in [
            part.start.clamp(start, end),
            part.end.clamp(start, end),
            end,
        ] {
            if to > from {
                let is_inside = from >= part.start && to <= part.end;
                let mut piece = run.clone();
                piece.len = to - from;
                piece.underline = is_inside.then_some(UnderlineStyle {
                    color: Some(theme.text.into()),
                    thickness: px(1.),
                    wavy: false,
                });
                cut.push(piece);
                from = to;
            }
        }
        start = end;
    }
    cut
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
