// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Notifications on the deck, with a clock that only moves when a test says so. No test listens to
//! the ones of the computer.

use std::cell::RefCell;
use std::rc::Rc;

use usrdeck_core::closed::{Closed, ClosedShows};
use usrdeck_core::draw::Shape;
use usrdeck_core::notice::Notices;
use usrdeck_core::signal::TimeSignal;

use super::signal::Still;
use super::*;
use crate::notices::Notice;

const TAP: Input = Input::Tap {
    x: 400,
    y: 50,
    long: false,
};
const SWIPE: Input = Input::Swipe {
    from: (100, 50),
    to: (700, 50),
};

fn listening(models: &str, change: impl FnOnce(&mut Notices)) -> Still {
    let mut still = Still::new(models);
    still.daemon.settings.notices.on = true;
    change(&mut still.daemon.settings.notices);
    still.until(0, |still| {
        still.decks.iter().all(|deck| {
            let strip = deck.strip();
            strip.width() == 0 || strip.get_pixel(0, 0)[0] == 255
        })
    });
    still.heard.try_iter().for_each(drop);
    still
}

fn picture() -> RgbaImage {
    RgbaImage::from_pixel(100, 100, Rgba([0, 0, 255, 255]))
}

impl Still {
    fn send(&mut self, app: &str, title: &str, ms: u64) {
        self.send_notice(Notice::new(app, title, "a secret"), ms);
    }

    fn send_notice(&mut self, notice: Notice, ms: u64) {
        let notice = Notice {
            picture: Some(picture()),
            ..notice
        };
        let now = self.start + Duration::from_millis(ms);
        self.daemon.notice_came(notice, now);
        // It starts now, if nothing is in the way.
        self.until(ms, |_| true);
    }

    /// In the corner of the strip, where nothing of a notification is.
    fn corner(&self) -> u8 {
        self.decks[0].strip().get_pixel(0, 0)[0]
    }

    fn has_notice(&self) -> bool {
        self.corner() < 20 && self.decks[0].strip().get_pixel(50, 50)[2] > 200
    }

    fn is_free(&self) -> bool {
        self.corner() == 255 && !self.daemon.desk.board.is_showing()
    }

    /// True: it was for the notification.
    fn takes(&mut self, input: Input, ms: u64) -> bool {
        self.daemon.turn_to(0);
        let now = self.start + Duration::from_millis(ms);
        self.daemon.notice_input(input, now)
    }

    /// One went, and the next one is about to come.
    fn has_next(&self) -> bool {
        self.corner() > 200 && self.daemon.desk.board.is_showing()
    }

    /// The clock of the test shows `ms` at this moment.
    fn it_is(&mut self, ms: u64) {
        self.start = Instant::now() - Duration::from_millis(ms);
    }
}

#[test]
fn one_comes_and_goes() {
    let mut still = listening("plus", |_| {});
    still.send("Chat", "Hello", 0);
    still.until(0, |still| still.daemon.desk.board.is_showing());
    still.until(300, |still| (60..220).contains(&still.corner()));
    still.until(700, Still::has_notice);
    still.until(5500, Still::has_notice);
    // Nothing happens until it leaves.
    let due = still.daemon.desk.board.due().unwrap();
    assert_eq!(due, still.start + Duration::from_millis(5600));
    still.until(5900, |still| (20..255).contains(&still.corner()));
    still.until(6300, Still::is_free);
    assert_eq!(still.daemon.desk.board.due(), None);
}

#[test]
fn nothing_comes_when_it_is_off_or_left_out() {
    let mut still = listening("plus", |notices| notices.without = vec!["chat".into()]);
    still.send("Chat", "Hello", 0);
    still.until(700, Still::is_free);
    // It can be chosen to come again.
    let apps = still.daemon.answer(0, Call::NoticeApps).unwrap();
    assert_eq!(apps, json!(["Chat"]));
    still.daemon.settings.notices.on = false;
    still.send("Mail", "Hello", 700);
    still.until(1400, Still::is_free);
    let apps = still.daemon.answer(0, Call::NoticeApps).unwrap();
    assert_eq!(apps, json!(["Chat"]));
}

#[test]
fn several_come_one_after_the_other() {
    let mut still = listening("plus", |_| {});
    for title in ["a", "b", "c"] {
        still.send("Chat", title, 0);
    }
    still.send("Mail", "d", 0);
    still.until(700, Still::has_notice);
    // The other two of the chat are one.
    for next in [6300, 12_600] {
        still.until(next, Still::has_next);
        still.until(next + 800, Still::has_notice);
    }
    still.until(19_000, Still::is_free);
}

#[test]
fn it_waits_for_what_has_the_strip() {
    let mut still = listening("plus", |_| {});
    still.daemon.settings.time_signal = TimeSignal::Hour;
    still.announce("14:59:53", 0);
    still.send("Chat", "Hello", 100);
    still.until(8000, |still| still.daemon.desk.signal.is_some());
    assert!(!still.daemon.desk.board.is_showing());
    still.until(9700, |still| still.daemon.desk.board.is_showing());
    still.until(10_400, Still::has_notice);

    // And the time does not wait. The notification was not long there, so it comes again.
    still.announce("15:59:53", 10_500);
    still.until(10_600, |still| still.daemon.desk.signal.is_some());
    still.until(11_300, |still| !still.daemon.desk.board.is_showing());
    still.until(20_200, |still| still.daemon.desk.board.is_showing());
    still.until(21_000, Still::has_notice);
}

#[test]
fn a_tap_closes_one_and_a_swipe_all() {
    let mut still = listening("plus,plus-xl", |_| {});
    for (input, is_next_there) in [(TAP, true), (SWIPE, false)] {
        still.start += Duration::from_secs(60);
        still.send("Chat", "a", 0);
        still.send("Mail", "b", 0);
        still.until(700, Still::has_notice);
        assert!(still.takes(input, 2000));
        // On the other deck too.
        still.until(2700, |still| {
            let shows = |desk: &Desk| desk.board.is_showing() == is_next_there;
            shows(&still.daemon.desk) && still.daemon.others.iter().all(shows)
        });
        still.until(9000, Still::is_free);
    }
}

#[test]
fn what_closes_one_does_nothing_else() {
    let mut still = listening("plus", |_| {});
    // Inputs count in the real time, and it needs some of it to get there.
    still.it_is(2000);
    still.send("Chat", "Hello", 0);
    still.until(700, Still::has_notice);
    still.daemon.input(TAP, None);
    // Without the tap it would still be there.
    still.until(5000, Still::is_free);
    assert_eq!(still.heard.try_iter().next(), None);
}

#[test]
fn it_is_never_in_the_way() {
    let mut still = listening("plus", |_| {});
    still.send("Chat", "Hello", 0);
    // The finger was on its way already.
    assert!(!still.takes(TAP, 200));
    still.until(1000, Still::is_free);
    // It waits until the hand is away, and comes again.
    still.until(2100, Still::is_free);
    still.until(2300, Still::has_next);
    still.until(3100, Still::has_notice);
}

#[test]
fn one_that_was_read_does_not_come_again() {
    let mut still = listening("plus", |_| {});
    still.send("Chat", "Hello", 0);
    still.until(700, Still::has_notice);
    // The dial is for what lies below.
    assert!(!still.takes(Input::DialTurn { dial: 0, steps: 1 }, 3000));
    still.until(3700, Still::is_free);
    still.until(6000, Still::is_free);
}

#[test]
fn nobody_else_gets_to_know_it() {
    let mut still = listening("plus", |_| {});
    still.send("Chat", "Hello", 0);
    still.until(700, Still::has_notice);
    // This is what the editor gets.
    let strip = &still.daemon.desk.pictures[&Part::Strip];
    assert!(strip.pixels().all(|pixel| pixel[2] == 0));
    assert_eq!(still.heard.try_iter().next(), None);
    let status = still.daemon.answer(0, Call::Status).unwrap().to_string();
    assert!(!status.contains("Hello"));
    // It does not stay on the deck after the end.
    still.daemon.settings.closed = Closed {
        shows: ClosedShows::Last,
        ..Closed::default()
    };
    let Still {
        daemon,
        inbox,
        decks,
        ..
    } = still;
    daemon.stop(inbox);
    assert_eq!(decks[0].strip().get_pixel(0, 0)[0], 255);
}

#[test]
fn private_ones_say_only_who_it_was() {
    let mut texts = Vec::new();
    for private in [false, true] {
        let mut still = listening("plus", |notices| notices.private = private);
        let painted = Rc::new(RefCell::new(Vec::new()));
        still.daemon.painter = Box::new(Listening(painted.clone()));
        still.send("Chat", "Hello", 0);
        still.until(0, |still| still.daemon.desk.board.is_showing());
        texts.push(painted.borrow().join(" "));
    }
    assert!(texts[0].contains("Hello") && texts[0].contains("a secret"));
    assert!(texts[1].contains("Chat"));
    assert!(!texts[1].contains("Hello") && !texts[1].contains("secret"));
}

/// Remembers the texts.
struct Listening(Rc<RefCell<Vec<String>>>);

impl Painter for Listening {
    fn paint(&mut self, drawing: &Drawing, width: u32, height: u32) -> RgbaImage {
        for shape in &drawing.shapes {
            if let Shape::Text { text, .. } = shape {
                self.0.borrow_mut().push(text.clone());
            }
        }
        Plain.paint(drawing, width, height)
    }

    fn apply(&self, drawing: Drawing, look: &Look, width: u32, height: u32) -> Drawing {
        Plain.apply(drawing, look, width, height)
    }
}

#[test]
fn a_deck_without_a_strip_uses_a_key_if_that_is_wanted() {
    let mut still = listening("mk2", |_| {});
    still.send("Chat", "Hello", 0);
    still.until(700, |still| !still.daemon.desk.board.is_showing());
    still.daemon.settings.notices.on_key = true;
    still.send("Chat", "Hello", 2000);
    let blue = |still: &Still| {
        let key = still.decks[0].key(4);
        key.is_some_and(|key| key.get_pixel(36, 25)[2] > 200)
    };
    still.until(2700, blue);
    // Another key is just a key.
    assert!(!still.takes(Input::KeyDown { key: 0 }, 2800));
    still.until(4900, |still| still.daemon.desk.board.is_showing());
    still.until(5700, blue);
    assert!(still.takes(Input::KeyDown { key: 4 }, 6000));
    assert!(still.takes(Input::KeyUp { key: 4 }, 6100));
    still.until(6700, |still| !blue(still));
    // Then it is a normal key again.
    assert!(!still.takes(Input::KeyDown { key: 4 }, 6800));
    assert!(!still.takes(Input::KeyUp { key: 4 }, 6900));
}

#[test]
fn standby_goes_on_unless_somebody_wants_to_be_woken() {
    let mut still = listening("plus", |_| {});
    still.it_is(0);
    still.daemon.turn_to(0);
    still.daemon.turn_standby(true).unwrap();
    still.send("Chat", "Hello", 0);
    still.until(100, |still| {
        still.daemon.status(still.daemon.first()).standby
    });
    // Not later either.
    still.daemon.turn_to(0);
    still.daemon.wake();
    still.until(3000, Still::is_free);

    still.daemon.settings.notices.wake = true;
    still.daemon.turn_standby(true).unwrap();
    still.send("Chat", "Hello", 3000);
    still.until(3700, Still::has_notice);
    assert!(!still.daemon.status(still.daemon.first()).standby);
}

#[cfg(not(windows))]
#[test]
fn turning_it_off_takes_them_away() {
    let mut still = listening("plus", |_| {});
    still.it_is(1000);
    still.send("Chat", "Hello", 0);
    still.until(700, Still::has_notice);
    let mut settings = still.daemon.settings.clone();
    settings.notices.on = false;
    still
        .daemon
        .answer(0, Call::SaveSettings(settings))
        .unwrap();
    // Without that it would still be there.
    still.until(5000, Still::is_free);
    // An example works anyway.
    still.daemon.turn_to(0);
    still.daemon.answer(0, Call::ShowNotice).unwrap();
    still.until(9000, |still| still.daemon.desk.board.is_showing());
    still.decks[0].unplug();
    still.until(9100, |still| still.daemon.desk.screen.is_none());
    assert!(still.daemon.answer(0, Call::ShowNotice).is_err());
}
