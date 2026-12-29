// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The provider `builtin`. One thread has all its items and sleeps until a message comes or the
//! next picture is due.

pub mod alarm;
mod clock;
mod deck;
mod equalizer;
mod gpu;
mod keyboard;
mod layout;
pub mod monitor;
mod multi;
mod notice;
pub mod run;
mod set_digits;
mod set_time;
mod switcher;
mod timer;
pub use switcher::draw_dots;
mod typing;
mod until;
pub mod volume;
mod zones;

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, SystemTime};

use serde_json::Value;
use usrdeck_core::action::{ActionInfo, Place};
use usrdeck_core::model::Look;
use usrdeck_core::provider::{Outbox, PanelEvent, Provider, ToProvider};
use usrdeck_core::units::Units;

use crate::audio::{self, Link, Sound};
use crate::dress::Dress;
use crate::known::Known;
use crate::listen::{self, Ear, Source};
use crate::pen::Pen;
use crate::player::Watch;
use crate::system;
use crate::worker::{Event, Number, Out, Worker};
use alarm::Alarm;
use keyboard::Keyboard;

const NAME: &str = "builtin";

/// The events of this provider besides those of the daemon.
#[allow(clippy::large_enum_variant)] // Only a few exist at a time.
pub enum Own {
    /// The alarm went off, or somebody changed the clock.
    Tick,
    Sound(Number, Option<Sound>),
    /// It is loud again, or there is another cover, so the equalizers move.
    Heard,
    /// A profile was saved or deleted.
    Profiles,
}

#[derive(Clone, Copy, Debug)]
struct Now {
    wall: SystemTime,
    /// Since the computer started. It also counts sleep, and nobody can set it.
    boot: Duration,
}

impl Now {
    fn get() -> Self {
        Self {
            wall: SystemTime::now(),
            boot: system::since_start(),
        }
    }
}

/// What an action can use while it handles something.
struct Context<'a> {
    item: &'a str,
    now: Now,
    out: &'a Out,
    keyboard: &'a Keyboard,
    link: Option<&'a Link>,
    sound: Option<&'a Sound>,
    /// That played something before.
    apps: &'a Known,
}

/// One item on the deck.
trait Action {
    fn settings(&mut self, settings: &Value);
    /// A key or a dial goes down.
    fn press(&mut self, _cx: &Context) {}
    fn release(&mut self, _cx: &Context) {}
    fn turn(&mut self, _steps: i32, _pressed: bool, _cx: &Context) {}
    fn tap(&mut self, _long: bool, cx: &Context) {
        self.press(cx);
        self.release(cx);
    }
    /// Twice in a row, in place of both presses or taps. Only for actions that ask for it.
    fn press_twice(&mut self, _cx: &Context) {}
    /// About the large control over the strip that this action opened.
    fn panel(&mut self, _event: PanelEvent, _cx: &Context) {}
    /// Somebody touched the deck while all of it flashed for this item, or that ended by itself.
    fn flash_ended(&mut self, _cx: &Context) {}
    /// Another profile is open now.
    fn away(&mut self) {}
    /// Nothing is drawn for a dial without a widget.
    fn draw(&mut self, pen: &mut Pen, now: Now);
    /// When it has to be drawn again. Only called with `shown == false` if `stays` is true.
    fn next(&self, _now: Now, _shown: bool) -> Option<SystemTime> {
        None
    }
    /// Before each picture, also for a hidden item that stays.
    fn tick(&mut self, _cx: &Context) {}
    /// Goes on while it is hidden, such as a running timer.
    fn stays(&self) -> bool {
        false
    }
    fn needs_sound(&self) -> bool {
        false
    }
    fn needs_keyboard(&self) -> bool {
        false
    }
    fn sound(&mut self, _cx: &Context) {}
    /// For the bars of an equalizer.
    fn listens_to(&self) -> Option<Source> {
        None
    }
    fn listen(&mut self, _ear: Option<Ear>) {}
    /// Whose cover it shows.
    fn wants_cover(&self) -> Option<Source> {
        None
    }
    fn watch(&mut self, _watch: Option<Watch>) {}
}

fn create(action: &str) -> Option<Box<dyn Action>> {
    Some(match action.strip_prefix("builtin/")? {
        "clock" => Box::new(clock::Clock::new()),
        "timer" => Box::new(timer::Timer::new()),
        "stopwatch" => Box::new(timer::Stopwatch::new()),
        "run" => Box::new(run::Run::default()),
        "open" => Box::new(run::Open::default()),
        "hotkey" => Box::new(typing::Hotkey::default()),
        "text" => Box::new(typing::Text::default()),
        "media" => Box::new(typing::Media::default()),
        "page" => Box::new(deck::Page::default()),
        "profile" => Box::new(deck::Profile::default()),
        "brightness" => Box::new(deck::Brightness::default()),
        "slideshow" => Box::new(deck::Slideshow::default()),
        "folder" => Box::new(deck::Folder::default()),
        "standby" => Box::new(deck::Standby),
        "routine" => Box::new(deck::Routine::default()),
        "nothing" => Box::new(deck::Nothing),
        "folder-back" => Box::new(deck::Back),
        "volume" => Box::new(volume::Volume::device()),
        "app-volume" => Box::new(volume::Volume::app()),
        "equalizer" => Box::new(equalizer::Equalizer::new()),
        "monitor" => Box::new(monitor::Monitor::new()),
        "multi" => Box::new(multi::Multi::default()),
        _ => return None,
    })
}

fn infos(apps: &Known) -> Vec<ActionInfo> {
    let profiles = deck::read_profiles();
    vec![
        clock::info(),
        timer::timer_info(),
        timer::stopwatch_info(),
        run::run_info(),
        run::open_info(),
        typing::hotkey_info(),
        typing::text_info(),
        typing::media_info(),
        multi::info(),
        deck::page_info(&profiles),
        deck::profile_info(&profiles),
        deck::slideshow_info(&profiles),
        deck::folder_info(&profiles),
        deck::back_info(),
        deck::brightness_info(),
        deck::standby_info(),
        deck::routine_info(&deck::read_routines()),
        deck::nothing_info(),
        volume::device_info(),
        volume::app_info(apps),
        equalizer::info(apps),
        monitor::info(),
    ]
}

struct Item {
    name: String,
    place: Place,
    width: u32,
    height: u32,
    action: Box<dyn Action>,
    look: Look,
    dress: Dress,
    listens_to: Option<Source>,
    watches: Option<Source>,
    /// Shown, or changed by the user.
    since: Duration,
    /// When it has to be drawn or woken up again.
    due: Option<SystemTime>,
}

impl Item {
    fn dress(&mut self, settings: &Value, now: Now) {
        self.action.settings(settings);
        self.dress = Dress::new(settings, &self.look);
        self.since = now.boot;
    }
}

struct Engine {
    out: Out,
    own: Sender<Event<Own>>,
    shown: HashMap<String, Item>,
    /// Hidden, but still running.
    resting: HashMap<String, Item>,
    keyboard: Keyboard,
    link: Option<Link>,
    sound: Option<Sound>,
    apps: Known,
    alarm: Alarm,
    units: Units,
    /// Changes when somebody sets the clock.
    started: Option<SystemTime>,
}

pub fn start(outbox: Outbox) -> Box<dyn Provider> {
    Box::new(Worker::start(NAME, move |inbox, own| {
        let out = Out::new(NAME, outbox);
        let alarm_events = own.clone();
        let alarm = Alarm::start(move || alarm_events.send(Event::Own(Own::Tick)).is_ok());
        deck::watch(|| {
            let events = own.clone();
            move || events.send(Event::Own(Own::Profiles)).is_ok()
        });
        let engine = Engine {
            keyboard: Keyboard::start(out.clone()),
            out,
            own,
            shown: HashMap::new(),
            resting: HashMap::new(),
            link: None,
            sound: None,
            apps: Known::load("apps"),
            alarm,
            units: Units::default().resolve(),
            started: None,
        };
        engine.run(inbox);
    }))
}

impl Engine {
    fn run(mut self, inbox: Receiver<Event<Own>>) {
        self.out.actions(infos(&self.apps));
        while let Ok(event) = inbox.recv() {
            match event {
                Event::Host(message) => self.host(*message),
                Event::Own(Own::Tick) => self.tick(),
                Event::Own(Own::Sound(number, sound)) => self.heard(number, sound),
                Event::Own(Own::Heard) => self.wake_listeners(),
                Event::Own(Own::Profiles) => self.out.actions(infos(&self.apps)),
                Event::Stop => break,
            }
            self.set_alarm();
        }
        self.alarm.stop();
        self.keyboard.sleep();
    }

    fn host(&mut self, message: ToProvider) {
        match message {
            ToProvider::Show {
                item,
                action,
                settings,
                place,
                width,
                height,
                look,
                ..
            } => {
                let before = self
                    .shown
                    .remove(&item)
                    .or_else(|| self.resting.remove(&item));
                let same = before.filter(|before| before.name == action);
                let found = same.map(|before| before.action).or_else(|| create(&action));
                let Some(found) = found else {
                    self.out
                        .failed(&item, format!("There is no action {action}"));
                    return;
                };
                let mut shown = Item {
                    name: action,
                    place,
                    width,
                    height,
                    action: found,
                    look,
                    dress: Dress::default(),
                    listens_to: None,
                    watches: None,
                    since: Duration::ZERO,
                    due: None,
                };
                shown.dress(&settings, Now::get());
                self.shown.insert(item.clone(), shown);
                self.out.forget(&item);
                self.supply();
                self.with(&item, |action, cx| action.sound(cx));
                self.draw(&item);
            }
            ToProvider::Hide { item } => {
                self.keyboard.release(&item);
                self.out.forget(&item);
                if let Some(mut hidden) = self.shown.remove(&item)
                    && hidden.action.stays()
                {
                    hidden.due = hidden.action.next(Now::get(), false);
                    self.resting.insert(item, hidden);
                }
                self.supply();
            }
            ToProvider::Settings { item, settings } => {
                let found = self.shown.get_mut(&item);
                if let Some(found) = found.or_else(|| self.resting.get_mut(&item)) {
                    found.dress(&settings, Now::get());
                }
                self.with(&item, |action, cx| action.sound(cx));
                self.supply();
                self.draw(&item);
            }
            ToProvider::KeyDown { item } | ToProvider::DialDown { item, .. } => {
                self.act(&item, |action, cx| action.press(cx));
            }
            ToProvider::KeyUp { item } | ToProvider::DialUp { item, .. } => {
                self.act(&item, |action, cx| action.release(cx));
            }
            ToProvider::DialTurn {
                item,
                steps,
                pressed,
                ..
            } => self.act(&item, |action, cx| action.turn(steps, pressed, cx)),
            ToProvider::Tap { item, long, .. } => {
                self.act(&item, |action, cx| action.tap(long, cx));
            }
            ToProvider::PressedTwice { item } => {
                self.act(&item, |action, cx| action.press_twice(cx));
            }
            ToProvider::Panel { item, event } => {
                self.act(&item, |action, cx| action.panel(event, cx));
            }
            ToProvider::FlashEnded { item } => {
                self.act(&item, |action, cx| action.flash_ended(cx));
            }
            ToProvider::Away { item, is_deleted } => {
                if is_deleted {
                    self.resting.remove(&item);
                } else {
                    self.with(&item, |action, _| action.away());
                }
            }
            ToProvider::Units(units) => {
                self.units = units;
                let items: Vec<String> = self.shown.keys().cloned().collect();
                for item in items {
                    self.draw(&item);
                }
            }
            _ => {}
        }
    }

    fn act(&mut self, item: &str, act: impl FnOnce(&mut dyn Action, &Context)) {
        self.with(item, act);
        self.draw(item);
    }

    fn with(&mut self, item: &str, act: impl FnOnce(&mut dyn Action, &Context)) {
        let found = self.shown.get_mut(item);
        let Some(found) = found.or_else(|| self.resting.get_mut(item)) else {
            return;
        };
        let cx = Context {
            item,
            now: Now::get(),
            out: &self.out,
            keyboard: &self.keyboard,
            link: self.link.as_ref(),
            sound: self.sound.as_ref(),
            apps: &self.apps,
        };
        act(found.action.as_mut(), &cx);
        found.due = found.action.next(cx.now, false);
    }

    fn draw(&mut self, item: &str) {
        let Some(shown) = self.shown.get_mut(item) else {
            return;
        };
        if shown.place == Place::Dial || shown.width == 0 || shown.height == 0 {
            return;
        }
        let now = Now::get();
        let mut pen = Pen::at(shown.place, shown.width, shown.height).dressed(shown.dress.clone());
        pen.units = self.units;
        pen.passed = now.boot.saturating_sub(shown.since);
        shown.action.draw(&mut pen, now);
        let next = pen.next.map(|after| now.wall + after);
        let next = next.into_iter().chain(shown.action.next(now, true));
        shown.due = next.min();
        self.out.draw(item, pen.finish());
    }

    /// Only what is due, so a long name that moves does not draw everything else again.
    fn tick(&mut self) {
        let now = Now::get();
        let started = now.wall.checked_sub(now.boot);
        let is_set = match (self.started, started) {
            (Some(before), Some(started)) => {
                let earlier = before.duration_since(started);
                earlier.unwrap_or_else(|later| later.duration()) > Duration::from_millis(100)
            }
            _ => false,
        };
        self.started = started;
        let items = self.shown.iter().chain(&self.resting);
        let items = items.filter(|(_, item)| is_set || item.due.is_some_and(|due| due <= now.wall));
        let items: Vec<String> = items.map(|(id, _)| id.clone()).collect();
        for item in items {
            self.act(&item, |action, cx| action.tick(cx));
        }
        self.resting.retain(|_, item| item.action.stays());
    }

    fn heard(&mut self, number: Number, sound: Option<Sound>) {
        // A last message may still come after its link was given up.
        if self.link.as_ref().is_none_or(|link| link.number != number) {
            return;
        }
        if let Some(sound) = &sound {
            let mut news = false;
            for app in &sound.apps {
                // The same app, with the name of another one of its programs.
                let mut known = self.apps.list.iter();
                if known.any(|(name, _)| *name != app.name && app.is(name)) {
                    continue;
                }
                news |= self.apps.add(&app.name, app.shown_name());
            }
            if news {
                self.out.actions(infos(&self.apps));
            }
        }
        self.sound = sound;
        let items: Vec<String> = self.shown.keys().cloned().collect();
        for item in items {
            if self.shown[&item].action.needs_sound() {
                self.act(&item, |action, cx| action.sound(cx));
            }
        }
    }

    /// Connects to the sound server and makes the keyboard only while something needs them.
    fn supply(&mut self) {
        let mut shown = self.shown.values();
        if !shown.any(|item| item.action.needs_sound()) {
            self.link = None;
            self.sound = None;
        } else if self.link.is_none() {
            let own = self.own.clone();
            self.link = Some(audio::connect(move |number, sound| {
                own.send(Event::Own(Own::Sound(number, sound))).is_ok()
            }));
        }
        for item in self.shown.values_mut() {
            let wake = || {
                let own = self.own.clone();
                move || {
                    let _ = own.send(Event::Own(Own::Heard));
                }
            };
            let source = item.action.wants_cover();
            if source != item.watches {
                let watch = source.as_ref().map(|source| Watch::start(source, wake()));
                item.action.watch(watch);
                item.watches = source;
            }
            let source = item.action.listens_to();
            if source == item.listens_to {
                continue;
            }
            let ear = source.as_ref().map(|source| listen::start(source, wake()));
            item.action.listen(ear);
            item.listens_to = source;
        }
        let mut shown = self.shown.values();
        if shown.any(|item| item.action.needs_keyboard()) {
            self.keyboard.wake();
        } else {
            self.keyboard.sleep();
        }
    }

    fn wake_listeners(&mut self) {
        let items = self.shown.iter();
        let items = items.filter(|(_, item)| item.listens_to.is_some());
        let items: Vec<String> = items.map(|(id, _)| id.clone()).collect();
        for item in items {
            self.draw(&item);
        }
    }

    fn set_alarm(&self) {
        let items = self.shown.values().chain(self.resting.values());
        self.alarm.set(items.filter_map(|item| item.due).min());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::mpsc::channel;
    use std::time::Instant;
    use usrdeck_core::provider::FromProvider;

    #[test]
    fn a_shown_clock_draws_and_a_hidden_one_does_not() {
        let (outbox, inbox) = channel();
        let mut provider = start(outbox);
        let item = "clock".to_string();
        provider.handle(ToProvider::Show {
            item: item.clone(),
            action: "builtin/clock".into(),
            settings: json!({"seconds": true}),
            place: Place::Strip,
            position: 0,
            width: 400,
            height: 100,
            look: Look::default(),
        });
        let end = Instant::now() + Duration::from_millis(2300);
        let mut pictures = 0;
        while let Ok((_, message)) =
            inbox.recv_timeout(end.saturating_duration_since(Instant::now()))
        {
            pictures += u32::from(matches!(message, FromProvider::Draw { .. }));
        }
        assert!((3..=4).contains(&pictures), "{pictures}");
        provider.handle(ToProvider::Hide { item });
        std::thread::sleep(Duration::from_millis(50));
        inbox.try_iter().for_each(drop);
        assert!(inbox.recv_timeout(Duration::from_millis(1200)).is_err());
        provider.stop();
    }

    #[test]
    fn every_action_in_the_list_exists() {
        for info in infos(&Known::default()) {
            let mut action = create(&info.id).expect(&info.id);
            // The defaults of the fields are what the action does without settings.
            let settings: serde_json::Map<String, Value> = info
                .fields
                .iter()
                .map(|field| (field.key.clone(), field.default.clone()))
                .collect();
            action.settings(&Value::Object(settings));
            assert!(
                usrdeck_render::icon_svg(&info.icon).is_some(),
                "{}",
                info.icon
            );
            assert!(!info.note.is_empty() && !info.places.is_empty());
        }
    }
}
