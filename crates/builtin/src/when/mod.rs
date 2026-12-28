// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The provider `when`: conditions about programs, music, sound, load, time and files. It looks
//! only at what somebody asked for, and only as long as they do.

mod programs;
mod time;
mod window;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf, is_separator};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use jiff::ZonedDateTime;
use serde_json::Value;
use usrdeck_core::action::{Field, FieldKind};
use usrdeck_core::block::ConditionInfo;
use usrdeck_core::provider::{FromProvider, Outbox, Provider, ToProvider};

use crate::audio::{self, Link, Sound, Volumed};
use crate::builtin::monitor::{HAS_HEAT, Readings};
use crate::fields;
use crate::known::Known;
use crate::player::bus::{Bus, News};
use crate::player::state::{Players, base};
use crate::system;
use crate::worker::{Event, Number, Out, Worker, number, text};
use programs::{Programs, Wanted};
use time::Hours;
use window::{Eye, Front};

const NAME: &str = "when";
/// Between two looks at things that do not tell by themselves.
const EVERY: Duration = Duration::from_secs(2);
/// The load is the difference between two moments, and the first answer should come soon.
const MOMENT: Duration = Duration::from_millis(300);
const MINUTE: Duration = Duration::from_secs(60);
const NO_SOUND: &str = "there is no sound server";
const NO_PLAYERS: &str = "there is no connection to the players";

/// Those that this system can tell.
fn levels() -> Vec<(&'static str, &'static str)> {
    let mut levels = LEVELS.to_vec();
    levels.retain(|(name, _)| HAS_HEAT || *name != "temperature");
    levels
}

/// Names and labels of the values. `Readings::values` has the same names.
const LEVELS: [(&str, &str); 6] = [
    ("cpu", "Processor"),
    ("memory", "Memory"),
    ("temperature", "Processor temperature"),
    ("gpu", "Graphics card"),
    ("vram", "Graphics memory"),
    ("gpu_temperature", "Graphics card temperature"),
];

const DAYS: [(&str, &str); 10] = [
    ("all", "Every day"),
    ("work", "Monday to Friday"),
    ("weekend", "Saturday and Sunday"),
    ("monday", "Monday"),
    ("tuesday", "Tuesday"),
    ("wednesday", "Wednesday"),
    ("thursday", "Thursday"),
    ("friday", "Friday"),
    ("saturday", "Saturday"),
    ("sunday", "Sunday"),
];

enum Own {
    News(Number, News),
    Sound(Number, Option<Sound>),
    Front(Front),
}

enum Kind {
    Program(Wanted),
    /// The window in front belongs to it.
    Window(Wanted),
    /// The name of a player, or `any`.
    Plays(String),
    OutputMuted,
    InputMuted,
    Level {
        what: String,
        is_above: bool,
        value: f64,
        /// So far it has to go back before the answer changes again.
        gap: f64,
    },
    Time(Hours),
    File(PathBuf),
}

/// True, false or unknown, with a reason.
type Answer = (Option<bool>, Option<String>);

struct Test {
    kind: Kind,
    /// None: nothing is known yet.
    told: Option<Answer>,
}

fn condition(
    id: &str,
    name: &str,
    category: &str,
    icon: &str,
    sentence: &str,
    note: &str,
    fields: Vec<Field>,
) -> ConditionInfo {
    ConditionInfo {
        id: format!("{NAME}/{id}"),
        name: name.into(),
        category: category.into(),
        note: note.into(),
        icon: format!("ph-bold:{icon}"),
        sentence: sentence.into(),
        fields,
        help: None,
    }
}

fn infos(players: &Known) -> Vec<ConditionInfo> {
    let mut options = players.options(&[("any", "Any player")]);
    options.sort_by_key(|(value, _)| value != "any");
    options.dedup_by(|a, b| a.0 == b.0);
    let file = Field {
        kind: FieldKind::File {
            extensions: Vec::new(),
        },
        ..fields::text("path", "File", "")
    };
    vec![
        condition(
            "program",
            "Program",
            "Computer",
            "app-window",
            "{program} is open",
            "Compares the names of all running programs every 2 seconds. No window has to be there.",
            vec![fields::program("program", "Program", "firefox", false)],
        ),
        condition(
            "window",
            "Window in front",
            "Computer",
            "app-window",
            "{program} is in front",
            "Looks only at the program of the active window, never at titles. KDE Plasma gets a small script for it while this is on an open page.",
            vec![fields::program("program", "Program", "firefox", false)],
        ),
        condition(
            "level",
            "Load or temperature",
            "Computer",
            "gauge",
            "{what} is {is} {value}",
            "",
            vec![
                fields::choice("what", "Value", &levels()),
                fields::choice("is", "Is", &[("above", "above"), ("below", "below")]),
                fields::note(
                    fields::number("value", "Limit", 80, (0, 120, 1)),
                    "In percent, or in °C for temperatures",
                ),
                fields::advanced(fields::note(
                    fields::number("gap", "Way back", 5, (0, 50, 1)),
                    "How far it has to go back over the limit before the condition ends",
                )),
            ],
        ),
        condition(
            "file",
            "File",
            "Computer",
            "file",
            "{path} is there",
            "Looks every 2 seconds. It can also be a folder.",
            vec![file],
        ),
        condition(
            "playing",
            "Music",
            "Sound",
            "music-notes",
            "{player} plays",
            "",
            vec![fields::choice("player", "Player", &options)],
        ),
        condition(
            "output-muted",
            "Speakers",
            "Sound",
            "speaker-slash",
            "The speakers are muted",
            "Asks for the output that the system uses",
            vec![],
        ),
        condition(
            "input-muted",
            "Microphone",
            "Sound",
            "microphone-slash",
            "The microphone is muted",
            "Asks for the microphone that the system uses. Programs can have a switch of their own.",
            vec![],
        ),
        condition(
            "time",
            "Time",
            "Time",
            "clock",
            "It is {from} to {to}, {days}",
            "",
            vec![
                fields::text("from", "From", "8:00"),
                fields::note(
                    fields::text("to", "To", "17:00"),
                    "It can be on the next day",
                ),
                fields::choice("days", "Days", &DAYS),
            ],
        ),
    ]
}

fn kind_of(condition: &str, settings: &Value) -> Result<Kind, String> {
    Ok(match condition.strip_prefix("when/").unwrap_or_default() {
        name @ ("program" | "window") => {
            let wanted = Wanted::new(text(settings, "program", ""));
            let wanted = wanted.ok_or("no program is chosen yet")?;
            if name == "window" {
                Kind::Window(wanted)
            } else {
                Kind::Program(wanted)
            }
        }
        "playing" => Kind::Plays(text(settings, "player", "any").into()),
        "output-muted" => Kind::OutputMuted,
        "input-muted" => Kind::InputMuted,
        "level" => Kind::Level {
            what: text(settings, "what", "cpu").into(),
            is_above: text(settings, "is", "above") == "above",
            value: number(settings, "value", 80.0),
            gap: number(settings, "gap", 5.0).max(0.0),
        },
        "time" => Kind::Time(Hours::new(settings)?),
        "file" => {
            let path = text(settings, "path", "");
            if path.is_empty() {
                return Err("no file is chosen yet".into());
            }
            let rest = path
                .strip_prefix('~')
                .filter(|rest| rest.starts_with(is_separator));
            Kind::File(match (rest, system::home()) {
                (Some(rest), Some(home)) => home.join(&rest[1..]),
                _ => path.into(),
            })
        }
        _ => return Err("this usrdeck does not know the condition".into()),
    })
}

fn known(value: bool) -> Option<Answer> {
    Some((Some(value), None))
}

fn unknown(why: &str) -> Option<Answer> {
    Some((None, Some(why.into())))
}

struct Watcher {
    out: Out,
    events: Sender<Event<Own>>,
    tests: BTreeMap<String, Test>,
    known: Known,
    programs: Option<Programs>,
    readings: Option<Readings>,
    /// The next look at programs, files and levels.
    look: Instant,
    bus: Option<Bus>,
    /// Not before this, when the bus was gone.
    retry: Instant,
    /// None: the players have not been told yet. False: there is no bus.
    has_players: Option<bool>,
    players: Players,
    link: Option<Link>,
    /// Some(None): there is no sound server.
    sound: Option<Option<Sound>>,
    eye: Option<Eye>,
    front: Option<Front>,
}

/// Does nothing until the daemon wants to know something.
pub fn start(outbox: Outbox) -> Box<dyn Provider> {
    Box::new(Worker::start(NAME, move |inbox, events| {
        Watcher::new(Out::new(NAME, outbox), events, Known::load("players")).run(&inbox);
    }))
}

impl Watcher {
    fn new(out: Out, events: Sender<Event<Own>>, known: Known) -> Self {
        let now = Instant::now();
        Self {
            out,
            events,
            tests: BTreeMap::new(),
            known,
            programs: None,
            readings: None,
            look: now,
            bus: None,
            retry: now,
            has_players: None,
            players: Players::default(),
            link: None,
            sound: None,
            eye: None,
            front: None,
        }
    }

    fn run(mut self, inbox: &Receiver<Event<Own>>) {
        self.offer();
        window::clean();
        loop {
            let event = match self.next() {
                Some(next) => {
                    match inbox.recv_timeout(next.saturating_duration_since(Instant::now())) {
                        Ok(event) => Some(event),
                        Err(RecvTimeoutError::Timeout) => None,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                None => match inbox.recv() {
                    Ok(event) => Some(event),
                    Err(_) => return,
                },
            };
            // What came together is answered together.
            for event in event.into_iter().chain(inbox.try_iter()) {
                match event {
                    Event::Host(message) => self.hear(*message),
                    Event::Own(own) => self.notice(own),
                    Event::Stop => return,
                }
            }
            self.connect();
            self.open_eye();
            self.look();
            self.answer();
        }
    }

    fn offer(&self) {
        self.out.send(FromProvider::Conditions {
            conditions: infos(&self.known),
        });
    }

    fn has(&self, which: impl Fn(&Kind) -> bool) -> bool {
        self.tests.values().any(|test| which(&test.kind))
    }

    /// None: something else has to wake it.
    fn next(&self) -> Option<Instant> {
        let now = Instant::now();
        let is_looking =
            |kind: &Kind| matches!(kind, Kind::Program(_) | Kind::File(_) | Kind::Level { .. });
        let look = self.has(is_looking).then_some(self.look);
        let bus = self.has(|kind| matches!(kind, Kind::Plays(_))) && self.bus.is_none();
        let bus = bus.then_some(self.retry);
        let minute = self.has(|kind| matches!(kind, Kind::Time(_))).then(|| {
            let time = ZonedDateTime::now();
            let passed = Duration::from_millis(
                u64::from(time.second().unsigned_abs()) * 1000
                    + u64::from(time.millisecond().unsigned_abs()),
            );
            // A little later, so that the next minute is there for sure.
            now + MINUTE.saturating_sub(passed) + Duration::from_millis(5)
        });
        look.into_iter().chain(bus).chain(minute).min()
    }

    fn hear(&mut self, message: ToProvider) {
        match message {
            ToProvider::Watch {
                id,
                condition,
                settings,
            } => match kind_of(&condition, &settings) {
                Ok(kind) => {
                    // The first answer should not wait.
                    self.look = Instant::now();
                    self.tests.insert(id, Test { kind, told: None });
                }
                Err(message) => {
                    self.tests.remove(&id);
                    self.out.send(FromProvider::State {
                        id,
                        value: None,
                        message: Some(message),
                    });
                }
            },
            ToProvider::Unwatch { id } => {
                self.tests.remove(&id);
            }
            _ => {}
        }
    }

    fn notice(&mut self, own: Own) {
        match own {
            // The last words of a connection that was given up.
            Own::News(number, _) if self.bus.as_ref().is_none_or(|bus| bus.number != number) => {}
            Own::Sound(number, _)
                if self.link.as_ref().is_none_or(|link| link.number != number) => {}
            Own::News(_, news) => {
                match &news {
                    News::Ready => self.has_players = Some(true),
                    News::Lost => {
                        self.has_players = Some(false);
                        self.bus = None;
                        self.retry = Instant::now() + audio::AGAIN;
                    }
                    News::Changed(name, _) => {
                        // Only to choose it. The provider of the players keeps the names.
                        let name = base(name).to_owned();
                        if !self.known.list.iter().any(|(known, _)| *known == name) {
                            self.known.list.push((name.clone(), name));
                            self.offer();
                        }
                    }
                    _ => {}
                }
                self.players.hear(news, Instant::now());
            }
            Own::Sound(_, sound) => self.sound = Some(sound),
            Own::Front(front) => self.front = Some(front),
        }
    }

    /// To what is needed, and to nothing else.
    fn connect(&mut self) {
        if !self.has(|kind| matches!(kind, Kind::Plays(_))) {
            self.bus = None;
            self.has_players = None;
            self.players = Players::default();
        } else if self.bus.is_none() && Instant::now() >= self.retry {
            let events = self.events.clone();
            self.bus = Some(Bus::connect(move |number, news| {
                events.send(Event::Own(Own::News(number, news))).is_ok()
            }));
        }
        if !self.has(|kind| matches!(kind, Kind::OutputMuted | Kind::InputMuted)) {
            self.link = None;
            self.sound = None;
        } else if self.link.is_none() {
            let events = self.events.clone();
            self.link = Some(audio::connect(move |number, sound| {
                events.send(Event::Own(Own::Sound(number, sound))).is_ok()
            }));
        }
    }

    fn open_eye(&mut self) {
        if !self.has(|kind| matches!(kind, Kind::Window(_))) {
            self.eye = None;
            self.front = None;
        } else if self.eye.is_none() {
            // It may be from the last time.
            self.front = None;
            let events = self.events.clone();
            self.eye = Eye::open(move |front| events.send(Event::Own(Own::Front(front))).is_ok());
        }
    }

    fn look(&mut self) {
        let now = Instant::now();
        if now < self.look {
            return;
        }
        self.look = now + EVERY;
        if self.has(|kind| matches!(kind, Kind::Program(_))) {
            self.programs.get_or_insert_with(Programs::new).look();
        } else {
            self.programs = None;
        }
        if self.has(|kind| matches!(kind, Kind::Level { .. })) {
            let readings = self.readings.get_or_insert_with(Readings::new);
            readings.read();
            if !readings.is_complete() {
                self.look = now + MOMENT;
            }
        } else {
            self.readings = None;
        }
    }

    fn answer(&mut self) {
        let mut tests = std::mem::take(&mut self.tests);
        let levels = self.readings.as_ref().filter(|it| it.is_complete());
        let levels = levels.map(Readings::values);
        for (id, test) in &mut tests {
            let was_true = matches!(test.told, Some((Some(true), _)));
            let answer = self.test(&test.kind, was_true, levels.as_ref());
            if answer.is_none() || answer == test.told {
                continue;
            }
            test.told = answer;
            let (value, message) = test.told.clone().unwrap_or_default();
            self.out.send(FromProvider::State {
                id: id.clone(),
                value,
                message,
            });
        }
        self.tests = tests;
    }

    /// None: the answer will come.
    fn test(&self, kind: &Kind, was_true: bool, levels: Option<&Value>) -> Option<Answer> {
        match kind {
            Kind::Program(wanted) => known(self.programs.as_ref()?.is_open(wanted)),
            Kind::Window(wanted) => match self.front.as_ref()? {
                Ok(names) => known(names.iter().any(|name| name == wanted.name())),
                Err(why) => unknown(why),
            },
            Kind::File(path) => known(Path::exists(path)),
            Kind::Time(hours) => known(hours.is_now(ZonedDateTime::now().datetime())),
            Kind::Plays(name) => {
                if !self.has_players? {
                    return unknown(NO_PLAYERS);
                }
                known(self.players.find(name).is_some_and(|player| player.plays()))
            }
            Kind::OutputMuted | Kind::InputMuted => {
                let Some(sound) = self.sound.as_ref()? else {
                    return unknown(NO_SOUND);
                };
                let device: Option<&Volumed> = match kind {
                    Kind::OutputMuted => sound.output.as_ref(),
                    _ => sound.input.as_ref(),
                };
                match device {
                    Some(device) => known(device.muted),
                    None => unknown("there is no such device"),
                }
            }
            Kind::Level {
                what,
                is_above,
                value,
                gap,
            } => match levels?.get(what).and_then(Value::as_f64) {
                Some(now) => known(is_over(now, *is_above, *value, *gap, was_true)),
                None => unknown("this computer does not tell this value"),
            },
        }
    }
}

/// It has to go back by more than it came, so a value near the limit does not flicker.
fn is_over(now: f64, is_above: bool, value: f64, gap: f64, was_true: bool) -> bool {
    let gap = if was_true { gap } else { 0.0 };
    if is_above {
        now > value - gap
    } else {
        now < value + gap
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::mpsc::channel;

    #[test]
    fn a_level_ends_later_than_it_starts() {
        let over = |now, is_above, was| is_over(now, is_above, 80.0, 5.0, was);
        assert!(!over(80.0, true, false) && over(81.0, true, false));
        assert!(over(76.0, true, true) && !over(75.0, true, true));
        assert!(!over(80.0, false, false) && over(79.0, false, false));
        assert!(over(84.0, false, true) && !over(85.0, false, true));
    }

    /// Every sentence and choice names only what is there.
    #[test]
    fn conditions_describe_themselves() {
        let infos = infos(&Known::default());
        for info in &infos {
            let mut parts = info.sentence.split('{').skip(1);
            assert!(parts.all(|part| {
                let key = part.split('}').next().unwrap();
                info.fields.iter().any(|field| field.key == key)
            }));
            assert!(info.id.starts_with("when/"));
        }
        let mut readings = Readings::new();
        readings.read();
        let values = readings.values();
        assert!(levels().iter().all(|(name, _)| values.get(name).is_some()));
    }

    /// Two pages with the same condition: the first ends its watch, the second starts one.
    #[test]
    fn the_last_words_of_an_old_connection_do_not_count() {
        let (outbox, _inbox) = channel();
        let (events, _own) = channel();
        let mut watcher = Watcher::new(Out::new(NAME, outbox), events, Known::default());
        let (old, old_link) = (Bus::fake().0.number, Link::fake().number);
        let ((bus, _orders), link) = (Bus::fake(), Link::fake());
        let (new, new_link) = (bus.number, link.number);
        (watcher.bus, watcher.link) = (Some(bus), Some(link));
        watcher.notice(Own::News(new, News::Ready));
        watcher.notice(Own::News(old, News::Lost));
        watcher.notice(Own::Sound(old_link, None));
        assert!(watcher.bus.is_some() && watcher.sound.is_none());
        assert_eq!(watcher.has_players, Some(true));
        watcher.notice(Own::News(new, News::Lost));
        watcher.notice(Own::Sound(new_link, None));
        assert!(watcher.bus.is_none() && watcher.sound == Some(None));
    }

    #[test]
    fn answers_only_what_is_wanted_and_only_changes() {
        let (outbox, inbox) = channel();
        let mut provider = start(outbox);
        let next = || {
            loop {
                match inbox.recv_timeout(Duration::from_secs(10)).unwrap().1 {
                    FromProvider::State { id, value, message } => break (id, value, message),
                    FromProvider::Conditions { .. } => {}
                    other => panic!("{other:?}"),
                }
            }
        };
        let file = std::env::temp_dir().join(format!("usrdeck-when-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let watch = |id: &str, kind: &str, settings| ToProvider::Watch {
            id: id.into(),
            condition: format!("when/{kind}"),
            settings,
        };
        provider.handle(watch("f", "file", json!({"path": file})));
        assert_eq!(next(), ("f".into(), Some(false), None));
        std::fs::write(&file, "").unwrap();
        assert_eq!(next(), ("f".into(), Some(true), None));
        provider.handle(ToProvider::Unwatch { id: "f".into() });
        std::fs::remove_file(&file).unwrap();

        provider.handle(watch("p", "program", json!({})));
        let (id, value, message) = next();
        assert_eq!((id.as_str(), value), ("p", None));
        assert!(message.unwrap().contains("no program"));
        provider.handle(watch("l", "level", json!({"what": "memory", "value": 0})));
        assert_eq!(next(), ("l".into(), Some(true), None));
        provider.handle(ToProvider::Unwatch { id: "l".into() });
        provider.handle(watch("t", "time", json!({"from": "0:00", "to": "24:00"})));
        assert_eq!(next(), ("t".into(), Some(true), None));
        assert!(inbox.recv_timeout(EVERY + MOMENT).is_err());
        provider.stop();
    }
}
