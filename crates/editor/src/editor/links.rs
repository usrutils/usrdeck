// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Links between places: a dial with nothing of its own controls an item on a key, and such a key
//! controls a widget. The link is saved with the item that is controlled.

use gpui::{Div, Rgba, Stateful, div};
use usrdeck_core::model::Link;

use super::inspector::{ROW, row};
use super::*;
use crate::theme::Theme;
use crate::widgets::{button, keyboard, reset_slot, tip};

/// The small pictures of keys and dials to choose from.
pub(super) const CELL: f32 = 20.;

fn spot_of(link: Link) -> Spot {
    match link {
        Link::Key(key) => Spot::Key(key),
        Link::Dial(dial) => Spot::Dial(dial),
    }
}

fn name_of(link: Link) -> String {
    match link {
        Link::Key(key) => format!("Key {}", u32::from(key) + 1),
        Link::Dial(dial) => format!("Dial {}", u32::from(dial) + 1),
    }
}

/// Where an item is, in a sentence.
fn place_of(page: &Page, id: &str) -> Option<(Spot, String)> {
    let mut keys = page.keys.iter();
    if let Some((key, _)) = keys.find(|(_, item)| item.id == id) {
        let name = name_of(Link::Key(*key)).to_lowercase();
        return Some((Spot::Key(*key), format!("on {name}")));
    }
    let mut widgets = page.strip.iter();
    widgets
        .any(|widget| widget.item.id == id)
        .then(|| (Spot::Widget(id.into()), "on the touch strip".into()))
}

/// The link of an item that counts where it is.
fn link_of(page: &Page, spot: &Spot) -> Option<Link> {
    let item = spot::item(page, spot)?;
    let mut links = item.links.iter().copied();
    links.find(|link| match spot {
        Spot::Key(_) => matches!(link, Link::Dial(_)),
        Spot::Widget(_) => matches!(link, Link::Key(_)),
        _ => false,
    })
}

impl Editor {
    /// What is there itself and so gets the input.
    fn owner_of<'a>(&self, page: &'a Page, link: Link) -> Option<&'a Item> {
        match link {
            Link::Dial(dial) => page.dial(dial),
            Link::Key(key) => page.keys.get(&key).filter(|item| {
                let info = self.info(&item.action);
                !item.action.is_empty() && !info.is_some_and(|info| info.ignores_press)
            }),
        }
    }

    /// The item that a place controls through a link.
    pub(super) fn controlled(&self, spot: &Spot) -> Option<&Item> {
        let link = match spot {
            Spot::Key(key) => Link::Key(*key),
            Spot::Dial(dial) => Link::Dial(*dial),
            _ => return None,
        };
        let page = self.document.page()?;
        if self.owner_of(page, link).is_some() {
            return None;
        }
        page.linked(link).next()
    }

    /// Why a place cannot be chosen for an item, or why its link does nothing.
    fn blocker(&self, page: &Page, link: Link, id: &str) -> Option<String> {
        let name = name_of(link);
        if let Some(owner) = self.owner_of(page, link) {
            return Some(format!("{name} has {}", self.name_of(owner)));
        }
        let first = page.linked(link).next().filter(|first| first.id != id)?;
        let (_, place) = place_of(page, &first.id)?;
        Some(format!("{name} controls {} {place}", self.name_of(first)))
    }

    /// Whether a place is the other end of what is selected.
    pub(super) fn is_other_end(&self, spot: &Spot) -> bool {
        let ([selected], Some(page)) = (self.selected.as_slice(), self.document.page()) else {
            return false;
        };
        let leads = |from: &Spot, to: &Spot| {
            let end = link_of(page, from).map(spot_of);
            end.is_some_and(|end| end == *to)
        };
        selected != spot && (leads(selected, spot) || leads(spot, selected))
    }

    /// For the sign beside an item: what else controls it.
    pub(super) fn link_note(&self, spot: &Spot) -> Option<String> {
        let page = self.document.page()?;
        let link = link_of(page, spot)?;
        let id = &spot::item(page, spot)?.id;
        let note = self.blocker(page, link, id);
        Some(note.unwrap_or_else(|| format!("{} controls this", name_of(link))))
    }

    /// For the tooltip of an empty place.
    pub(super) fn control_note(&self, spot: &Spot) -> Option<String> {
        let item = self.controlled(spot)?;
        let (_, place) = place_of(self.document.page()?, &item.id)?;
        Some(format!("Controls {} {place}", self.name_of(item)))
    }

    fn set_link(&mut self, link: Option<Link>, cx: &mut Context<Self>) {
        let Some(id) = self.only_item().map(|item| item.id.clone()) else {
            return;
        };
        self.document.change_page(None, |page| {
            if let Some(item) = page.find_mut(&id) {
                item.links = link.into_iter().collect();
            }
        });
        self.changed(cx);
    }

    /// The choice of a dial for a key, or of a key for a widget: a small deck to click on.
    pub(super) fn link_row(&self, theme: Theme, cx: &mut Context<Self>) -> Option<Div> {
        let page = self.document.page()?;
        let [spot] = self.selected.as_slice() else {
            return None;
        };
        let id = &spot::item(page, spot)?.id;
        let shape = self.shape;
        let (label, note, places, columns) = match spot {
            Spot::Key(_) if shape.dials > 0 => {
                let dials: Vec<_> = (0..shape.dials).map(Link::Dial).collect();
                let note = "A free dial that controls this key";
                ("Dial", note, dials, shape.dials)
            }
            Spot::Widget(_) => {
                let keys: Vec<_> = (0..shape.keys()).map(Link::Key).collect();
                let note = "A free key that does the same as pressing the dial of this widget";
                ("Key", note, keys, shape.columns)
            }
            _ => return None,
        };
        let chosen = link_of(page, spot);
        let blocker = |link| self.blocker(page, link, id);
        let rows = places.chunks(usize::from(columns.max(1))).map(|line| {
            let cells = line.iter().map(|link| {
                self.link_cell(*link, chosen == Some(*link), blocker(*link), theme, cx)
            });
            let cells: Vec<_> = cells.collect();
            div().flex().gap(px(4.)).children(cells)
        });
        let rows: Vec<_> = rows.collect();
        let map = div()
            .debug_selector(|| "link places".into())
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(4.))
            .children(rows);
        let state = chosen.map_or_else(|| "None".to_string(), name_of);
        let choice = row(label, note, theme)
            .child(map)
            .child(div().pl(px(4.)).text_color(theme.muted).child(state))
            .child(reset_slot(
                "reset link",
                chosen.map(|_| "none".into()),
                theme,
                cx.listener(|this, _, _, cx| this.set_link(None, cx)),
            ));
        let problem = chosen.and_then(blocker).map(|blocker| {
            div()
                .debug_selector(|| "link problem".into())
                .text_size(px(12.))
                .text_color(theme.danger)
                .child(format!("{blocker}, so the link does nothing now."))
        });
        let row = div().flex().flex_col().gap(px(4.)).child(choice);
        Some(row.children(problem))
    }

    fn link_cell(
        &self,
        link: Link,
        is_chosen: bool,
        blocker: Option<String>,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let name = name_of(link);
        let cell = div()
            .id(SharedString::from(format!("link to {name}")))
            .debug_selector(|| format!("link to {name}"))
            .size(px(CELL))
            .flex_none()
            .map(|cell| match link {
                Link::Key(_) => cell.rounded(px(5.)),
                Link::Dial(_) => cell.rounded_full(),
            });
        if is_chosen {
            let cell = cell
                .bg(theme.accent)
                .cursor_pointer()
                .tooltip(tip(format!("{name}. Click to end the link")))
                .on_click(cx.listener(|this, _, _, cx| this.set_link(None, cx)));
            return keyboard(cell, theme);
        }
        if let Some(blocker) = blocker {
            return cell.bg(theme.track).tooltip(tip(blocker));
        }
        let cell = cell
            .bg(theme.panel)
            .border_1()
            .border_color(theme.muted)
            .cursor_pointer()
            .hover(|cell| cell.border_color(theme.accent).bg(theme.selected))
            .tooltip(tip(name))
            .on_click(cx.listener(move |this, _, _, cx| this.set_link(Some(link), cx)));
        keyboard(cell, theme)
    }

    /// What an empty place controls, and the way there.
    pub(super) fn control_line(&self, theme: Theme, cx: &mut Context<Self>) -> Option<Div> {
        let [spot] = self.selected.as_slice() else {
            return None;
        };
        let item = self.controlled(spot)?;
        let (goal, place) = place_of(self.document.page()?, &item.id)?;
        let what = if matches!(spot, Spot::Key(_)) {
            "This key controls"
        } else {
            "This dial controls"
        };
        let go = button("Go there", theme).on_click(cx.listener(move |this, _, window, cx| {
            window.focus(&this.deck_focus, cx);
            this.select(vec![goal.clone()], cx);
        }));
        Some(
            div()
                .debug_selector(|| "controls".into())
                .min_h(px(ROW))
                .flex()
                .items_center()
                .gap(px(12.))
                .child(format!("{what} {} {place}.", self.name_of(item)))
                .child(keyboard(go, theme)),
        )
    }

    /// The color of the ring around the other end of a link.
    pub(super) fn end_color(theme: Theme) -> Rgba {
        theme.accent.alpha(0.55)
    }
}
