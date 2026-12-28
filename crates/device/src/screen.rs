// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Keeps a deck showing what it should. A round sends each key once, with the newest picture at that
//! moment, and then the columns of the strip that changed. Pictures that were replaced before their
//! turn are never sent.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::ops::Range;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Instant, SystemTime};

use image::{Rgba, RgbaImage, imageops};
use usrdeck_core::deck::{Facts, Traffic};
use usrdeck_core::model::DeckInfo;

use crate::Deck;
use crate::decks::{Closed, Event, Message, Report};
use crate::traffic::Counter;

/// JPEG works in blocks of eight pixels, so parts of the strip start and end at such a block.
const BLOCK: u32 = 8;
/// Two changes closer than this are sent as one.
const GAP: u32 = 64;

#[derive(Default)]
struct Wanted {
    keys: BTreeMap<u8, Arc<RgbaImage>>,
    strip: Option<Arc<RgbaImage>>,
    brightness: Option<u8>,
    /// Keys and the strip (None) with a picture that did not get its turn yet.
    waiting: BTreeSet<Option<u8>>,
    has_changed: bool,
    /// Pictures are on their way.
    is_sending: bool,
    /// The program knows about the deck.
    has_begun: bool,
    is_lost: bool,
    stop: bool,
    end: End,
    /// Lies over everything for a while.
    cover: Option<End>,
    is_cover_new: bool,
}

impl Wanted {
    /// Parts that nobody has set yet get black, so that nothing of a cover stays there.
    fn fill(&mut self, info: &DeckInfo) {
        for key in 0..info.keys() {
            let size = (info.key_size, info.key_size);
            self.keys.entry(key).or_insert_with(|| black(size));
        }
        if let Some(size) = info.strip {
            self.strip.get_or_insert_with(|| black(size));
        }
    }
}

fn black((width, height): (u32, u32)) -> Arc<RgbaImage> {
    let black = Rgba([0, 0, 0, 255]);
    Arc::new(RgbaImage::from_pixel(width, height, black))
}

/// What stays on a deck when the program lets it go.
#[derive(Clone, Default)]
pub enum End {
    /// The logo of the deck.
    #[default]
    Logo,
    /// The brightness and a picture for each key, and for the strip under None. Parts without one
    /// get black.
    Pictures(u8, BTreeMap<Option<u8>, Arc<RgbaImage>>),
}

/// Between the program, the thread that sends and the one that reads.
#[derive(Default)]
pub struct Shared {
    wanted: Mutex<Wanted>,
    wake: Condvar,
    counter: Mutex<Counter>,
}

impl Shared {
    fn wanted(&self) -> MutexGuard<'_, Wanted> {
        self.wanted.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn counter(&self) -> MutexGuard<'_, Counter> {
        self.counter.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut Wanted)) {
        change(&mut self.wanted());
        self.wake.notify_one();
    }

    pub fn lose(&self) {
        self.change(|wanted| wanted.is_lost = true);
    }

    /// From now on the deck gets pictures.
    pub fn begin(&self) {
        self.change(|wanted| wanted.has_begun = true);
    }
}

/// An open deck. Setting something never waits for the deck.
pub struct Screen {
    info: DeckInfo,
    facts: Facts,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Screen {
    /// `error` is why it was lost the last time.
    pub(crate) fn start(
        deck: Box<dyn Deck>,
        shared: &Arc<Shared>,
        report: &Report,
        finder: &Sender<Message>,
        error: Option<String>,
    ) -> io::Result<Self> {
        let info = deck.info().clone();
        let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        let facts = Facts {
            connected: since.ok().map(|since| since.as_secs()),
            ..deck.facts()
        };
        shared.counter().failed(error);
        let worker = Worker(shared.clone());
        let (id, report, finder) = (info.id.clone(), report.clone(), finder.clone());
        let thread = thread::Builder::new().name("deck".into()).spawn(move || {
            let closed = worker.run(deck);
            if let Closed::Lost(_) = closed {
                report(Event::Disconnected(id.clone()));
            }
            let _ = finder.send(Message::Closed(id, closed));
        })?;
        Ok(Self {
            info,
            facts,
            shared: shared.clone(),
            thread: Some(thread),
        })
    }

    pub fn info(&self) -> &DeckInfo {
        &self.info
    }

    pub fn facts(&self) -> &Facts {
        &self.facts
    }

    pub fn traffic(&self) -> Traffic {
        self.shared.counter().get(Instant::now())
    }

    pub fn set_key(&self, key: u8, picture: Arc<RgbaImage>) {
        self.set(Some(key), |wanted| {
            wanted.keys.insert(key, picture);
        });
    }

    /// The whole strip.
    pub fn set_strip(&self, picture: Arc<RgbaImage>) {
        self.set(None, |wanted| wanted.strip = Some(picture));
    }

    fn set(&self, part: Option<u8>, set: impl FnOnce(&mut Wanted)) {
        let mut is_new = true;
        self.shared.change(|wanted| {
            if wanted.stop {
                return;
            }
            set(wanted);
            is_new = wanted.waiting.insert(part);
            wanted.has_changed = true;
        });
        if !is_new {
            self.shared.counter().dropped();
        }
    }

    pub fn set_brightness(&self, percent: u8) {
        self.shared.change(|wanted| {
            if wanted.stop {
                return;
            }
            wanted.brightness = Some(percent);
            wanted.has_changed = true;
        });
    }

    /// The deck gets this and nothing more. That goes on after the return, and dropping the screen
    /// waits for it.
    pub fn end(&self, end: End) {
        self.shared.change(|wanted| {
            wanted.end = end;
            wanted.stop = true;
        });
    }

    /// The deck shows this as if it was the `end`, until None brings back everything that was set
    /// before or in the meantime.
    pub fn cover(&self, cover: Option<End>) {
        self.shared.change(|wanted| {
            wanted.cover = cover;
            wanted.is_cover_new = true;
            wanted.has_changed = true;
        });
    }

    /// Whether the deck did not get everything yet. An animation waits for it before its next
    /// picture, so that a slow deck shows fewer pictures and not late ones.
    pub fn is_busy(&self) -> bool {
        let wanted = self.shared.wanted();
        !wanted.is_lost && (wanted.has_changed || wanted.is_sending)
    }
}

impl Drop for Screen {
    /// Lets the deck go. Without `end`, it shows its logo.
    fn drop(&mut self) {
        self.shared.change(|wanted| wanted.stop = true);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Worker(Arc<Shared>);

/// What the deck shows now.
#[derive(Default)]
struct Shown {
    keys: BTreeMap<u8, Arc<RgbaImage>>,
    strip: Option<Arc<RgbaImage>>,
    brightness: Option<u8>,
}

impl Worker {
    /// Until the deck is gone or nobody wants it.
    fn run(&self, mut deck: Box<dyn Deck>) -> Closed {
        let mut shown = Shown::default();
        loop {
            let (is_covered, cover);
            {
                let is_idle = |wanted: &mut Wanted| {
                    let is_ready = wanted.has_begun && (wanted.has_changed || wanted.is_lost);
                    !is_ready && !wanted.stop
                };
                let mut wanted = self.0.wanted();
                wanted.is_sending = false;
                let result = self.0.wake.wait_while(wanted, is_idle);
                wanted = result.unwrap_or_else(PoisonError::into_inner);
                if wanted.stop {
                    let is_lost = wanted.is_lost;
                    let end = std::mem::take(&mut wanted.end);
                    drop(wanted);
                    if !is_lost && let Err(error) = self.show(deck.as_mut(), &mut shown, end) {
                        eprintln!("usrdeck: cannot leave the {}: {error}", deck.info().name);
                    }
                    return Closed::Left;
                }
                if wanted.is_lost {
                    return Closed::Lost(None);
                }
                wanted.has_changed = false;
                wanted.is_sending = true;
                is_covered = wanted.cover.is_some();
                let is_new = std::mem::take(&mut wanted.is_cover_new);
                cover = wanted.cover.clone().filter(|_| is_new);
                if is_covered {
                    // They wait for the end of the cover.
                    wanted.waiting.clear();
                } else if is_new {
                    wanted.fill(deck.info());
                }
            }
            let result = match cover {
                Some(cover) => self.show(deck.as_mut(), &mut shown, cover),
                None if is_covered => Ok(()),
                None => self.send(deck.as_mut(), &mut shown),
            };
            if let Err(error) = result {
                self.0.wanted().is_lost = true;
                eprintln!("usrdeck: lost the {}: {error}", deck.info().name);
                return Closed::Lost(Some(error));
            }
        }
    }

    /// All of the deck, whatever is wanted at the moment.
    fn show(&self, deck: &mut dyn Deck, shown: &mut Shown, end: End) -> Result<(), String> {
        let End::Pictures(brightness, pictures) = end else {
            // After that, everything has to be sent again.
            *shown = Shown::default();
            return deck.reset();
        };
        let info = deck.info().clone();
        let take = |part, size| pictures.get(&part).cloned().unwrap_or_else(|| black(size));
        self.send_brightness(deck, shown, Some(brightness))?;
        for key in 0..info.keys() {
            let picture = take(Some(key), (info.key_size, info.key_size));
            self.send_key(deck, shown, key, picture)?;
        }
        match info.strip {
            Some(size) => self.send_strip(deck, shown, take(None, size)),
            None => Ok(()),
        }
    }

    /// One round.
    fn send(&self, deck: &mut dyn Deck, shown: &mut Shown) -> Result<(), String> {
        let brightness = self.0.wanted().brightness;
        self.send_brightness(deck, shown, brightness)?;
        for key in 0..deck.info().keys() {
            let picture = {
                let mut wanted = self.0.wanted();
                wanted.waiting.remove(&Some(key));
                wanted.keys.get(&key).cloned()
            };
            if let Some(picture) = picture {
                self.send_key(deck, shown, key, picture)?;
            }
        }
        let strip = {
            let mut wanted = self.0.wanted();
            wanted.waiting.remove(&None);
            wanted.strip.clone()
        };
        match strip {
            Some(strip) => self.send_strip(deck, shown, strip),
            None => Ok(()),
        }
    }

    fn send_brightness(
        &self,
        deck: &mut dyn Deck,
        shown: &mut Shown,
        brightness: Option<u8>,
    ) -> Result<(), String> {
        if let Some(percent) = brightness.filter(|_| brightness != shown.brightness) {
            deck.set_brightness(percent)?;
            shown.brightness = brightness;
        }
        Ok(())
    }

    fn send_key(
        &self,
        deck: &mut dyn Deck,
        shown: &mut Shown,
        key: u8,
        picture: Arc<RgbaImage>,
    ) -> Result<(), String> {
        if !shown.keys.get(&key).is_some_and(|old| same(old, &picture)) {
            self.count(|| deck.set_key(key, &picture))?;
            shown.keys.insert(key, picture);
        }
        Ok(())
    }

    fn send_strip(
        &self,
        deck: &mut dyn Deck,
        shown: &mut Shown,
        strip: Arc<RgbaImage>,
    ) -> Result<(), String> {
        if Some(strip.dimensions()) != deck.info().strip {
            return Ok(());
        }
        for part in changes(shown.strip.as_deref(), &strip) {
            let width = part.end - part.start;
            let picture = imageops::crop_imm(strip.as_ref(), part.start, 0, width, strip.height());
            self.count(|| deck.set_strip(part.start, &picture.to_image()))?;
        }
        shown.strip = Some(strip);
        Ok(())
    }

    fn count(&self, send: impl FnOnce() -> Result<usize, String>) -> Result<(), String> {
        let start = Instant::now();
        let bytes = send()?;
        // Nothing goes to the keys of a pedal.
        if bytes > 0 {
            self.0.counter().sent(bytes, start, Instant::now());
        }
        Ok(())
    }
}

fn same(old: &Arc<RgbaImage>, new: &Arc<RgbaImage>) -> bool {
    Arc::ptr_eq(old, new) || old == new
}

/// The columns that differ, in whole blocks.
fn changes(old: Option<&RgbaImage>, new: &RgbaImage) -> Vec<Range<u32>> {
    let (width, _) = new.dimensions();
    let Some(old) = old.filter(|old| old.dimensions() == new.dimensions()) else {
        return std::iter::once(0..width).collect();
    };
    let row = width as usize * 4;
    let mut changed = vec![false; width.div_ceil(BLOCK) as usize];
    for (old, new) in old.chunks_exact(row).zip(new.chunks_exact(row)) {
        if old == new {
            continue;
        }
        let blocks = old
            .chunks(BLOCK as usize * 4)
            .zip(new.chunks(BLOCK as usize * 4));
        for (changed, (old, new)) in changed.iter_mut().zip(blocks) {
            *changed |= old != new;
        }
    }
    let mut parts: Vec<Range<u32>> = Vec::new();
    for (block, _) in changed.iter().enumerate().filter(|(_, changed)| **changed) {
        let start = block as u32 * BLOCK;
        let end = (start + BLOCK).min(width);
        match parts.last_mut() {
            Some(last) if start - last.end <= GAP => last.end = end,
            _ => parts.push(start..end),
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Duration;

    use super::*;
    use crate::{Decks, Sent, Simulated};

    const PATIENCE: Duration = Duration::from_secs(5);

    fn start(deck: &Simulated) -> (Decks, Receiver<Event>) {
        let (sender, events) = channel();
        let decks = Decks::start(deck.clone(), move |event| {
            let _ = sender.send(event);
        });
        (decks, events)
    }

    fn screen(events: &Receiver<Event>) -> Box<Screen> {
        loop {
            if let Event::Connected(screen) = events.recv_timeout(PATIENCE).unwrap() {
                return screen;
            }
        }
    }

    fn picture(width: u32, height: u32, value: u8) -> Arc<RgbaImage> {
        Arc::new(RgbaImage::from_pixel(
            width,
            height,
            Rgba([value, 0, 0, 255]),
        ))
    }

    fn wait(what: impl Fn() -> bool) {
        let start = Instant::now();
        while !what() {
            assert!(start.elapsed() < PATIENCE, "it took too long");
            thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn sends_only_what_changed() {
        let deck = Simulated::default();
        let (_decks, events) = start(&deck);
        let screen = screen(&events);
        assert_eq!(screen.info(), &Simulated::info());
        screen.set_key(2, picture(120, 120, 9));
        screen.set_strip(picture(800, 100, 1));
        wait(|| deck.key(2).is_some() && deck.strip().get_pixel(799, 99)[0] == 1);
        deck.take_sent();

        // The same picture again, a new one, and a small change on the strip.
        screen.set_key(2, picture(120, 120, 9));
        let mut strip = (*picture(800, 100, 1)).clone();
        strip.put_pixel(203, 50, Rgba([7, 7, 7, 255]));
        screen.set_strip(Arc::new(strip));
        screen.set_key(3, picture(120, 120, 4));
        wait(|| deck.key(3).is_some() && deck.strip().get_pixel(203, 50)[0] == 7);
        let mut sent = deck.take_sent();
        sent.sort_by_key(|sent| matches!(sent, Sent::Key(_)));
        assert_eq!(sent, [Sent::Strip { x: 200, width: 8 }, Sent::Key(3)]);
        wait(|| !screen.is_busy());
        let traffic = screen.traffic();
        assert_eq!(traffic.pictures, 4);
        assert_eq!(traffic.bytes, 4 * (120 * 120 * 2 + 800 * 100 + 8 * 100));
        assert!(screen.facts().connected.is_some());
    }

    #[test]
    fn no_key_starves_while_all_of_them_move() {
        let deck = Simulated::default();
        deck.set_pause(Duration::from_millis(1));
        let (_decks, events) = start(&deck);
        let screen = screen(&events);
        for value in 0..100 {
            for key in 0..8 {
                screen.set_key(key, picture(120, 120, value));
            }
            thread::sleep(Duration::from_millis(1));
        }
        wait(|| !screen.is_busy());
        let sent = deck.take_sent();
        let count = |key| sent.iter().filter(|sent| **sent == Sent::Key(key)).count();
        let counts: Vec<_> = (0..8).map(count).collect();
        let (most, least) = (counts.iter().max().unwrap(), counts.iter().min().unwrap());
        // They take turns. When the sleep above takes longer, a key can miss a turn.
        assert!(*least > 1 && most - least <= most / 10 + 1, "{counts:?}");
        assert!((0..8).all(|key| deck.key(key).unwrap().get_pixel(0, 0)[0] == 99));
        // Everything was either sent or replaced by something newer.
        let traffic = screen.traffic();
        assert_eq!(traffic.pictures, counts.iter().sum::<usize>() as u64);
        assert_eq!(traffic.pictures + traffic.dropped, 800);
        assert!(traffic.average_ms >= 1.);
    }

    #[test]
    fn the_end_is_on_every_part_and_nothing_comes_after_it() {
        for deck in Simulated::several("plus,plus-xl,neo,mini,xl,mk2").unwrap() {
            let info = deck.deck_info();
            let (decks, events) = start(&deck);
            let screen = screen(&events);
            screen.set_brightness(70);
            screen.set_key(1, picture(info.key_size, info.key_size, 9));
            let keys = (0..info.keys()).filter(|key| *key != 2).map(Some);
            let mut pictures: BTreeMap<_, _> = keys
                .map(|key| (key, picture(info.key_size, info.key_size, 5)))
                .collect();
            if let Some((width, height)) = info.strip {
                pictures.insert(None, picture(width, height, 6));
            }
            screen.end(End::Pictures(30, pictures));
            screen.set_key(1, picture(info.key_size, info.key_size, 1));
            screen.set_brightness(80);
            drop(decks);
            drop(screen);
            for key in 0..info.keys() {
                let expected = if key == 2 { 0 } else { 5 };
                assert_eq!(deck.key(key).unwrap().get_pixel(9, 9)[0], expected, "{key}");
            }
            let strip = deck.strip();
            assert!(strip.pixels().all(|pixel| pixel[0] == 6), "{}", info.name);
            assert_eq!(deck.brightness(), 30);
            assert!(!deck.take_sent().contains(&Sent::Reset));
        }
    }

    #[test]
    fn a_cover_goes_and_everything_is_back() {
        for deck in Simulated::several("plus,plus-xl,neo,mini,xl,mk2").unwrap() {
            let info = deck.deck_info();
            let size = info.key_size;
            let (_decks, events) = start(&deck);
            let screen = screen(&events);
            screen.set_brightness(70);
            // Nobody has set the last key.
            for key in 0..info.keys() - 1 {
                screen.set_key(key, picture(size, size, 9));
            }
            if let Some((width, height)) = info.strip {
                screen.set_strip(picture(width, height, 9));
            }
            wait(|| !screen.is_busy());
            let red = |key| deck.key(key).map(|key| key.get_pixel(9, 9)[0]);
            let shows = |first, others, brightness| {
                red(0) == Some(first)
                    && (1..info.keys() - 1).all(|key| red(key) == Some(others))
                    && red(info.keys() - 1) == Some(0)
                    && deck.brightness() == brightness
            };
            screen.cover(Some(End::Pictures(0, BTreeMap::new())));
            wait(|| shows(0, 0, 0) && !screen.is_busy());
            deck.take_sent();
            // They come later.
            screen.set_key(0, picture(size, size, 5));
            screen.set_brightness(60);
            wait(|| !screen.is_busy());
            assert_eq!(deck.take_sent(), []);
            screen.cover(None);
            wait(|| shows(5, 9, 60) && !screen.is_busy());
            deck.take_sent();

            screen.cover(Some(End::Logo));
            wait(|| deck.take_sent() == [Sent::Reset]);
            wait(|| !screen.is_busy());
            screen.cover(None);
            wait(|| shows(5, 9, 60) && !screen.is_busy());
            let strip = deck.strip();
            assert!(strip.pixels().all(|pixel| pixel[0] == 9), "{}", info.name);
            // The brightness is sent again too.
            assert_eq!(deck.take_sent()[0], Sent::Brightness(60));

            // The end comes also below a cover.
            screen.cover(Some(End::Logo));
            screen.end(End::Pictures(30, BTreeMap::new()));
            drop(screen);
            assert!(red(0) == Some(0) && deck.brightness() == 30);
        }
    }

    #[test]
    fn a_deck_that_is_gone_ends_without_waiting() {
        let deck = Simulated::default();
        let (_decks, events) = start(&deck);
        let screen = screen(&events);
        deck.fail();
        screen.end(End::Pictures(0, BTreeMap::new()));
        let start = Instant::now();
        drop(screen);
        assert!(start.elapsed() < PATIENCE);
        assert!(deck.key(0).is_none());
    }

    #[test]
    fn finds_the_columns_that_changed() {
        let old = picture(800, 100, 1);
        let mut new = (*old).clone();
        assert_eq!(
            changes(None, &new).as_slice(),
            std::slice::from_ref(&(0..800))
        );
        assert!(changes(Some(&old), &new).is_empty());
        for x in [0, 40, 400, 799] {
            new.put_pixel(x, 99, Rgba([0, 0, 0, 255]));
        }
        assert_eq!(changes(Some(&old), &new), [0..48, 400..408, 792..800]);
    }

    #[test]
    fn an_error_is_told_after_plugging_in() {
        let deck = Simulated::default();
        let (_decks, events) = start(&deck);
        let first = screen(&events);
        assert_eq!(first.traffic().last_error, None);
        // Without a notice from the deck, only sending shows that it is gone.
        deck.fail();
        first.set_key(0, picture(120, 120, 5));
        while !matches!(
            events.recv_timeout(PATIENCE).unwrap(),
            Event::Disconnected(_)
        ) {}
        assert!(!first.is_busy());
        drop(first);
        deck.plug_in();
        let second = screen(&events);
        let error = second.traffic().last_error;
        assert_eq!(error.as_deref(), Some("the deck was unplugged"));
        assert_eq!(second.traffic().pictures, 0);
    }
}
