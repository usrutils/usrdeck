// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What belongs to an item: extra actions for gestures, and the buttons of its menu.

use serde_json::Value;
use usrdeck_core::action::Place;
use usrdeck_core::model::{Extra, Gesture, Item, Menu};

use crate::cli::{Cli, ExtraCommand, MenuCommand, New, Side, Where};
use crate::items::{action, fits, found_item};
use crate::pages::print_new;
use crate::session::Session;
use crate::spot::Spot;
use crate::values::suggested;
use crate::{Problem, print};

/// All of them start their action like a dial does.
fn new_part(session: &mut Session, wanted: &str, new: &New) -> Result<Item, Problem> {
    let actions = session.actions()?;
    let info = action(&actions, wanted, new)?;
    fits(info, Place::Dial)?;
    found_item(session, info, wanted, new)
}

pub fn extra(cli: &Cli, session: &mut Session, command: &ExtraCommand) -> Result<(), Problem> {
    match command {
        ExtraCommand::Add {
            place,
            gesture,
            action,
            new,
            at,
        } => {
            let found = session.locate_whole(place, at)?;
            let when = Gesture::from(*gesture);
            match (&found.spot, when) {
                (Spot::Key(_), Gesture::PressTwice) => {}
                (Spot::Key(_), _) => {
                    return Err("a key has its own action, and others only for press-twice".into());
                }
                (Spot::Dial(_), Gesture::Tap | Gesture::Swipe) => {
                    return Err("only widgets on the strip have taps and swipes".into());
                }
                _ => {}
            }
            let item = new_part(session, action, new)?;
            let id = item.id.clone();
            session.change_item(&found, |owner| {
                owner.extras.push(Extra { when, item });
                Ok(())
            })?;
            return print_new(cli, &id);
        }
        ExtraCommand::Move { id, position } => change_extras(session, id, |extras| {
            move_extra(extras, id, usize::from(*position));
        })?,
        ExtraCommand::Remove { id } => change_extras(session, id, |extras| {
            extras.retain(|extra| extra.item.id != *id);
        })?,
    }
    print(cli, &Value::Null, "")
}

fn change_extras(
    session: &mut Session,
    id: &str,
    change: impl FnOnce(&mut Vec<Extra>),
) -> Result<(), Problem> {
    let mut found = session.locate(&Spot::Id(id.into()), &Where::default())?;
    // The item that has it.
    found.part = None;
    session.change_item(&found, |owner| {
        if owner.extras.iter().all(|extra| extra.item.id != id) {
            return Err(format!("{id} is not an extra action"));
        }
        change(&mut owner.extras);
        Ok(())
    })
}

/// `position` counts from 1 among those for the same gesture.
fn move_extra(extras: &mut Vec<Extra>, id: &str, position: usize) {
    let Some(ix) = extras.iter().position(|extra| extra.item.id == id) else {
        return;
    };
    let extra = extras.remove(ix);
    let same = extras.iter().enumerate();
    let mut same = same.filter(|(_, other)| other.when == extra.when);
    let next = same.nth(position.saturating_sub(1));
    let ix = next.map_or(extras.len(), |(ix, _)| ix);
    extras.insert(ix, extra);
}

pub fn menu(cli: &Cli, session: &mut Session, command: &MenuCommand) -> Result<(), Problem> {
    let (MenuCommand::Set { place, at, .. }
    | MenuCommand::Suggested { place, at }
    | MenuCommand::Remove { place, at, .. }) = command;
    let found = session.locate_whole(place, at)?;
    if !matches!(found.spot, Spot::Strip(_)) {
        return Err("only widgets on the strip have a menu".into());
    }
    match command {
        MenuCommand::Set {
            side, action, new, ..
        } => {
            let item = new_part(session, action, new)?;
            let id = item.id.clone();
            session.change_item(&found, |owner| {
                let menu = owner.menu.get_or_insert_default();
                *button(menu, *side) = Some(Box::new(item));
                Ok(())
            })?;
            return print_new(cli, &id);
        }
        MenuCommand::Suggested { .. } => {
            let actions = session.actions()?;
            session.change_item(&found, |owner| {
                let info = actions.iter().find(|info| info.id == owner.action);
                let hint = info.and_then(|info| info.menu.as_ref());
                let hint = hint.ok_or_else(|| {
                    format!("{} suggests no buttons, see item menu set", owner.action)
                })?;
                owner.menu = Some(suggested(hint, &actions));
                Ok(())
            })?;
        }
        MenuCommand::Remove { side, .. } => session.change_item(&found, |owner| {
            let menu = owner.menu.as_mut().ok_or("the widget has no menu")?;
            if let Some(side) = side {
                *button(menu, *side) = None;
            }
            if side.is_none() || menu.items().next().is_none() {
                owner.menu = None;
            }
            Ok(())
        })?,
    }
    print(cli, &Value::Null, "")
}

fn button(menu: &mut Menu, side: Side) -> &mut Option<Box<Item>> {
    match side {
        Side::Left => &mut menu.left,
        Side::Right => &mut menu.right,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spot::tests::item;

    #[test]
    fn extras_move_among_the_same_gesture() {
        let extra = |(id, when): (&str, Gesture)| Extra {
            when,
            item: item(id),
        };
        let (press, turn) = (Gesture::Press, Gesture::Turn);
        let mut extras: Vec<_> = [("a", press), ("b", turn), ("c", press)].map(extra).into();
        let ids = |extras: &[Extra]| -> String {
            extras.iter().map(|extra| extra.item.id.as_str()).collect()
        };
        move_extra(&mut extras, "c", 1);
        assert_eq!(ids(&extras), "cab");
        move_extra(&mut extras, "c", 2);
        assert_eq!(ids(&extras), "abc");
        move_extra(&mut extras, "b", 1);
        assert_eq!(extras.len(), 3);
    }
}
