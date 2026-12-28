// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Moving something out of a slideshow or a block, or into one. That can mean only the button that
//! shows right now, or everything, so a small menu asks.

use super::blocks::block_of;
use super::drag::Dragged;
use super::slideshow::show_of;
use super::*;
use crate::icon::Icon;
use crate::menu::Item as Entry;
use crate::whole::Step;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Move {
    One {
        from: Spot,
        to: Spot,
        copy: bool,
    },
    Keys {
        keys: Vec<u8>,
        by: (i32, i32),
        copy: bool,
    },
    /// To a free part of the strip.
    Room {
        from: Spot,
        place: (u32, u32),
        /// Where the left edge is held.
        left: f32,
        snap: bool,
        copy: bool,
    },
}

impl Move {
    fn is_copy(&self) -> bool {
        match self {
            Self::One { copy, .. } | Self::Keys { copy, .. } | Self::Room { copy, .. } => *copy,
        }
    }
}

impl Editor {
    /// The slideshow or block that a place belongs to.
    pub(super) fn group_of(&self, spot: &Spot) -> Option<String> {
        let page = self.document.page()?;
        let spots = std::slice::from_ref(spot);
        let show = show_of(page, spots).map(|show| show.id.clone());
        show.or_else(|| block_of(page, spots).map(|block| block.id.clone()))
    }

    /// Where everything comes from and goes to.
    fn ways(&self, step: &Move) -> Vec<(Spot, Spot)> {
        match step {
            Move::One { from, to, .. } => vec![(from.clone(), to.clone())],
            Move::Keys { keys, by, .. } => {
                let ways = keys.iter().filter_map(|key| {
                    let to = self.shape.key_beside(*key, by.0, by.1)?;
                    Some((Spot::Key(*key), Spot::Key(to)))
                });
                ways.collect()
            }
            Move::Room { from, place, .. } => {
                vec![(from.clone(), Spot::Gap(place.0 + place.1 / 2))]
            }
        }
    }

    /// The groups on both sides, without steps inside of one.
    fn groups_between(&self, step: &Move) -> Vec<String> {
        let mut groups = Vec::new();
        for (from, to) in self.ways(step) {
            let (from, to) = (self.group_of(&from), self.group_of(&to));
            if from == to {
                continue;
            }
            // A copy leaves the first place as it is, and cannot take away the whole other one.
            let to = to.filter(|_| !step.is_copy());
            for group in from.into_iter().chain(to) {
                if !groups.contains(&group) {
                    groups.push(group);
                }
            }
        }
        groups
    }

    /// The same step with everything in the groups, as far as it is possible.
    fn whole_step(&self, step: &Move) -> Option<Step> {
        let part = |spot: &Spot| {
            let group = self.group_of(spot);
            group.or_else(|| match spot {
                Spot::Widget(id) => Some(id.clone()),
                _ => None,
            })
        };
        let can = |step: &Step| self.document.can_move_whole(self.shape, step);
        let steps = match step {
            Move::One {
                from: Spot::Key(from),
                to: Spot::Key(to),
                copy,
            } => {
                let one = |from: u8, to: u8| Step::Keys {
                    keys: vec![from],
                    by: self.shape.distance(from, to),
                    copy: *copy,
                };
                // A key can go to where a larger slideshow was, when that one fits there.
                let back =
                    (!copy && self.group_of(&Spot::Key(*from)).is_none()).then(|| one(*to, *from));
                [Some(one(*from, *to)), back]
            }
            Move::Keys { keys, by, copy } => {
                let step = Step::Keys {
                    keys: keys.clone(),
                    by: *by,
                    copy: *copy,
                };
                [Some(step), None]
            }
            Move::One {
                from: Spot::Dial(from),
                to: Spot::Dial(to),
                copy,
            } => {
                let step = Step::Dial {
                    from: *from,
                    to: *to,
                    copy: *copy,
                };
                [Some(step), None]
            }
            Move::One {
                from,
                to,
                copy: false,
            } if from.place() == Place::Strip && to.place() == Place::Strip => {
                let step = part(from).zip(part(to));
                let step = step.map(|(one, other)| Step::Swap { one, other });
                [step, None]
            }
            Move::Room {
                from: from @ Spot::Widget(id),
                place,
                left,
                snap,
                copy,
            } => {
                let one = part(from)?;
                let other = self.group_of(&Spot::Gap(place.0 + place.1 / 2));
                match other.filter(|_| !copy) {
                    Some(other) => [Some(Step::Swap { one, other }), None],
                    None => {
                        let page = self.document.page()?;
                        let widget = page.strip.iter().find(|widget| widget.item.id == *id)?;
                        let start = page.show_at(widget.x).and_then(|show| show.strip);
                        let block = page.block_at(widget.x).and_then(|block| block.strip);
                        let start = start.or(block).map_or(widget.x, |part| part.x);
                        let step = Step::Strip {
                            id: one,
                            x: left.round() as i64 - i64::from(widget.x - start),
                            snap: *snap,
                            copy: *copy,
                        };
                        [Some(step), None]
                    }
                }
            }
            _ => [None, None],
        };
        steps.into_iter().flatten().find(can)
    }

    /// Asks only when both is possible.
    pub(super) fn ask_and_move(
        &mut self,
        step: Move,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let groups = self.groups_between(&step);
        if groups.is_empty() {
            return self.move_shown(&step, cx);
        }
        let whole = self.whole_step(&step);
        let ways = self.ways(&step);
        let shown = ways.iter().filter(|(from, _)| self.item(from).is_some());
        let shown = shown.count();
        let Some(whole) = whole else {
            if shown == 0 {
                let text = "There is no room for all of it there.";
                return self.tell_problem(text, cx);
            }
            return self.move_shown(&step, cx);
        };
        if shown == 0 {
            return self.move_whole(&whole, &ways, cx);
        }
        let this = cx.entity();
        let only = {
            let (this, step) = (this.clone(), step.clone());
            Entry::action(
                if ways.len() > 1 {
                    "Only the shown buttons"
                } else {
                    "Only the shown button"
                },
                move |_, cx| this.update(cx, |this, cx| this.move_shown(&step, cx)),
            )
            .icon(Icon::CursorClick)
        };
        let (name, icon) = self.words_of_groups(&groups);
        let all = Entry::action(name, move |_, cx| {
            this.update(cx, |this, cx| this.move_whole(&whole, &ways, cx));
        })
        .icon(icon);
        self.show_menu(vec![only, all], at, window, cx);
    }

    fn words_of_groups(&self, groups: &[String]) -> (String, Icon) {
        let show = |id: &String| self.document.show(id);
        let block = |id: &String| self.document.block(id);
        match groups {
            [one] if show(one).is_some() => {
                let count = show(one).map_or(0, |show| show.slides.len());
                let name = match count {
                    0 | 1 => "The whole slideshow".into(),
                    2 => "The slideshow with both slides".into(),
                    _ => format!("The slideshow with all {count} slides"),
                };
                (name, Icon::Slideshow)
            }
            [one] => {
                let branches = block(one).map_or(&[][..], |block| &block.branches);
                let count = branches.iter().filter(|b| b.when.is_some()).count();
                let name = match count {
                    0 | 1 => "Everything, with its condition".into(),
                    2 => "Everything, with both conditions".into(),
                    _ => format!("Everything, with all {count} conditions"),
                };
                (name, Icon::ArrowsSplit)
            }
            all if all.iter().all(|id| show(id).is_some()) => {
                ("The slideshows with all slides".into(), Icon::Slideshow)
            }
            all if all.iter().all(|id| block(id).is_some()) => {
                ("Everything, with all conditions".into(), Icon::ArrowsSplit)
            }
            _ => ("Everything, with slides and conditions".into(), Icon::Stack),
        }
    }

    /// Only the items that show right now.
    pub(super) fn move_shown(&mut self, step: &Move, cx: &mut Context<Self>) {
        match step {
            Move::One { from, to, copy } => self.move_to(from, to, *copy, cx),
            Move::Keys { keys, by, copy } => {
                let shape = self.shape;
                let moved = self
                    .document
                    .change_page(None, |page| spot::move_keys(page, shape, keys, *by, *copy));
                match moved.flatten() {
                    Some(keys) => {
                        self.selected = keys.into_iter().map(Spot::Key).collect();
                        self.changed(cx);
                    }
                    None if *by != (0, 0) => {
                        self.tell_problem("The selected keys do not all fit there.", cx);
                    }
                    None => {}
                }
            }
            Move::Room {
                from: Spot::Widget(id),
                place,
                copy: false,
                ..
            } => {
                if let Some(strip) = self.strip() {
                    self.document
                        .change_page(None, |page| strip::place(page, strip, id, *place));
                }
                self.selected = vec![Spot::Widget(id.clone())];
                self.changed(cx);
            }
            Move::Room {
                from, place, copy, ..
            } => self.drop_in_gap(&Dragged::Item(from.clone()), *place, *copy, cx),
        }
    }

    fn move_whole(&mut self, step: &Step, ways: &[(Spot, Spot)], cx: &mut Context<Self>) {
        if !self.document.move_whole(self.shape, step) {
            return self.tell_problem("There is no room for all of it there.", cx);
        }
        // Widgets keep their names, and other places are where they were dropped.
        let new = ways.iter().map(|(from, to)| match from {
            Spot::Widget(_) if self.item(from).is_some() => from.clone(),
            _ => to.clone(),
        });
        self.selected = new.collect();
        self.changed(cx);
    }

    /// A widget that fills its slideshow or block cannot move inside of it, so that one moves.
    pub(super) fn nudge_whole(&mut self, id: &str, by: i64, cx: &mut Context<Self>) -> bool {
        let spot = Spot::Widget(id.into());
        let part = self.document.page().and_then(|page| {
            let widget = page.strip.iter().find(|widget| widget.item.id == id)?;
            let show = page.show_at(widget.x).and_then(|show| show.strip);
            let part = show.or(page.block_at(widget.x).and_then(|block| block.strip))?;
            (part.width == widget.width).then_some(part)
        });
        let Some((part, group)) = part.zip(self.group_of(&spot)) else {
            return false;
        };
        let step = Step::Strip {
            id: group,
            x: i64::from(part.x) + by,
            snap: false,
            copy: false,
        };
        if self.document.move_whole(self.shape, &step) {
            self.changed(cx);
        }
        true
    }
}
