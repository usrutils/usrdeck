// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Items that cover several keys with one picture, such as a visualizer over a whole row.

use gpui::{Div, Stateful, div};
use usrdeck_core::span::{KeySize, Spread, WHOLE};

use super::inspector::row;
use super::links::CELL;
use super::*;
use crate::theme::Theme;
use crate::widgets::{button, keyboard, reset_slot, tip};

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

    /// How many keys the chosen item covers: a small deck to click on.
    pub(super) fn span_row(&self, theme: Theme, cx: &mut Context<Self>) -> Option<Div> {
        let [Spot::Key(first)] = *self.selected.as_slice() else {
            return None;
        };
        let item = self.only_item()?;
        let can = self.info(&item.action).is_some_and(|info| info.spans_keys);
        if first >= self.shape.keys() || !can && item.size.is_one() {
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
        Some(
            row("Keys", "One picture over all of them", theme)
                .child(map)
                .child(state)
                .children(whole)
                .child(reset_slot(
                    "reset keys",
                    (!item.size.is_one()).then(|| "One key".into()),
                    theme,
                    cx.listener(|this, _, _, cx| this.set_span(KeySize::default(), cx)),
                )),
        )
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
