// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Snow and rain over the deck, with a clock that only moves when a test says so.

use usrdeck_core::sky::{Amount, ChosenHalf, Half, Kind, Snow, SnowWhen, Weather};

use super::signal::Still;
use super::*;

fn clock(time: &str) -> ZonedDateTime {
    time.parse().unwrap()
}

/// It rains, as the plugin says, until this time.
fn rain(until: &str) -> Weather {
    Weather {
        kind: Kind::Rain,
        amount: Amount::Little,
        until: clock(until).timestamp().as_second(),
    }
}

fn always() -> Snow {
    Snow {
        when: SnowWhen::Always,
        amount: Amount::Much,
        ..Snow::default()
    }
}

fn snowing(models: &str) -> Still {
    let mut still = Still::new(models);
    still.look(always(), 0);
    still
}

type Pictures = Vec<Option<RgbaImage>>;

impl Still {
    fn look(&mut self, snow: Snow, ms: u64) {
        self.daemon.settings.snow = snow;
        self.daemon.settings_of_sky_changed();
        let now = self.start + Duration::from_millis(ms);
        self.daemon.look_at_sky(now);
    }

    fn shown(&self) -> Pictures {
        let decks = self.decks.iter();
        let pictures = decks.flat_map(|deck| {
            let keys = (0..deck.deck_info().keys()).map(|key| deck.key(key));
            keys.chain([Some(deck.strip())])
        });
        pictures.collect()
    }

    fn falls(&self) -> bool {
        self.daemon.desk.fall.is_some()
    }

    /// Until the deck shows this.
    #[track_caller]
    fn shows(&mut self, ms: u64, wanted: &Pictures) {
        self.until(ms, |still| still.shown() == *wanted);
    }

    /// Goes on for a while in steps of 50 ms.
    fn go_on(&mut self, from: u64, to: u64) {
        for ms in (from..=to).step_by(50) {
            self.until(ms, |still| {
                // In standby, another desk has the screen.
                let desks = std::iter::once(&still.daemon.desk).chain(&still.daemon.others);
                let mut screens = desks.filter_map(|desk| desk.screen.as_ref());
                screens.all(|screen| !screen.is_busy())
            });
        }
    }
}

#[test]
fn it_ends_without_a_trace() {
    let mut still = Still::new("plus");
    still.go_on(0, 100);
    let clean = still.shown();
    still.look(always(), 100);
    still.go_on(100, 5000);
    assert!(still.falls());
    let snowy = still.shown();
    assert!(snowy != clean);
    still.go_on(5050, 5500);
    assert!(still.shown() != snowy);

    still.look(Snow::default(), 5500);
    still.go_on(5500, 5600);
    // It fades out first.
    assert!(still.falls());
    still.go_on(5650, 6900);
    assert!(!still.falls());
    still.shows(6900, &clean);
}

#[test]
fn it_makes_way_at_once_and_comes_back() {
    let mut still = Still::new("plus");
    // A menu closes by the real time.
    still.start = Instant::now();
    still.go_on(0, 100);
    let clean = still.shown();
    still.look(always(), 100);
    still.go_on(100, 3000);
    // Somebody holds a finger on the widget.
    let (x, y, long) = (400, 50, true);
    still.decks[0].input(Input::Tap { x, y, long });
    still.until(3000, |still| still.daemon.desk.menu.is_some());
    still.until(3000, |still| !still.falls());
    let keys = |pictures: &Pictures| pictures[..8].to_vec();
    still.until(3050, |still| keys(&still.shown()) == keys(&clean));
    still.daemon.desk.menu = None;
    still.until(3100, Still::falls);
    still.daemon.set_brightness(0);
    still.until(3200, |still| !still.falls());
    assert_eq!(
        still.daemon.show_fall(Kind::Snow).unwrap_err(),
        "the deck is dark"
    );
}

#[test]
fn nothing_falls_in_standby() {
    let mut still = snowing("plus");
    still.go_on(0, 2000);
    assert!(still.falls() && still.daemon.is_a_deck_awake());
    still.daemon.turn_standby(true).unwrap();
    still.go_on(2050, 4000);
    let is_one = |desk: &Desk| desk.is_for_standby() && desk.fall.is_none();
    let daemon = &still.daemon;
    assert!(is_one(&daemon.desk) || daemon.others.iter().any(is_one));
    assert!(!daemon.is_a_deck_awake());
    let problem = still.daemon.show_fall(Kind::Snow).unwrap_err();
    assert_eq!(problem, "the deck is in standby");
    let before = still.shown();
    still.go_on(4050, 5000);
    assert!(still.shown() == before, "something moved in standby");
    still.daemon.turn_standby(false).unwrap();
    assert!(still.daemon.is_a_deck_awake());
}

#[test]
fn a_try_ends_by_itself_and_leaves_what_falls_anyway() {
    let mut still = Still::new("plus");
    still.start = Instant::now();
    still.go_on(0, 50);
    still.daemon.show_fall(Kind::Rain).unwrap();
    still.go_on(100, 7500);
    assert!(still.falls());
    still.go_on(8500, 10_500);
    assert!(!still.falls());

    let mut still = snowing("plus");
    still.start = Instant::now();
    still.go_on(0, 50);
    still.daemon.show_fall(Kind::Snow).unwrap();
    still.go_on(8500, 11_000);
    assert!(still.falls());
}

#[test]
fn what_stays_on_a_deck_has_no_snow_on_it() {
    let mut still = Still::new("plus");
    still.go_on(0, 100);
    let clean = still.daemon.desk.pictures.clone();
    still.look(always(), 100);
    still.go_on(100, 3000);
    assert!(still.daemon.desk.pictures != clean);
    assert!(still.daemon.pictures_without_fall() == clean);
}

#[test]
fn it_snows_in_winter_and_real_weather_goes_first() {
    let mut still = Still::new("plus");
    let daemon = &mut still.daemon;
    daemon.settings.snow.when = SnowWhen::InWinter;
    let snow = Some((Kind::Snow, Amount::Medium));
    let berlin = |time: &str| clock(&format!("{time}+01[Europe/Berlin]"));
    let sydney = |time: &str| clock(&format!("{time}[Australia/Sydney]"));
    assert_eq!(daemon.falls(&berlin("2026-11-30T23:59:59")), None);
    assert_eq!(daemon.falls(&berlin("2026-12-01T00:00:00")), snow);
    assert_eq!(daemon.falls(&berlin("2026-12-31T23:59:59")), snow);
    assert_eq!(daemon.falls(&berlin("2027-01-01T00:00:00")), snow);
    assert_eq!(daemon.falls(&berlin("2027-03-01T00:00:00")), None);
    assert_eq!(daemon.falls(&sydney("2027-01-01T00:00:00")), None);
    assert_eq!(daemon.falls(&sydney("2027-07-01T00:00:00")), snow);
    assert_eq!(
        daemon.falls(&clock("2027-01-01T00:00[Asia/Singapore]")),
        None
    );
    assert_eq!(daemon.falls(&clock("2027-01-01T00:00[UTC]")), None);
    daemon.settings.snow.half = ChosenHalf::North;
    assert_eq!(daemon.falls(&clock("2027-01-01T00:00[UTC]")), snow);

    // The place in the plugin knows better than the time zone, and rain ends the snow.
    daemon.settings.snow.half = ChosenHalf::Auto;
    let until = "2027-01-01T13:30+01[Europe/Berlin]";
    daemon.sky_from("weather", Some(Half::North), Some(rain(until)));
    let noon = berlin("2027-01-01T12:00:00");
    assert_eq!(daemon.falls(&noon), Some((Kind::Rain, Amount::Little)));
    // Nobody has said for too long that it still rains.
    assert_eq!(daemon.falls(&berlin("2027-01-01T13:30:00")), snow);
    daemon.sky_from("weather", Some(Half::South), None);
    assert_eq!(daemon.falls(&noon), None);
    daemon.sky_from("weather", Some(Half::South), Some(rain(until)));
    daemon.forget_sky("other");
    assert!(
        daemon
            .falls(&noon)
            .is_some_and(|(kind, _)| kind == Kind::Rain)
    );
    // Without the plugin, its half does not count any more either.
    daemon.forget_sky("weather");
    assert_eq!(daemon.falls(&noon), snow);
}
