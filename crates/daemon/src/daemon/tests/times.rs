// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! How long each slide stays.

use super::*;

/// `every` is the time of the slideshow. The slides are called s0, s1 and so on.
fn slides(every: Option<u32>, times: &[Option<u32>]) -> Profile {
    let slides = times.iter().enumerate().map(|(at, stay)| Slide {
        keys: [(0, item(&format!("s{at}"), "fake/key"))].into(),
        stay: *stay,
        ..Slide::default()
    });
    let mut page = on_keys(&[(1, "fixed")]);
    page.shows = vec![Show {
        id: "show".into(),
        keys: vec![0],
        slides: slides.collect(),
        every,
        ..Show::default()
    }];
    profile(vec![page])
}

impl Running {
    /// Seconds until this slide comes, to the nearest one.
    #[track_caller]
    fn seconds_until(&self, wanted: &str) -> u64 {
        let start = Instant::now();
        loop {
            match self.hear() {
                ToProvider::Show { item, .. } if item == wanted => break,
                ToProvider::Show { item, .. } => assert_eq!(item, "fixed"),
                ToProvider::Hide { .. } => {}
                other => panic!("{other:?}"),
            }
        }
        start.elapsed().as_secs_f64().round() as u64
    }
}

#[test]
fn each_slide_stays_for_its_own_time() {
    let running = Running::start(&slides(Some(1), &[None, Some(3), None]));
    running.seconds_until("s0");
    assert_eq!(running.seconds_until("s1"), 1);
    assert_eq!(running.seconds_until("s2"), 3);
    assert_eq!(running.seconds_until("s0"), 1);
    // By hand, the time of the new slide starts.
    running.command(Command::Slide {
        show: None,
        index: 1,
    });
    assert_eq!(running.seconds_until("s1"), 0);
    // A change starts it again, but only a change of this slide.
    running.call(Call::SaveProfile(slides(
        Some(1),
        &[Some(9), Some(3), Some(9)],
    )));
    std::thread::sleep(Duration::from_secs(1));
    running.call(Call::SaveProfile(slides(
        Some(1),
        &[Some(9), Some(1), None],
    )));
    assert_eq!(running.seconds_until("s2"), 1);
}

#[test]
fn by_hand_stays_by_hand() {
    let running = Running::start(&slides(None, &[Some(1), Some(1)]));
    running.seconds_until("s0");
    let more = running.heard.recv_timeout(Duration::from_millis(1500));
    assert!(more.is_err(), "{more:?}");
}
