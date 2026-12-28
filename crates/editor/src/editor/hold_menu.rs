// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The menu that comes up on the deck when somebody holds a finger on a widget: a button on the
//! left, one on the right, and between them one that closes it.

use gpui::{Div, div};
use usrdeck_core::action::{MenuHint, Suggestion};
use usrdeck_core::model::Menu as HoldMenu;

use super::inspector::{Key, ROW, row, tool};
use super::*;
use crate::icon::Icon;
use crate::theme::Theme;
use crate::widgets::{button, heading, keyboard, reset_slot, switch, tip};

/// What the action of the widget has in mind for its menu, or an empty one.
pub(super) fn suggested(hint: Option<&MenuHint>) -> HoldMenu {
    let item = |suggestion: &Suggestion| {
        Box::new(Item {
            id: spot::new_id(),
            action: suggestion.action.clone(),
            settings: suggestion.settings.clone(),
            look: Look {
                title: Some(suggestion.title.clone()).filter(|title| !title.is_empty()),
                icon: Some(suggestion.icon.clone()).filter(|icon| !icon.is_empty()),
                ..Look::default()
            },
            extras: Vec::new(),
            menu: None,
            links: Vec::new(),
            size: usrdeck_core::span::KeySize::default(),
        })
    };
    HoldMenu {
        left: hint.map(|hint| item(&hint.left)),
        right: hint.map(|hint| item(&hint.right)),
    }
}

/// A new item for the strip. Some actions want to start with their menu.
pub(super) fn new_widget(action: &ActionInfo) -> Item {
    let hint = action.menu.as_ref().filter(|hint| hint.is_on);
    Item {
        menu: hint.map(|hint| suggested(Some(hint))),
        ..new_item(action)
    }
}

impl Editor {
    fn change_menu(&mut self, change: impl FnOnce(&mut Option<HoldMenu>), cx: &mut Context<Self>) {
        let Some(id) = self.only_item().map(|item| item.id.clone()) else {
            return;
        };
        self.document.change_page(None, |page| {
            if let Some(item) = page.find_mut(&id) {
                change(&mut item.menu);
            }
        });
        self.changed(cx);
    }

    pub(super) fn set_button(
        &mut self,
        is_left: bool,
        action: &ActionInfo,
        cx: &mut Context<Self>,
    ) {
        if !action.places.contains(&Place::Dial) {
            let text = format!("{} does not fit on a button of the menu.", action.name);
            return self.tell_problem(text, cx);
        }
        let item = Box::new(self.answered(action, new_item(action)));
        if !action.fields.is_empty() {
            self.open_extra = Some(item.id.clone());
        }
        self.change_menu(
            |menu| {
                let menu = menu.get_or_insert_default();
                let button = if is_left {
                    &mut menu.left
                } else {
                    &mut menu.right
                };
                *button = Some(item);
            },
            cx,
        );
    }

    /// Only widgets on the strip have it.
    pub(super) fn hold_menu(
        &self,
        item: &Item,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        self.chosen_widget()?;
        let is_on = item.menu.is_some();
        let toggle = keyboard(switch("hold menu", is_on, theme), theme).on_click(cx.listener(
            move |this, _, _, cx| {
                let info = this.only_item().and_then(|item| this.info(&item.action));
                let menu = (!is_on).then(|| suggested(info.and_then(|info| info.menu.as_ref())));
                this.change_menu(|old| *old = menu, cx);
            },
        ));
        let head = div()
            .flex()
            .items_center()
            .gap(px(16.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(heading("Menu on hold").text_size(px(13.)))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme.muted)
                            .child("Hold a finger on the widget for two buttons. The one between them closes the menu."),
                    ),
            )
            .child(toggle);
        let buttons = item.menu.as_ref().map(|menu| {
            let sides = [(true, "Left", &menu.left), (false, "Right", &menu.right)];
            sides.map(|(is_left, name, button)| {
                let content = match button {
                    Some(button) => {
                        div().child(self.extra(button, (0, 1), true, theme, window, cx))
                    }
                    None => div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            tool(format!("add {name}"), Icon::Plus, theme)
                                .tooltip(tip("Choose an action"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.find(
                                        Place::Dial,
                                        "Actions for a button",
                                        window,
                                        cx,
                                        move |this, info, cx| this.set_button(is_left, info, cx),
                                    );
                                })),
                        )
                        .child(div().pl(px(4.)).text_color(theme.muted).child("Nothing")),
                };
                self.part_row(name, content, theme, cx, move |this, info, cx| {
                    this.set_button(is_left, info, cx);
                })
            })
        });
        Some(
            div()
                .debug_selector(|| "menu on hold".into())
                .max_w(px(620.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(head)
                .children(buttons.into_iter().flatten()),
        )
    }

    /// The icon and the title that a button shows.
    pub(super) fn button_look(
        &self,
        item: &Item,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let key = Key::ButtonTitle(item.id.clone());
        let (picked, removed) = (item.id.clone(), item.id.clone());
        let icon = button("Choose icon…", theme)
            .gap(px(10.))
            .px(px(10.))
            .h(px(ROW))
            .child(self.icon_of(item)(18., theme.text))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.pick_icon_of(Some(picked.clone()), window, cx);
            }));
        let has_icon = item.look.icon.is_some();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                row("Title", "", theme)
                    .child(self.text_box(&key, theme, window, cx).flex_1())
                    .child(self.reset_slot(key, theme, cx)),
            )
            .child(
                row("Icon", "", theme)
                    .child(keyboard(icon, theme))
                    .child(reset_slot(
                        "reset button icon",
                        has_icon.then(|| "the icon of the action".into()),
                        theme,
                        cx.listener(move |this, _, _, cx| {
                            this.document.end_field();
                            this.change_button("icon", &removed, |look| look.icon = None, cx);
                        }),
                    )),
            )
    }
}
