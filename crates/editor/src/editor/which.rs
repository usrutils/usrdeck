// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Some actions need to know something before they are any use, such as which of several
//! soundboards plays the sound. A small menu asks for it, with the last answer first.

use serde_json::Value;
use usrdeck_core::action::{Choice, Field, FieldKind};

use super::drag::Dragged;
use super::*;
use crate::menu::Item as Entry;

/// Where the action goes to after the answer.
#[derive(Clone)]
pub(super) enum Goes {
    /// None: to what is selected.
    Spot(Option<Spot>),
    /// To this free part of the strip.
    Room(u32, u32),
}

/// The field to ask for, and what can be chosen now.
fn question(action: &ActionInfo) -> Option<(&Field, Vec<&Choice>)> {
    let field = action.fields.iter().find(|field| field.ask)?;
    let FieldKind::Choice { options, .. } = &field.kind else {
        return None;
    };
    let options = options.iter().filter(|option| option.note.is_empty());
    Some((field, options.collect()))
}

impl Editor {
    /// A new item with the last answer, for places where nobody is asked.
    pub(super) fn answered(&self, action: &ActionInfo, mut item: Item) -> Item {
        let Some((field, options)) = question(action) else {
            return item;
        };
        let last = self.answers.get(&field.key);
        let last = options.iter().find(|option| Some(&option.value) == last);
        let only = options.first().filter(|_| options.len() == 1);
        if let Some(option) = last.or(only)
            && let Value::Object(settings) = &mut item.settings
        {
            settings.insert(field.key.clone(), option.value.clone());
        }
        item
    }

    /// Adds the action, and asks before if there is something to choose.
    pub(super) fn add_and_ask(
        &mut self,
        action: &ActionInfo,
        goes: Goes,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let several = question(action).filter(|(_, options)| options.len() > 1);
        let Some((field, mut options)) = several else {
            return self.add_there(action, &goes, cx);
        };
        let last = self.answers.get(&field.key);
        options.sort_by_key(|option| Some(&option.value) != last);
        let mut entries = vec![
            Entry::action(field.label.clone(), |_, _| {}).enabled(false),
            Entry::Separator,
        ];
        let action = Rc::new(action.clone());
        entries.extend(options.into_iter().map(|option| {
            let (this, action, goes) = (cx.entity(), Rc::clone(&action), goes.clone());
            let (key, value) = (field.key.clone(), option.value.clone());
            Entry::action(option.label.clone(), move |_, cx| {
                this.update(cx, |this, cx| {
                    this.answers.insert(key.clone(), value.clone());
                    this.add_there(&action, &goes, cx);
                });
            })
        }));
        self.show_menu(entries, at, window, cx);
    }

    fn add_there(&mut self, action: &ActionInfo, goes: &Goes, cx: &mut Context<Self>) {
        match goes {
            Goes::Spot(spot) => self.add(action, spot.clone(), cx),
            Goes::Room(x, width) => {
                let action = Dragged::Action(Rc::new(action.clone()));
                self.drop_in_gap(&action, (*x, *width), false, cx);
            }
        }
    }
}
