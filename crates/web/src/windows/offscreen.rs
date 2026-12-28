// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Pictures of a page that nobody sees, through the DevTools protocol.
//!
//! The engine sends a picture when the page changed, and stops when a few of them (three in the
//! version of 2026) are not confirmed. Confirming them slowly is what limits the frames. What
//! changes while it waits never comes, so then one more picture is taken when it is quiet again.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::json;

use super::main_thread::Timer;
use super::view::View;

/// It is quiet when the page did not change for this long.
const QUIET: Duration = Duration::from_millis(200);

/// With so many pictures that are not confirmed, the engine may have left one out.
const MANY: usize = 2;

/// Gets the picture as a `data:` address, and its size.
type Tell = Box<dyn Fn(&str, (i32, i32))>;

/// A page with the pictures of what it shows, as long as somebody sees them.
pub struct Offscreen {
    pub view: View,
    looks: Rc<RefCell<Looks>>,
}

struct Looks {
    view: View,
    size: (i32, i32),
    /// The time between two pictures.
    pause: Duration,
    tell: Rc<Tell>,
    is_shown: bool,
    is_drawn: bool,
    is_loaded: bool,
    /// The engine sends pictures since the page has loaded.
    is_started: bool,
    /// What the engine sent last, and what we told last.
    seen: u64,
    told: u64,
    /// When the last picture is confirmed. It can be in the future.
    confirmed: Instant,
    settle: Option<Timer>,
    /// One for each picture that is not confirmed.
    confirm: HashMap<u64, Timer>,
    count: u64,
    /// Something may be missing since it was quiet last.
    is_unsure: bool,
}

#[derive(Deserialize)]
struct Frame {
    data: String,
    #[serde(rename = "sessionId")]
    session: i64,
}

#[derive(Deserialize)]
struct Picture {
    data: String,
}

fn hash(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

impl Offscreen {
    /// `tell` gets a picture whenever the page changed, at most one in a `pause`.
    pub fn new(
        view: View,
        (width, height): (u32, u32),
        pause: Duration,
        tell: impl Fn(&str, (i32, i32)) + 'static,
    ) -> Self {
        let looks = Rc::new(RefCell::new(Looks {
            view: view.clone(),
            size: (0, 0),
            pause,
            tell: Rc::new(Box::new(tell)),
            is_shown: true,
            is_drawn: false,
            is_loaded: false,
            is_started: false,
            seen: 0,
            told: 0,
            confirmed: Instant::now(),
            settle: None,
            confirm: HashMap::new(),
            count: 0,
            is_unsure: false,
        }));
        let page = Self { view, looks };
        page.resize(width, height);
        page
    }

    /// With a side of 0 there are no pictures, but the page goes on.
    pub fn resize(&self, width: u32, height: u32) {
        let mut looks = self.looks.borrow_mut();
        looks.is_drawn = width > 0 && height > 0;
        let (width, height) = (width.max(1), height.max(1));
        let size = (width as i32, height as i32);
        if looks.size != size {
            looks.size = size;
            looks.forget();
            looks.view.resize(width, height);
        }
    }

    pub fn size(&self) -> (i32, i32) {
        self.looks.borrow().size
    }

    pub fn show(&self, is_shown: bool) {
        let mut looks = self.looks.borrow_mut();
        looks.is_shown = is_shown;
        looks.view.show(is_shown);
        looks.forget();
        if !is_shown {
            looks.settle = None;
        }
    }

    pub fn loaded(&self) {
        self.looks.borrow_mut().is_loaded = true;
        self.look_again();
    }

    /// Something happened, so the page may change soon. The engine tells about that by itself,
    /// except for a picture that nobody has yet.
    pub fn look_again(&self) {
        let mut looks = self.looks.borrow_mut();
        if !looks.is_wanted() {
            return;
        }
        if !looks.is_started {
            looks.is_started = true;
            start(&self.looks, &looks.view);
        }
        if looks.told == 0 {
            drop(looks);
            take(&self.looks);
        }
    }

    /// No more pictures.
    pub fn stop(&self) {
        let mut looks = self.looks.borrow_mut();
        looks.is_loaded = false;
        looks.settle = None;
        looks.confirm.clear();
    }
}

impl Drop for Offscreen {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Looks {
    fn is_wanted(&self) -> bool {
        self.is_shown && self.is_drawn && self.is_loaded
    }

    /// Tells the next picture in any case.
    fn forget(&mut self) {
        self.told = 0;
        self.seen = 0;
    }

    /// When a picture that came now may be confirmed, so that there is one in a `pause` on average.
    /// The timers of Windows are not exact.
    fn next_confirm(&mut self, now: Instant) -> Duration {
        self.confirmed = (self.confirmed + self.pause).max(now);
        self.confirmed - now
    }
}

fn start(all: &Rc<RefCell<Looks>>, view: &View) {
    let weak = Rc::downgrade(all);
    view.hear("Page.screencastFrame", move |text| {
        let all = weak.upgrade();
        if let (Some(all), Ok(frame)) = (all, serde_json::from_str::<Frame>(text)) {
            receive(&all, &frame);
        }
    });
    view.call("Page.enable", &json!({}), |_| {});
    view.call("Page.startScreencast", &json!({"format": "png"}), |_| {});
}

fn receive(all: &Rc<RefCell<Looks>>, frame: &Frame) {
    let mut looks = all.borrow_mut();
    let view = looks.view.clone();
    let session = frame.session;
    let pause = looks.next_confirm(Instant::now());
    looks.count += 1;
    let count = looks.count;
    let weak = Rc::downgrade(all);
    let confirm = Timer::new(pause, move || {
        if let Some(all) = weak.upgrade() {
            all.borrow_mut().confirm.remove(&count);
        }
        view.call(
            "Page.screencastFrameAck",
            &json!({"sessionId": session}),
            |_| {},
        );
    });
    looks.confirm.insert(count, confirm);
    let new = hash(&frame.data);
    // Taking a picture makes the engine send one as well, which must not go on forever.
    if looks.seen == new || !looks.is_wanted() {
        return;
    }
    looks.seen = new;
    looks.is_unsure |= looks.confirm.len() >= MANY;
    if looks.is_unsure {
        let weak = Rc::downgrade(all);
        looks.settle = Some(Timer::new(QUIET + pause, move || {
            if let Some(all) = Weak::upgrade(&weak) {
                all.borrow_mut().is_unsure = false;
                take(&all);
            }
        }));
    }
    drop(looks);
    send(all, &frame.data);
}

/// Asks for a picture of the page as it is now.
fn take(all: &Rc<RefCell<Looks>>) {
    let looks = all.borrow();
    if !looks.is_wanted() {
        return;
    }
    let view = looks.view.clone();
    drop(looks);
    let weak = Rc::downgrade(all);
    let size = all.borrow().size;
    view.call(
        "Page.captureScreenshot",
        &json!({"format": "png"}),
        move |text| {
            let all = weak.upgrade().filter(|all| all.borrow().size == size);
            if let (Some(all), Ok(picture)) = (all, serde_json::from_str::<Picture>(text)) {
                send(&all, &picture.data);
            }
        },
    );
}

fn send(all: &Rc<RefCell<Looks>>, data: &str) {
    let mut looks = all.borrow_mut();
    let new = hash(data);
    if !looks.is_wanted() || looks.told == new {
        return;
    }
    looks.told = new;
    let (tell, size) = (looks.tell.clone(), looks.size);
    drop(looks);
    tell(&format!("data:image/png;base64,{data}"), size);
}
