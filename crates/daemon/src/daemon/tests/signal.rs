// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Announcements of the time, with a clock that only moves when a test says so.

use usrdeck_core::signal::TimeSignal;

use super::*;

/// A daemon without its thread.
pub(super) struct Still {
    pub(super) daemon: Daemon,
    pub(super) inbox: Receiver<Event>,
    pub(super) heard: Receiver<ToProvider>,
    pub(super) outbox: Outbox,
    pub(super) decks: Vec<Simulated>,
    pub(super) start: Instant,
    _folder: Folder,
}

impl Still {
    pub(super) fn new(models: &str) -> Self {
        let mut page = on_keys(&[(0, "first"), (4, "last")]);
        page.strip = with_menu().pages.remove(0).strip;
        page.strip.truncate(1);
        (page.strip[0].x, page.strip[0].width) = (0, 800);
        let folder = Folder::new();
        let profiles = folder.0.join("profiles");
        fs::create_dir_all(&profiles).unwrap();
        let text = serde_json::to_string(&profile(vec![page])).unwrap();
        fs::write(profiles.join("test.json"), text).unwrap();
        let (events, inbox) = sync_channel(256);
        let decks = Simulated::several(models).unwrap();
        let sender = events.clone();
        let finder = Decks::start(decks.clone(), move |event| {
            let _ = sender.send(Event::Deck(event));
        });
        let sender = events.clone();
        let (mailbox, outbox) = Mailbox::start(move || {
            let _ = sender.send(Event::Mail);
        })
        .unwrap();
        let (sender, heard) = channel();
        let provider = Fake {
            outbox: outbox.clone(),
            heard: sender,
        };
        let paths = Paths {
            profiles,
            state: folder.0.join("state.json"),
            settings: folder.0.join("settings.json"),
            stats: folder.0.join("stats"),
            grants: folder.0.join("grants.json"),
            pictures: None,
        };
        let (painter, plugins) = (Box::new(Plain), Box::new(NoPlugins));
        let daemon = Daemon::new(paths, events, mailbox, finder, painter, plugins, None);
        let mut daemon = daemon.unwrap();
        daemon.add_providers(vec![Box::new(provider)], false);
        let mut still = Self {
            daemon,
            inbox,
            heard,
            outbox,
            decks,
            start: Instant::now() + Duration::from_secs(1000),
            _folder: folder,
        };
        still.until(0, |still| {
            let key = |deck: &Simulated| deck.key(0);
            let is_red = |deck| key(deck).is_some_and(|key| *key.get_pixel(20, 20) == RED);
            still.decks.iter().all(is_red)
        });
        still
    }

    /// Works at this time until something is true.
    #[track_caller]
    pub(super) fn until(&mut self, ms: u64, what: impl Fn(&Self) -> bool) {
        let begin = Instant::now();
        loop {
            while let Ok(event) = self.inbox.try_recv() {
                self.daemon.handle(event);
            }
            let now = self.start + Duration::from_millis(ms);
            self.daemon.on_all(|daemon| {
                daemon.desk.next_paint = now;
                daemon.desk.board.look_again(now);
                daemon.do_what_is_due_here(now);
            });
            self.daemon.do_what_is_due_for_routines(now);
            if what(self) {
                return;
            }
            assert!(begin.elapsed() < PATIENCE, "not at {ms} ms");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// The clock shows this at `ms`.
    pub(super) fn announce(&mut self, time: &str, ms: u64) {
        let clock = format!("2026-05-04T{time}+02[Europe/Berlin]");
        let now = self.start + Duration::from_millis(ms);
        self.daemon.announce(&clock.parse().unwrap(), now);
    }

    fn strip(&self) -> u8 {
        self.decks[0].strip().get_pixel(400, 50)[0]
    }

    fn has_signal(&self) -> bool {
        self.daemon.desk.signal.is_some()
    }

    fn is_moving(&self, ms: u64) -> bool {
        self.daemon
            .is_moving(self.start + Duration::from_millis(ms))
    }
}

fn hourly(models: &str) -> Still {
    let mut still = Still::new(models);
    still.daemon.settings.time_signal = TimeSignal::Hour;
    still
}

fn tap(long: bool) -> Input {
    let (x, y) = (400, 50);
    Input::Tap { x, y, long }
}

#[test]
fn the_time_comes_before_the_hour_and_goes_after_it() {
    let mut still = hourly("plus");
    still.until(0, |still| still.strip() == 255);
    still.announce("14:59:53", 0);
    still.until(300, |still| (100..180).contains(&still.strip()));
    still.until(600, |still| still.strip() < 40);
    // It covers nothing for the fingers.
    still.heard.try_iter().for_each(drop);
    still.decks[0].input(tap(false));
    still.until(1000, |still| {
        let mut heard = still.heard.try_iter();
        heard.any(|message| matches!(message, ToProvider::Tap { x: 400, .. }))
    });
    still.until(1000, |still| !still.is_moving(1000));
    // The digits change exactly at the hour.
    assert!(!still.is_moving(6999) && still.is_moving(7000));
    still.until(8900, |still| still.strip() < 40);
    // Another alarm changes nothing, as after a small change of the clock.
    still.announce("15:00:01.9", 8900);
    still.until(9300, |still| (100..180).contains(&still.strip()));
    still.until(9600, |still| still.strip() == 255);
    assert!(!still.has_signal());
}

#[test]
fn it_can_come_earlier_and_stay_longer() {
    let mut still = hourly("plus");
    still.daemon.settings.time_signal_before = 30;
    still.daemon.settings.time_signal_after = 10;
    still.until(0, |still| still.strip() == 255);
    still.announce("14:59:53", 0);
    assert!(!still.has_signal());
    still.announce("14:59:30", 0);
    still.until(1000, |still| still.strip() < 40);
    still.until(1000, |still| !still.is_moving(1000));
    assert!(!still.is_moving(29_999) && still.is_moving(30_000));
    still.until(39_900, |still| still.strip() < 40);
    still.until(40_600, |still| still.strip() == 255);
    assert!(!still.has_signal());
}

#[test]
fn it_is_left_out_or_goes_when_it_would_disturb() {
    let mut still = hourly("plus");
    still.until(0, |still| still.strip() == 255);
    still.daemon.set_brightness(0);
    still.announce("14:59:53", 0);
    assert!(!still.has_signal());
    assert_eq!(still.daemon.show_time().unwrap_err(), "the deck is dark");
    still.daemon.set_brightness(50);
    // Nobody wants a quarter.
    still.announce("14:44:53", 0);
    // Awake a moment too late.
    still.announce("14:59:56", 0);
    assert!(!still.has_signal());

    still.announce("14:59:53", 0);
    still.until(1000, |still| still.strip() < 40);
    // Somebody holds a finger on the widget.
    still.decks[0].input(tap(true));
    still.until(1100, |still| still.daemon.desk.menu.is_some());
    still.until(1100, |still| !still.has_signal());

    // The computer slept, or somebody set the clock.
    still.daemon.desk.menu = None;
    still.announce("15:59:53", 2000);
    assert!(still.has_signal());
    still.announce("17:20:00", 3000);
    assert!(!still.has_signal());
}

#[test]
fn without_a_strip_it_is_on_the_key_at_the_top_right() {
    let mut still = hourly("mk2,plus");
    let red = |still: &Still, key| {
        // There is no picture before the first one is drawn.
        let picture = still.decks[0].key(key);
        picture.map_or(0, |picture| picture.get_pixel(30, 30)[0])
    };
    let strip = |still: &Still| still.decks[1].strip().get_pixel(400, 50)[0];
    still.until(0, |still| red(still, 4) == 255 && strip(still) == 255);
    still.announce("14:59:53", 0);
    still.until(1000, |still| red(still, 4) < 40 && strip(still) < 40);
    assert_eq!(red(&still, 0), 255);
    still.until(9600, |still| red(still, 4) == 255);
}

#[test]
fn it_can_be_tried_while_it_is_off() {
    let mut still = Still::new("plus");
    still.announce("14:59:53", 0);
    assert!(!still.has_signal());
    still.daemon.show_time().unwrap();
    assert!(still.has_signal());
    // Without announcements there is nothing to wait for.
    still.daemon.wait_for_mark();
    assert!(still.daemon.time.is_resting());
}
