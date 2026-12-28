// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Standby, with a clock that only moves when a test says so.

use usrdeck_core::deck::DeckSettings;
use usrdeck_core::standby::{NEVER, Standby, StandbyShows};

use super::signal::Still;
use super::*;

const MINUTE: u64 = 60_000;
/// The digits, as `Plain` paints them, but dim.
const DIGITS: u8 = 5;

fn resting(models: &str, change: impl FnOnce(&mut Standby)) -> Still {
    let mut still = Still::new(models);
    let mut standby = Standby {
        on: true,
        minutes: 1,
        ..Standby::default()
    };
    change(&mut standby);
    still.save(|settings| settings.standby = standby);
    // Inputs count from the real time.
    still.start = Instant::now();
    still.heard.try_iter().for_each(drop);
    still
}

/// For standby: something on the first key and dial, and nothing on the others.
fn night() -> Profile {
    let mut page = on_keys(&[(0, "lamp")]);
    page.dials = [(0, item("dial", "fake/dial"))].into();
    Profile {
        id: "night".into(),
        ..profile(vec![page])
    }
}

fn with_profile(items_work: bool) -> Still {
    let mut still = resting("plus", |standby| {
        standby.shows = StandbyShows::Profile;
        standby.profile = Some("night".into());
        standby.items_work = items_work;
    });
    still.call(Call::SaveProfile(night()));
    still.until(MINUTE + 100, |still| {
        still.is_on() && still.key(0) == RED && still.key(4) == BLACK
    });
    still.heard.try_iter().for_each(drop);
    still
}

impl Still {
    fn call(&mut self, call: Call) {
        self.daemon.turn_to(0);
        self.daemon.answer(0, call).unwrap();
    }

    fn save(&mut self, change: impl FnOnce(&mut Settings)) {
        let mut settings = self.daemon.settings.clone();
        change(&mut settings);
        self.call(Call::SaveSettings(settings));
    }

    fn is_on(&self) -> bool {
        self.daemon.status(self.daemon.first()).standby
    }

    fn key(&self, key: u8) -> Rgba<u8> {
        self.decks[0]
            .key(key)
            .map_or(BLACK, |key| *key.get_pixel(50, 50))
    }

    fn middle(&self) -> u8 {
        self.decks[0].strip().get_pixel(400, 50)[0]
    }

    /// The page for normal use is on the deck.
    fn is_awake(&self) -> bool {
        !self.is_on() && self.key(0) == RED && self.key(4) == RED && self.middle() == 255
    }

    #[track_caller]
    fn wakes_by(&mut self, input: Input) {
        self.decks[0].input(input);
        self.until(100, Still::is_awake);
        self.until(100, |still| still.decks[0].brightness() == 70);
    }

    /// Everything that is no `Show`, `Hide` or `Away`.
    fn gestures(&self) -> Vec<ToProvider> {
        let is_gesture = |message: &ToProvider| {
            !matches!(
                message,
                ToProvider::Show { .. } | ToProvider::Hide { .. } | ToProvider::Away { .. }
            )
        };
        self.heard.try_iter().filter(is_gesture).collect()
    }
}

const TAP: Input = Input::Tap {
    x: 400,
    y: 50,
    long: false,
};

#[test]
fn it_is_off_until_somebody_wants_it() {
    let mut still = Still::new("plus");
    still.until(90 * MINUTE, |_| true);
    assert!(!still.is_on() && still.daemon.due_for_standby().is_none());
}

#[test]
fn a_deck_without_use_shows_a_dim_clock() {
    let mut still = resting("plus", |_| {});
    still.until(MINUTE - 1000, Still::is_awake);
    still.until(MINUTE + 100, |still| {
        still.is_on() && still.middle() == DIGITS && still.key(0) == BLACK && still.key(4) == BLACK
    });
    still.until(MINUTE + 100, |still| still.decks[0].brightness() == 15);
    // The normal page rests, and nothing of the standby is saved.
    let hidden = still.heard.try_iter().collect::<Vec<_>>();
    assert!(
        hidden
            .iter()
            .any(|one| matches!(one, ToProvider::Hide { item } if item == "first"))
    );
    let open = &still.daemon.state.decks["simulated"];
    assert_eq!((open.profile.as_str(), open.brightness), ("test", 70));
    // Nothing is due until the next minute.
    let desk = &still.daemon.others[0];
    assert!(desk.is_for_standby() && !desk.is_strip_outdated && desk.dirty_keys.is_empty());

    still.wakes_by(TAP);
    assert_eq!(still.gestures(), []);
}

#[test]
fn every_minute_the_clock_is_drawn_again() {
    let mut still = resting("plus", |_| {});
    still.until(MINUTE + 100, |still| still.middle() == DIGITS);
    let left = |still: &Still| {
        let strip = still.decks[0].strip();
        (0..800).find(|x| strip.get_pixel(*x, 50)[0] > 0)
    };
    let mut places = BTreeSet::new();
    for minute in 10..20 {
        let clock = format!("2026-05-04T14:{minute}+02[Europe/Berlin]");
        let old = left(&still);
        still
            .daemon
            .time_has_come(clock.parse().unwrap(), Instant::now());
        still.until(MINUTE + 100, |still| left(still) != old || minute == 10);
        places.insert(left(&still));
    }
    assert!(places.len() > 5, "{places:?}");
    assert!(still.daemon.has_clock() && !still.daemon.time.is_resting());
}

#[test]
fn without_a_strip_the_clock_is_on_the_keys_in_the_middle() {
    let mut still = resting("mk2", |_| {});
    let row = |still: &Still| (0..15).map(|key| still.key(key)[0]).collect::<Vec<_>>();
    still.until(MINUTE + 100, |still| {
        let row = row(still);
        // With AM and PM, hours like 7 leave the first key empty.
        let first = [DIGITS, 0].contains(&row[5]);
        first && row[6..10] == [DIGITS; 4] && row[..5] == [0; 5] && row[10..] == [0; 5]
    });
}

#[test]
fn black_is_black_and_dark() {
    let mut still = resting("plus", |standby| standby.shows = StandbyShows::Black);
    still.until(MINUTE + 100, |still| {
        still.is_on() && still.middle() == 0 && still.key(0) == BLACK
    });
    still.until(MINUTE + 100, |still| still.decks[0].brightness() == 0);
    assert!(!still.daemon.has_clock());
    still.daemon.settings.time_signal = usrdeck_core::signal::TimeSignal::Hour;
    let clock = "2026-05-04T14:59:53+02[Europe/Berlin]".parse().unwrap();
    still.daemon.announce(&clock, Instant::now());
    assert!(still.daemon.others[0].signal.is_none() && still.daemon.desk.signal.is_none());
    // A command changes only what is on now.
    still.call(Call::Command(Command::Brightness { value: 50 }));
    assert_eq!(still.decks[0].brightness(), 0);
    still.wakes_by(TAP);
}

#[test]
fn an_announcement_lies_over_the_clock() {
    let mut still = resting("plus", |_| {});
    still.until(MINUTE + 100, |still| still.middle() == DIGITS);
    still.daemon.settings.time_signal = usrdeck_core::signal::TimeSignal::Hour;
    let clock = "2026-05-04T14:59:53+02[Europe/Berlin]".parse().unwrap();
    still.daemon.announce(&clock, still.start);
    assert!(still.daemon.others[0].signal.is_some() && still.daemon.desk.signal.is_none());
}

#[test]
fn what_wakes_it_does_nothing_else() {
    let on = |still: &mut Still| {
        still.until(100, |_| true);
        still.call(Call::Command(Command::Standby { is_on: true }));
        still.until(100, |still| still.is_on() && still.middle() == DIGITS);
        still.heard.try_iter().for_each(drop);
    };
    let mut still = resting("plus", |standby| standby.on = false);
    on(&mut still);
    still.wakes_by(Input::KeyDown { key: 0 });
    still.decks[0].input(Input::KeyUp { key: 0 });
    still.until(100, |still| still.daemon.desk.keys.is_empty());
    assert_eq!(still.gestures(), []);

    // A turn, and the rest of it, also while the dial is down.
    on(&mut still);
    let turn = Input::DialTurn { dial: 1, steps: 1 };
    still.wakes_by(turn);
    still.decks[0].input(turn);
    on(&mut still);
    still.wakes_by(Input::DialDown { dial: 1 });
    std::thread::sleep(Duration::from_millis(550));
    still.decks[0].input(turn);
    still.decks[0].input(Input::DialUp { dial: 1 });
    still.until(100, |still| still.daemon.desk.dials.is_empty());
    assert_eq!(still.gestures(), []);
    // The next touch is a normal one.
    still.decks[0].input(turn);
    still.until(100, |still| !still.gestures().is_empty());
}

#[test]
fn use_puts_it_off() {
    let mut still = resting("plus", |_| {});
    still.decks[0].input(Input::KeyDown { key: 0 });
    still.until(MINUTE + 5000, |still| !still.daemon.desk.keys.is_empty());
    // Held all the time.
    assert!(!still.is_on());
    still.decks[0].input(Input::KeyUp { key: 0 });
    still.until(100, |still| still.daemon.desk.keys.is_empty());
    let after = |still: &Still| still.daemon.due_for_standby().unwrap() - still.start;
    assert!(after(&still) < Duration::from_secs(70));
    let old = still.daemon.due_for_standby();
    std::thread::sleep(Duration::from_millis(5));
    // By hand it counts, by an item it does not.
    still.daemon.command(Command::NextPage).unwrap();
    assert_eq!(still.daemon.due_for_standby(), old);
    still.call(Call::Command(Command::NextPage));
    assert!(still.daemon.due_for_standby() > old);
}

#[test]
fn a_call_wakes_it_and_keeps_it_awake() {
    let mut still = resting("plus", |_| {});
    still.until(MINUTE + 100, Still::is_on);
    still.daemon.wake_from("other", "first", 5);
    assert!(still.is_on());
    still.daemon.wake_from("fake", "first", 600);
    still.until(100, Still::is_awake);
    still.until(5 * MINUTE, |_| true);
    assert!(!still.is_on());
    still.daemon.wake_from("fake", "first", 0);
    still.until(8 * MINUTE, Still::is_on);
    still.daemon.flash_from("fake", "first", true, None);
    assert!(!still.is_on() && still.daemon.desk.flash.is_on());
    let error = still.daemon.turn_standby(true).unwrap_err();
    assert_eq!(error, "something else is over the deck");
}

#[test]
fn another_profile_only_shows_something() {
    let mut still = with_profile(false);
    still.wakes_by(Input::KeyDown { key: 0 });
    assert_eq!(still.gestures(), []);
    assert_eq!(still.daemon.status(still.daemon.first()).profile, "test");
}

#[test]
fn items_of_another_profile_can_work() {
    let mut still = with_profile(true);
    still.decks[0].input(Input::KeyDown { key: 0 });
    still.decks[0].input(Input::KeyUp { key: 0 });
    still.decks[0].input(Input::DialTurn { dial: 0, steps: 2 });
    let mut all = Vec::new();
    let begin = Instant::now();
    while all.len() < 3 && begin.elapsed() < PATIENCE {
        still.until(MINUTE + 100, |_| true);
        all.extend(still.gestures());
    }
    let item = |id: &str| format!("{id}~1001");
    assert_eq!(all[0], ToProvider::KeyDown { item: item("lamp") });
    assert_eq!(all[1], ToProvider::KeyUp { item: item("lamp") });
    assert!(matches!(&all[2], ToProvider::DialTurn { item: id, .. } if *id == item("dial")));
    assert!(still.is_on());
    // Brightness is only for now.
    still.daemon.turn_to(1000);
    still
        .daemon
        .command(Command::ChangeBrightness { by: 10 })
        .unwrap();
    still.until(MINUTE + 100, |still| still.decks[0].brightness() == 25);
    // An empty place wakes it.
    still.wakes_by(Input::KeyDown { key: 7 });
}

#[test]
fn an_item_there_can_open_a_profile_or_end_the_standby() {
    let mut still = with_profile(true);
    let to = |id: &str| Command::Profile { id: id.into() };
    still.daemon.turn_to(1000);
    still.daemon.command(to("night")).unwrap();
    assert!(still.is_on());
    still.daemon.turn_to(1000);
    still
        .daemon
        .command(Command::Standby { is_on: true })
        .unwrap();
    assert!(!still.is_on() && still.daemon.desk.number == 0);
    still
        .daemon
        .command(Command::Standby { is_on: true })
        .unwrap();
    still.daemon.turn_to(1000);
    still.daemon.command(to("night")).unwrap();
    still.daemon.turn_to(1000);
    still.daemon.command(to("test")).unwrap();
    assert!(!still.is_on());
    still.until(100, Still::is_awake);
}

#[test]
fn a_deleted_profile_leaves_the_clock() {
    let mut still = with_profile(true);
    still.call(Call::DeleteProfile { id: "night".into() });
    still.until(MINUTE + 100, |still| {
        still.is_on() && still.middle() == DIGITS
    });
    assert_eq!(still.daemon.status(still.daemon.first()).profile, "test");
}

#[test]
fn a_profile_by_hand_wakes_it() {
    let mut still = resting("plus", |_| {});
    still.call(Call::SaveProfile(night()));
    still.until(MINUTE + 100, Still::is_on);
    // A program does it behind the standby.
    still.daemon.turn_to(0);
    still
        .daemon
        .command(Command::Profile { id: "night".into() })
        .unwrap();
    assert!(still.is_on());
    still.call(Call::Command(Command::Profile { id: "test".into() }));
    still.until(100, Still::is_awake);
}

#[test]
fn each_deck_rests_on_its_own() {
    let mut still = resting("plus,mk2", |_| {});
    let second = still.daemon.in_order()[1].id.clone();
    still.save(|settings| {
        let standby = Some(Standby::default());
        let own = DeckSettings {
            standby,
            ..DeckSettings::default()
        };
        settings.decks.insert(second, own);
    });
    still.until(MINUTE + 100, |still| {
        still.is_on() && still.middle() == DIGITS
    });
    let states = |still: &Still| {
        let desks = still.daemon.in_order();
        desks
            .iter()
            .map(|desk| still.daemon.status(desk).standby)
            .collect::<Vec<_>>()
    };
    assert_eq!(states(&still), [true, false]);
    assert_eq!(still.daemon.decks(0).len(), 2);
    // The other one works, and does not wake the first.
    still.heard.try_iter().for_each(drop);
    still.decks[1].input(Input::KeyDown { key: 0 });
    still.until(MINUTE, |still| !still.gestures().is_empty());
    assert_eq!(states(&still), [true, false]);
    // It goes in standby, and the other one stays.
    still.decks[0].unplug();
    still.until(MINUTE, |still| still.daemon.in_order().len() == 1);
    assert_eq!(
        (states(&still), still.daemon.others.len()),
        (vec![false], 0)
    );
    still.decks[0].plug_in();
    still.until(100, |still| {
        still.daemon.in_order().len() == 2 && still.key(0) == RED
    });
    still.until(100, |still| still.decks[0].brightness() == 70);
}

#[test]
fn new_settings_count_at_once() {
    let mut still = resting("plus", |_| {});
    still.until(MINUTE + 100, Still::is_on);
    still.save(|settings| settings.standby.brightness = 90);
    assert!(still.is_on());
    // Never brighter than in normal use.
    still.until(100, |still| still.decks[0].brightness() == 70);
    still.save(|settings| settings.standby.on = false);
    still.until(100, Still::is_awake);
}

/// `USRDECK_PREVIEW=folder cargo test -p usrdeckd -- --ignored standby`
#[test]
#[ignore = "writes pictures of the clock for somebody to look at"]
fn pictures() {
    let Some(folder) = std::env::var_os("USRDECK_PREVIEW").map(PathBuf::from) else {
        return;
    };
    for model in ["plus", "mk2", "xl", "mini", "neo"] {
        let mut still = resting(model, |_| {});
        still.daemon.painter = Box::new(crate::parts::Pixels::new());
        still.until(MINUTE + 100, Still::is_on);
        for time in ["22:05", "22:06", "08:47"] {
            let clock = format!("2026-12-27T{time}+01[Europe/Berlin]");
            let clock = clock.parse().unwrap();
            still.daemon.time_has_come(clock, Instant::now());
            still.until(MINUTE + 100, |_| true);
            std::thread::sleep(Duration::from_millis(50));
            let deck = &still.decks[0];
            let info = deck.deck_info();
            let (side, gap) = (info.key_size, 16);
            let (width, height) = info.strip.unwrap_or_default();
            let keys = u32::from(info.columns) * (side + gap);
            let wide = keys.max(width);
            let rows = u32::from(info.rows) * (side + gap);
            let gray = Rgba([70, 70, 85, 255]);
            let mut sheet = RgbaImage::from_pixel(wide, rows + height, gray);
            for key in 0..info.columns * info.rows {
                let (row, column) = (key / info.columns, key % info.columns);
                let place = |at: u8| i64::from(at) * i64::from(side + gap) + i64::from(gap / 2);
                let left = i64::from((wide - keys) / 2);
                if let Some(key) = deck.key(key) {
                    imageops::replace(&mut sheet, &key, left + place(column), place(row));
                }
            }
            if height > 0 {
                imageops::replace(&mut sheet, &deck.strip(), 0, rows.into());
            }
            let name = format!("standby-{model}-{}.png", time.replace(':', ""));
            sheet.save(folder.join(name)).unwrap();
        }
    }
}

#[test]
fn only_by_button_starts_never_by_itself() {
    let mut still = resting("plus", |standby| {
        standby.minutes = NEVER;
        standby.shows = StandbyShows::Black;
    });
    assert!(still.daemon.due_for_standby().is_none());
    still.daemon.turn_to(0);
    still.daemon.turn_standby(true).unwrap();
    still.until(100, |still| {
        still.is_on() && still.key(0) == BLACK && still.decks[0].brightness() == 0
    });
    still.wakes_by(Input::KeyDown { key: 0 });
    assert!(still.daemon.due_for_standby().is_none());
}
