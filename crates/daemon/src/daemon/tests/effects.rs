// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Effects of presses, turns and touches, with a clock that only moves when a test says so.

use usrdeck_core::effect::Effect;
use usrdeck_core::signal::TimeSignal;

use super::signal::Still;
use super::*;

/// The items are red, and the light is green.
fn with(effect: Effect) -> Still {
    let mut still = Still::new("plus");
    let settings = &mut still.daemon.settings;
    (settings.key_effect, settings.dial_effect) = (effect, effect);
    settings.effect_color = Some("#00ff00".into());
    let is_red = |still: &Still| *still.decks[0].strip().get_pixel(400, 50) == RED;
    still.until(0, is_red);
    still
}

/// The most light in these columns.
fn green(picture: &RgbaImage, columns: std::ops::Range<u32>) -> u8 {
    let pixels = columns.flat_map(|x| (0..picture.height()).map(move |y| (x, y)));
    let light = pixels.map(|(x, y)| picture.get_pixel(x, y)[1]);
    light.max().unwrap_or_default()
}

impl Still {
    fn begin(&mut self, ms: u64, input: Input) {
        let now = self.start + Duration::from_millis(ms);
        self.daemon.begin_effect(input, now);
        // Somebody has it down, without a message to an action.
        let held = Held::new(Vec::new(), None);
        match input {
            Input::KeyDown { key } => self.daemon.desk.keys.insert(key, held),
            Input::DialDown { dial } => self.daemon.desk.dials.insert(dial, held),
            _ => None,
        };
    }

    fn let_go(&mut self) {
        self.daemon.desk.keys.clear();
        self.daemon.desk.dials.clear();
    }

    fn on_strip(&self, columns: std::ops::Range<u32>) -> u8 {
        green(&self.decks[0].strip(), columns)
    }

    fn on_key(&self, key: u8) -> u8 {
        green(&self.decks[0].key(key).unwrap(), 0..120)
    }

    fn moves(&self, ms: u64) -> bool {
        self.daemon
            .is_moving(self.start + Duration::from_millis(ms))
    }

    fn change_key(&mut self, key: u8, effect: Effect) {
        let item = self.daemon.desk.now.keys.get_mut(&key).unwrap();
        item.look.effect = Some(effect);
        item.look.accent = Some("#0000ff".into());
    }
}

#[test]
fn a_key_lights_up_while_it_is_held() {
    let mut still = with(Effect::Glow);
    still.begin(0, Input::KeyDown { key: 0 });
    // The first picture shows it already.
    still.until(0, |still| still.on_key(0) > 50);
    still.until(80, |still| still.on_key(0) > 200);
    assert_eq!(still.on_key(4), 0);
    // Then it rests, and costs nothing.
    still.until(500, |still| !still.moves(500));
    assert!(still.on_key(0) > 200);
    still.let_go();
    still.until(1000, |still| still.moves(1000));
    still.until(1200, |still| (20..200).contains(&still.on_key(0)));
    still.until(1400, |still| still.on_key(0) == 0);
    assert!(!still.moves(1400));
}

#[test]
fn a_dial_has_its_own_part_of_the_strip() {
    let mut still = with(Effect::Ripple);
    still.begin(0, Input::DialTurn { dial: 1, steps: 2 });
    still.until(60, |still| still.on_strip(200..400) > 60);
    assert_eq!((still.on_strip(0..200), still.on_strip(400..800)), (0, 0));
    // Another dial at the same time.
    still.begin(100, Input::DialDown { dial: 3 });
    still.until(180, |still| still.on_strip(600..800) > 60);
    still.until(700, |still| still.on_strip(200..400) == 0);
    assert!(still.on_strip(600..800) > 60 && !still.moves(700));
    still.let_go();
    still.until(800, |still| still.moves(800));
    still.until(1200, |still| still.on_strip(0..800) == 0);
    assert!(!still.moves(1200));
}

#[test]
fn a_finger_leaves_a_trace() {
    let mut still = with(Effect::Sparks);
    let (from, to) = ((700, 50), (100, 50));
    still.begin(0, Input::Swipe { from, to });
    still.until(80, |still| still.on_strip(500..720) > 60);
    assert_eq!(still.on_strip(0..90), 0);
    still.until(400, |still| still.on_strip(0..800) == 0);
}

#[test]
fn items_choose_for_themselves() {
    let mut still = with(Effect::Glow);
    still.change_key(0, Effect::Off);
    still.begin(0, Input::KeyDown { key: 0 });
    still.daemon.settings.key_effect = Effect::Off;
    still.begin(0, Input::KeyDown { key: 4 });
    assert!(still.daemon.desk.effects.is_empty());
    still.let_go();
    // In the accent color of the item.
    still.daemon.settings.effect_color = None;
    still.change_key(4, Effect::Glow);
    still.begin(0, Input::KeyDown { key: 4 });
    still.until(80, |still| {
        let key = still.decks[0].key(4).unwrap();
        key.pixels().any(|pixel| pixel[2] > 200) && still.on_key(4) == 0
    });
}

#[test]
fn it_stays_away_from_what_lies_over_the_deck() {
    let mut still = with(Effect::Glow);
    still.daemon.settings.time_signal = TimeSignal::Hour;
    // The time is there.
    still.announce("12:59:53", 0);
    still.begin(0, Input::DialDown { dial: 0 });
    assert!(still.daemon.desk.effects.is_empty());
    // A key is not below it.
    still.begin(0, Input::KeyDown { key: 0 });
    assert!(!still.daemon.desk.effects.is_empty());
    still.let_go();
    still.until(0, |_| true);
    still.until(1000, |still| still.daemon.desk.effects.is_empty());
    still.until(15_000, |still| still.daemon.desk.signal.is_none());
    // It goes when something comes.
    still.begin(20_000, Input::DialDown { dial: 0 });
    still.until(20_100, |still| still.on_strip(0..200) > 200);
    still.announce("13:59:53", 20_100);
    still.until(20_100, |still| still.daemon.desk.effects.is_empty());
}

#[test]
fn the_action_still_hears_of_it() {
    let mut still = with(Effect::Push);
    still.heard.try_iter().for_each(drop);
    still.decks[0].input(Input::KeyDown { key: 0 });
    still.until(0, |still| !still.daemon.desk.effects.is_empty());
    let first = still.heard.recv_timeout(PATIENCE).unwrap();
    assert!(matches!(first, ToProvider::KeyDown { .. }), "{first:?}");
}
