// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Shows on the deck where somebody presses, turns or touches it. The action does not wait for it.

use usrdeck_core::effect::Effect;
use usrdeck_render::effects::{Motion, Press, Stroke, Style, press_key, touch, use_dial};

use super::*;

/// More touches at once are no fingers.
const MOST_TOUCHES: usize = 4;
/// An effect begins as if the input came this much earlier. The picture that is drawn at once
/// already shows some light then, and not only the next one.
const AHEAD: Duration = Duration::from_millis(25);

/// All of one deck. Empty while nobody uses it.
#[derive(Default)]
pub(super) struct Effects {
    keys: BTreeMap<u8, (Style, Press)>,
    dials: BTreeMap<u8, Dial>,
    touches: Vec<(Style, Stroke)>,
    /// The strip and keys that still show something that is over.
    leftovers: Vec<Part>,
    /// When the deck got the last picture with them.
    drawn: Option<Instant>,
}

struct Dial {
    style: Style,
    press: Option<Press>,
    motion: Option<Motion>,
}

impl Effects {
    pub(super) fn is_empty(&self) -> bool {
        self.keys.is_empty() && self.dials.is_empty() && self.touches.is_empty()
    }

    fn is_on_strip(&self) -> bool {
        !self.dials.is_empty() || !self.touches.is_empty()
    }

    /// Whether this press looks different now than in the last picture.
    fn moves(&self, press: &Press) -> bool {
        !press.is_held() || self.drawn.is_none_or(|drawn| drawn < press.rests())
    }

    fn is_strip_moving(&self) -> bool {
        let is_moving = |dial: &Dial| {
            dial.motion.is_some() || dial.press.as_ref().is_some_and(|press| self.moves(press))
        };
        !self.touches.is_empty() || self.dials.values().any(is_moving)
    }

    /// What needs a new picture.
    fn moving(&self) -> impl Iterator<Item = Part> {
        let keys = self.keys.iter().filter(|(_, (_, press))| self.moves(press));
        let keys = keys.map(|(key, _)| Part::Key(*key));
        let strip = self.is_strip_moving().then_some(Part::Strip);
        keys.chain(strip).chain(self.leftovers.iter().copied())
    }
}

/// The columns of the strip above a dial.
fn above(dial: u8, deck: &DeckInfo) -> (u32, u32) {
    let (width, _) = deck.strip.unwrap_or_default();
    let count = u32::from(deck.dials.max(1));
    let start = |dial: u32| width * dial / count;
    let dial = u32::from(dial);
    (start(dial), start(dial + 1) - start(dial))
}

impl Daemon {
    /// The effect for what somebody uses: its own, or the one of the settings. None: there is none.
    fn effect_of(&self, item: Option<String>, usual: Effect) -> Option<Style> {
        let look = item.and_then(|item| self.desk.now.find(&item).map(|item| item.look.clone()));
        let look = look.unwrap_or_default();
        let effect = look.effect.unwrap_or(usual);
        if effect == Effect::Off {
            return None;
        }
        let color = self.settings.effect_color.clone();
        let color = color.unwrap_or_else(|| self.accent_and_font(&look).0);
        let color = super::flash::parse(&color).unwrap_or([255; 3]);
        Some(Style { effect, color })
    }

    /// Something else lies over this part.
    fn is_covered(&self, part: Part) -> bool {
        let desk = &self.desk;
        let has_panel = match part {
            Part::Strip => desk.panel.is_some() || desk.menu.is_some(),
            Part::Key(_) => self.has_panel_keys(),
        };
        has_panel || desk.flash.is_on() || self.has_signal_on(part)
    }

    /// Before the items hear of the input, which can change the page.
    pub(super) fn begin_effect(&mut self, input: Input, now: Instant) {
        let part = match input {
            Input::KeyDown { key } => Part::Key(key),
            // The time tells when these are over, see `do_what_is_due_for_effects`.
            Input::KeyUp { .. } | Input::DialUp { .. } => return,
            _ => Part::Strip,
        };
        let (keys, dials) = (self.settings.key_effect, self.settings.dial_effect);
        if self.is_covered(part) {
            return;
        }
        let now = now.checked_sub(AHEAD).unwrap_or(now);
        match input {
            Input::KeyDown { key } if !self.desk.keys.contains_key(&key) => {
                let item = self.desk.now.keys.get(&key).map(|item| item.id.clone());
                if let Some(style) = self.effect_of(item, keys) {
                    let one = self.desk.effects.keys.entry(key);
                    let one = one
                        .and_modify(|(_, press)| press.again(now))
                        .or_insert_with(|| (style, Press::new(now)));
                    one.0 = style;
                }
            }
            Input::DialDown { dial } if !self.desk.dials.contains_key(&dial) => {
                if let Some(style) = self.effect_of(self.dial_item(dial), dials) {
                    let dial = self.desk.effects.dial(dial, style);
                    match &mut dial.press {
                        Some(press) => press.again(now),
                        None => dial.press = Some(Press::new(now)),
                    }
                }
            }
            Input::DialTurn { dial, steps } if steps != 0 => {
                if let Some(style) = self.effect_of(self.dial_item(dial), dials) {
                    let dial = self.desk.effects.dial(dial, style);
                    match &mut dial.motion {
                        Some(motion) => motion.turn(steps, now),
                        None => dial.motion = Some(Motion::new(steps, now)),
                    }
                }
            }
            Input::Tap { x, y, .. } => self.begin_touch((x, y), (x, y), dials, now),
            Input::Swipe { from, to } => self.begin_touch(from, to, dials, now),
            _ => {}
        }
    }

    fn begin_touch(&mut self, from: (u32, u32), to: (u32, u32), usual: Effect, now: Instant) {
        let item = self.widget_at(from.0).map(|(item, ..)| item);
        if let Some(style) = self.effect_of(item, usual) {
            let touches = &mut self.desk.effects.touches;
            let old = (touches.len() + 1).saturating_sub(MOST_TOUCHES);
            touches.drain(..old);
            touches.push((style, Stroke::new(from, to, now)));
        }
    }

    pub(super) fn do_what_is_due_for_effects(&mut self, now: Instant) {
        if self.desk.effects.is_empty() {
            return;
        }
        let covered: Vec<Part> = self
            .desk
            .effects
            .keys
            .keys()
            .map(|key| Part::Key(*key))
            .chain([Part::Strip])
            .filter(|part| self.is_covered(*part))
            .collect();
        let desk = &mut self.desk;
        let effects = &mut desk.effects;
        let mut leftovers = Vec::new();
        effects.keys.retain(|key, (_, press)| {
            // Also when it was let go by the end of a connection.
            if press.is_held() && !desk.keys.contains_key(key) {
                press.release(now);
            }
            let part = Part::Key(*key);
            let stays = !press.is_over(now) && !covered.contains(&part);
            if !stays {
                leftovers.push(part);
            }
            stays
        });
        let was_on_strip = effects.is_on_strip();
        if covered.contains(&Part::Strip) {
            effects.dials.clear();
            effects.touches.clear();
        }
        effects.dials.retain(|number, dial| {
            if let Some(press) = &mut dial.press
                && press.is_held()
                && !desk.dials.contains_key(number)
            {
                press.release(now);
            }
            dial.press.take_if(|press| press.is_over(now));
            dial.motion.take_if(|motion| motion.is_over(now));
            dial.press.is_some() || dial.motion.is_some()
        });
        effects.touches.retain(|(_, stroke)| !stroke.is_over(now));
        if was_on_strip && !effects.is_on_strip() {
            leftovers.push(Part::Strip);
        }
        effects.leftovers.extend(leftovers);
    }

    pub(super) fn are_effects_moving(&self) -> bool {
        self.desk.effects.moving().next().is_some()
    }

    pub(super) fn redraw_below_effects(&mut self, now: Instant) {
        let parts: Vec<Part> = self.desk.effects.moving().collect();
        for part in parts {
            self.redraw(part);
        }
        self.desk.effects.leftovers.clear();
        self.desk.effects.drawn = Some(now);
    }

    pub(super) fn lay_effects_over(&self, part: Part, picture: &mut RgbaImage, now: Instant) {
        let effects = &self.desk.effects;
        if effects.is_empty() || self.is_covered(part) {
            return;
        }
        match part {
            Part::Key(key) => {
                if let Some((style, press)) = effects.keys.get(&key) {
                    press_key(picture, *style, press, now);
                }
            }
            Part::Strip => {
                let deck = self.layout_deck();
                for (number, dial) in &effects.dials {
                    let (press, motion) = (dial.press.as_ref(), dial.motion.as_ref());
                    let place = above(*number, &deck);
                    use_dial(picture, place, dial.style, press, motion, now);
                }
                for (style, stroke) in &effects.touches {
                    touch(picture, *style, stroke, now);
                }
            }
        }
    }
}

impl Effects {
    fn dial(&mut self, dial: u8, style: Style) -> &mut Dial {
        let dial = self.dials.entry(dial).or_insert(Dial {
            style,
            press: None,
            motion: None,
        });
        dial.style = style;
        dial
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dials_share_the_strip() {
        let mut deck = Simulated::info();
        let parts = |deck: &DeckInfo| -> Vec<(u32, u32)> {
            (0..deck.dials).map(|dial| above(dial, deck)).collect()
        };
        let expected = [(0, 200), (200, 200), (400, 200), (600, 200)];
        assert_eq!(parts(&deck), expected);
        (deck.strip, deck.dials) = (Some((100, 10)), 3);
        assert_eq!(parts(&deck), [(0, 33), (33, 33), (66, 34)]);
    }
}
