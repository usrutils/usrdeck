// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Presses that go to the next slide of a slideshow. With `Show::runs` it is a toggle: they also
//! run the action that is shown.

use usrdeck_core::show::Runs;

use super::*;

/// Held this long, a toggle changes without its action. Actions take the same time for a reset.
const LONG: Duration = Duration::from_millis(600);

/// What the end of a press does, or a long one before that.
pub(super) struct Flip {
    show: String,
    /// These get the press when it ends. They did not hear of it before.
    pub(super) items: Vec<String>,
    /// It is a long press then.
    long: Option<Instant>,
}

impl Flip {
    pub(super) fn due(&self) -> Option<Instant> {
        self.long
    }
}

impl Daemon {
    /// A key or dial goes down that changes this slideshow. `items` would get the press.
    /// `is_late`: a turn may come first.
    pub(super) fn flip_press(
        &mut self,
        show: &str,
        items: Vec<String>,
        is_late: bool,
        held: Held,
    ) -> (Held, Vec<String>) {
        let runs = self.desk.base.show(show).map(|show| show.runs);
        let flip = |items, long| {
            let show = show.to_owned();
            Some(Flip { show, items, long })
        };
        let (flip, items) = match runs.unwrap_or_default() {
            Runs::No => (flip(vec![], None).filter(|_| is_late), vec![]),
            Runs::Short => (flip(items, Some(Instant::now() + LONG)), vec![]),
            Runs::Held if is_late => (flip(items, None), vec![]),
            Runs::Held => (flip(vec![], None), items),
        };
        let held = Held {
            flip,
            is_late,
            items: items.clone(),
            ..held
        };
        (held, items)
    }

    /// The press has ended. `None` for the dial means that it was a key.
    pub(super) fn end_flip(&mut self, flip: Flip, held: &Held, dial: Option<u8>) {
        // The page of a long press can be gone by now.
        if self.desk.base.show(&flip.show).is_none() {
            return;
        }
        for item in flip.items {
            let (down, up) = match dial.or(held.as_dial) {
                Some(dial) => {
                    let down = ToProvider::DialDown {
                        item: item.clone(),
                        dial,
                    };
                    let up = ToProvider::DialUp {
                        item: item.clone(),
                        dial,
                    };
                    (down, up)
                }
                None => {
                    let down = ToProvider::KeyDown { item: item.clone() };
                    (down, held.key_up(&item))
                }
            };
            self.send(&item, down);
            self.send(&item, up);
        }
        self.change_by_hand(&flip.show);
    }

    /// A short tap on the strip. True: nothing else gets it.
    pub(super) fn flip_tap(&mut self, x: u32, y: u32, long: bool) -> bool {
        let Some(show) = self.show_tapped(x) else {
            return false;
        };
        let runs = self.desk.base.show(&show).map(|show| show.runs);
        let runs = runs.unwrap_or_default();
        if long && runs != Runs::Short {
            return false;
        }
        if !long
            && !runs.is_no()
            && let Some((item, start, _)) = self.widget_at(x)
        {
            self.tap(&item, (x - start, y), false);
        }
        self.change_by_hand(&show);
        true
    }

    pub(super) fn due_for_flips(&self) -> Option<Instant> {
        let held = self.desk.keys.values().chain(self.desk.dials.values());
        held.filter_map(|held| held.flip.as_ref()?.due()).min()
    }

    /// At once, so that somebody who holds it sees that it is enough.
    pub(super) fn do_what_is_due_for_flips(&mut self, now: Instant) {
        let desk = &mut self.desk;
        let held = desk.keys.values_mut().chain(desk.dials.values_mut());
        let ended = held.filter_map(|held| {
            held.flip
                .take_if(|flip| flip.due().is_some_and(|due| due <= now))
        });
        for flip in ended.collect::<Vec<_>>() {
            self.change_by_hand(&flip.show);
        }
    }
}
