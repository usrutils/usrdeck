// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Items that cover several keys with one picture, such as a visualizer over a whole row.

use gpui::{CursorStyle, Div, MouseButton, Stateful, div};
use usrdeck_core::span::{KeySize, Spread, WHOLE};

use super::deck::{KEY, ROW, Scale, pitch};
use super::inspector::row;
use super::links::CELL;
use super::*;
use crate::theme::Theme;
use crate::widgets::{button, keyboard, reset_slot, tip};

/// The edges that somebody can drag. The first key stays where it is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Right,
    Bottom,
    Corner,
}

impl Side {
    const ALL: [Self; 3] = [Self::Right, Self::Bottom, Self::Corner];

    fn name(self) -> &'static str {
        match self {
            Self::Right => "right",
            Self::Bottom => "bottom",
            Self::Corner => "corner",
        }
    }
}

/// An item whose edge is held.
pub(super) struct Held {
    first: u8,
    side: Side,
    from: KeySize,
    size: KeySize,
}

/// A deck with more columns has a wide map of its keys.
const WIDE: u8 = 5;

fn number(key: u8) -> u32 {
    u32::from(key) + 1
}

/// `3 keys wide`, as it is on this deck.
fn words(size: KeySize) -> String {
    match (size.columns, size.rows) {
        (1, 1) => "One key".into(),
        (columns, 1) => format!("{columns} keys wide"),
        (1, rows) => format!("{rows} keys high"),
        (columns, rows) => format!("{columns} × {rows} keys"),
    }
}

impl Editor {
    /// Which keys of the open page the items cover.
    pub(super) fn spread(&self) -> Spread {
        let page = self.document.page();
        page.map_or_else(Spread::default, |page| page.spread(self.shape.grid()))
    }

    /// Every key that an item covers means the item.
    pub(super) fn owner_spot(&self, spot: &Spot) -> Spot {
        match spot {
            Spot::Key(key) => Spot::Key(self.spread().owner(*key)),
            other => other.clone(),
        }
    }

    /// Why the item on `first` cannot cover all keys up to this one.
    fn span_blocker(&self, first: u8, size: KeySize) -> Option<String> {
        let page = self.document.page()?;
        let spread = self.spread();
        let group = self.group_of(&Spot::Key(first));
        let keys = self.shape.grid().keys(first, size).into_iter();
        keys.filter(|key| *key != first).find_map(|key| {
            let owner = spread.owner(key);
            if let Some(item) = page.keys.get(&owner).filter(|_| owner != first) {
                return Some(format!("Key {} has {}", number(key), self.name_of(item)));
            }
            let is_apart = self.group_of(&Spot::Key(key)) != group;
            is_apart.then(|| match group {
                Some(_) => format!("Key {} is outside of the slideshow", number(key)),
                None => format!("Key {} belongs to something else", number(key)),
            })
        })
    }

    fn set_span(&mut self, size: KeySize, cx: &mut Context<Self>) {
        self.document.end_field();
        self.change_item("keys", |item| item.size = size, cx);
    }

    fn can_span(&self, first: u8) -> bool {
        self.item(&Spot::Key(first)).is_some_and(|item| {
            let can = self.info(&item.action).is_some_and(|info| info.spans_keys);
            first < self.shape.keys() && (can || !item.size.is_one())
        })
    }

    /// Whether the held item would cover this key. None: nothing is held, or it is about neither
    /// what the item covers now nor what it would cover.
    pub(super) fn would_cover(&self, key: u8) -> Option<bool> {
        let held = self.spanning.as_ref()?;
        let covers = |size| self.shape.grid().keys(held.first, size).contains(&key);
        (covers(held.size) || covers(held.from)).then(|| covers(held.size))
    }

    /// In the space beside a key, when it is at the right or at the bottom of an item that can
    /// cover several.
    pub(super) fn span_handles(
        &self,
        key: u8,
        spread: &Spread,
        scale: Scale,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let (first, size) = match &self.spanning {
            Some(held) if self.would_cover(key) == Some(true) => (held.first, held.size),
            // The old edge.
            Some(held) if spread.owner(key) == held.first => return Vec::new(),
            _ => {
                let first = spread.owner(key);
                (first, spread.size(first))
            }
        };
        let (column, row) = self.shape.distance(first, key);
        let is_right = column + 1 == i32::from(size.columns);
        let is_bottom = row + 1 == i32::from(size.rows);
        if !(is_right || is_bottom) || !self.can_span(first) {
            return Vec::new();
        }
        let is_selected = self.selected.contains(&Spot::Key(first));
        let pitch = pitch(self.shape);
        let side_gap = (1. - KEY) / 2. * pitch;
        let (left, right) = (scale.of(side_gap), scale.of(side_gap + KEY * pitch));
        let (tile, below) = (scale.of(KEY * pitch), scale.of((ROW - KEY) * pitch));
        let here = |side: &Side| match side {
            Side::Right => is_right,
            Side::Bottom => is_bottom,
            Side::Corner => is_right && is_bottom,
        };
        // All of an edge can be dragged, but one bar is enough to see it.
        let middle = |at: i32, count: u8| at == (i32::from(count) - 1) / 2;
        let has_bar = |side: Side| match side {
            Side::Right => middle(row, size.rows),
            Side::Bottom => middle(column, size.columns),
            Side::Corner => true,
        };
        let handles = Side::ALL.into_iter().filter(here).map(|side| {
            let bar = match side {
                Side::Right => div().w(px(4.)).h(px(22.)).rounded(px(2.)),
                Side::Bottom => div().w(px(22.)).h(px(4.)).rounded(px(2.)),
                Side::Corner => div().size(px(7.)).rounded(px(2.)),
            };
            let bar =
                bar.flex_none()
                    .bg(theme.accent)
                    .when(!is_selected || !has_bar(side), |bar| {
                        bar.invisible()
                            .group_hover(format!("around key {key}"), |bar| bar.visible())
                    });
            let handle = div()
                .id((side.name(), usize::from(key)))
                .debug_selector(|| format!("{} edge of key {key}", side.name()))
                .absolute()
                .flex()
                .items_center()
                .justify_center();
            let handle = match side {
                Side::Right => handle.left(right).top_0().w(left).h(tile),
                Side::Bottom => handle.left(left).top(tile).w(tile).h(below),
                Side::Corner => handle.left(right).top(tile).w(left).h(below),
            };
            handle
                .cursor(match side {
                    Side::Right => CursorStyle::ResizeLeftRight,
                    Side::Bottom => CursorStyle::ResizeUpDown,
                    Side::Corner => CursorStyle::ResizeUpLeftDownRight,
                })
                .child(bar)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        window.focus(&this.deck_focus, cx);
                        this.grab_span(first, side, cx);
                    }),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.end_span(cx);
                }))
        });
        handles.collect()
    }

    fn grab_span(&mut self, first: u8, side: Side, cx: &mut Context<Self>) {
        let from = self.spread().size(first);
        self.select(vec![Spot::Key(first)], cx);
        self.spanning = Some(Held {
            first,
            side,
            from,
            size: from,
        });
    }

    /// The first key is held, and would cover this much. For the pictures of the window, which are
    /// only made on Linux.
    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn hold_span(&mut self, size: KeySize, cx: &mut Context<Self>) {
        self.grab_span(0, Side::Corner, cx);
        if let Some(held) = &mut self.spanning {
            held.size = size;
        }
    }

    pub(super) fn drag_span(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let bounds = self.keys_bounds.get();
        let Some(held) = &self.spanning else { return };
        if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) {
            return;
        }
        let shape = self.shape;
        let first = held.first;
        // A key belongs to it from a little before its middle on. `middle` is a part of the space
        // that a key has, which is all below it and on both sides.
        let up_to = |at: f32, before: u8, count: u8, middle: f32| {
            let keys = (at * f32::from(count) + 0.55 - middle).round() - f32::from(before);
            keys.clamp(1., f32::from((count - before).max(1))) as u8
        };
        let columns = up_to(
            (at.x - bounds.left()) / bounds.size.width,
            first % shape.columns,
            shape.columns,
            0.5,
        );
        let rows = up_to(
            (at.y - bounds.top()) / bounds.size.height,
            first / shape.columns,
            shape.rows,
            KEY / 2. / ROW,
        );
        // It stops at the first key that has something else.
        let most = |most: u8, size: &dyn Fn(u8) -> KeySize| {
            let free = |count: &u8| self.span_blocker(first, size(*count)).is_none();
            (1..=most).take_while(free).last().unwrap_or(1)
        };
        let mut size = held.from;
        if held.side == Side::Corner {
            size.rows = 1;
        }
        if held.side != Side::Bottom {
            let rows = size.rows;
            size.columns = most(columns, &|columns| KeySize { columns, rows });
        }
        if held.side != Side::Right {
            let columns = size.columns;
            size.rows = most(rows, &|rows| KeySize { columns, rows });
        }
        if size != held.size
            && let Some(held) = &mut self.spanning
        {
            held.size = size;
            cx.notify();
        }
    }

    pub(super) fn end_span(&mut self, cx: &mut Context<Self>) {
        let Some(held) = self.spanning.take() else {
            return;
        };
        cx.notify();
        let is_there = self.selected == [Spot::Key(held.first)];
        let wanted = self.only_item().map(|item| item.size);
        let Some(mut size) = wanted.filter(|_| is_there && held.size != held.from) else {
            return;
        };
        // What nobody has dragged stays, also when it is more than this deck has.
        if held.size.columns != held.from.columns {
            size.columns = held.size.columns;
        }
        if held.size.rows != held.from.rows {
            size.rows = held.size.rows;
        }
        self.set_span(size, cx);
    }

    /// How many keys the chosen item covers: a small deck to click on.
    pub(super) fn span_row(&self, theme: Theme, cx: &mut Context<Self>) -> Option<Div> {
        let [Spot::Key(first)] = *self.selected.as_slice() else {
            return None;
        };
        let item = self.only_item()?;
        if !self.can_span(first) {
            return None;
        }
        let shape = self.shape;
        let size = self.spread().size(first);
        let covered = shape.grid().keys(first, size);
        let rows = (0..shape.rows).map(|row| {
            let cells = (0..shape.columns).map(|column| {
                let key = row * shape.columns + column;
                self.span_cell(first, key, covered.contains(&key), theme, cx)
            });
            let cells: Vec<_> = cells.collect();
            div().flex().gap(px(4.)).children(cells)
        });
        let rows: Vec<_> = rows.collect();
        let map = div()
            .debug_selector(|| "span places".into())
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(4.))
            .children(rows);
        let whole = KeySize {
            columns: WHOLE,
            rows: item.size.rows.max(1),
        };
        // From the first key on, it is all of them.
        let is_offered = first % shape.columns + size.columns < shape.columns
            && self.span_blocker(first, whole).is_none();
        let whole = is_offered.then(|| {
            let whole = button("Whole row", theme)
                .debug_selector(|| "whole row".into())
                .on_click(cx.listener(move |this, _, _, cx| this.set_span(whole, cx)));
            keyboard(whole, theme)
        });
        let state = div().pl(px(4.)).text_color(theme.muted).child(words(size));
        let reset = reset_slot(
            "reset keys",
            (!item.size.is_one()).then(|| "One key".into()),
            theme,
            cx.listener(|this, _, _, cx| this.set_span(KeySize::default(), cx)),
        );
        let beside = div().flex().items_center().gap(px(8.));
        let beside = beside.child(state).children(whole).child(reset);
        let row = row("Keys", "One picture over all of them", theme);
        // Beside a wide map there is no room for it.
        Some(if shape.columns > WIDE {
            row.child(div().flex().flex_col().gap(px(4.)).child(map).child(beside))
        } else {
            row.child(map).child(beside)
        })
    }

    fn span_cell(
        &self,
        first: u8,
        key: u8,
        is_covered: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let cell = div()
            .id(("span to key", usize::from(key)))
            .debug_selector(|| format!("span to key {key}"))
            .size(px(CELL))
            .flex_none()
            .rounded(px(5.));
        let (columns, rows) = self.shape.distance(first, key);
        let size = (columns >= 0 && rows >= 0).then(|| KeySize {
            columns: columns as u8 + 1,
            rows: rows as u8 + 1,
        });
        let blocker = match size {
            None => Some(format!("It starts at key {}", number(first))),
            Some(size) => self.span_blocker(first, size),
        };
        let (Some(size), None) = (size, &blocker) else {
            let cell = cell.bg(theme.track);
            return cell.when_some(blocker, |cell, blocker| cell.tooltip(tip(blocker)));
        };
        let cell = cell
            .border_1()
            .map(|cell| {
                if is_covered {
                    cell.bg(theme.accent).border_color(theme.accent)
                } else {
                    cell.bg(theme.panel).border_color(theme.muted)
                }
            })
            .cursor_pointer()
            .hover(|cell| cell.border_color(theme.text))
            .tooltip(tip(words(size)))
            .on_click(cx.listener(move |this, _, _, cx| this.set_span(size, cx)));
        keyboard(cell, theme)
    }
}
