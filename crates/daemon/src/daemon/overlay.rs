// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What lies over the finished picture of a key or the strip for a moment: first snow or rain,
//! then the effects of what somebody does, and over them the time. None of it gets any input.

use super::signal::Signal;
use super::*;

impl Daemon {
    pub(super) fn due_for_overlay(&self) -> Option<Instant> {
        let signal = self.desk.signal.as_ref().and_then(Signal::due);
        signal.into_iter().chain(self.due_for_fall()).min()
    }

    pub(super) fn is_overlay_moving(&self, now: Instant) -> bool {
        self.is_signal_moving(now) || self.are_effects_moving()
    }

    pub(super) fn do_what_is_due_for_overlay(&mut self, now: Instant) {
        self.do_what_is_due_for_fall(now);
        self.do_what_is_due_for_signal(now);
        self.do_what_is_due_for_effects(now);
    }

    /// Puts together again what is below something that moves.
    pub(super) fn redraw_below_overlay(&mut self, now: Instant) {
        if self.is_signal_moving(now) {
            self.redraw_below_signal();
        }
        self.redraw_below_effects(now);
    }

    pub(super) fn redraw(&mut self, part: Part) {
        match part {
            Part::Strip => self.desk.is_strip_outdated = true,
            Part::Key(key) => {
                self.desk.dirty_keys.insert(key);
            }
        }
    }

    pub(super) fn lay_overlay_over(&mut self, part: Part, picture: &mut RgbaImage, now: Instant) {
        self.lay_fall_over(part, picture);
        self.lay_effects_over(part, picture, now);
        self.lay_signal_over(part, picture, now);
    }
}
