// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! `--check-deck`: shows what the deck can do, without profiles and actions, and prints what helps
//! to find a problem. People send it to us, so it has no serial number, no name of a user and no
//! path in it.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use usrdeck_core::deck::PictureFormat;
use usrdeck_core::draw::{Align, Area, Drawing, Shape};
use usrdeck_core::ipc::Input;
use usrdeck_core::model::DeckInfo;
use usrdeck_core::version::version;
use usrdeck_device::{Event, Screen, reports};

use crate::daemon::Painter;

const TIME: Duration = Duration::from_secs(20);
const STEP: Duration = Duration::from_millis(100);
const COLORS: [&str; 4] = ["#8a3b3b", "#3b6a8a", "#4d7a3b", "#7a5a2e"];

struct Checked {
    screen: Box<Screen>,
    /// Counts the pictures of the strip.
    step: u32,
}

/// Prints lines without what is private. An error of the system can have a path in it.
#[derive(Clone, Default)]
struct Paper {
    secrets: Vec<(String, &'static str)>,
}

impl Paper {
    fn new() -> Self {
        let mut paper = Self::default();
        for (name, instead) in [
            ("USERPROFILE", "(home)"),
            ("HOME", "(home)"),
            ("USERNAME", "(user)"),
            ("USER", "(user)"),
            ("COMPUTERNAME", "(computer)"),
        ] {
            paper.hide(&std::env::var(name).unwrap_or_default(), instead);
        }
        paper
    }

    /// Short words are parts of others, so they stay.
    fn hide(&mut self, secret: &str, instead: &'static str) {
        if secret.len() > 2 {
            self.secrets.push((secret.to_owned(), instead));
        }
    }

    fn clean(&self, text: &str) -> String {
        let hide = |text: String, (secret, instead): &(String, &str)| text.replace(secret, instead);
        self.secrets.iter().fold(text.to_owned(), hide)
    }

    fn say(&self, text: &str) {
        println!("{}", self.clean(text));
    }
}

/// `is_real`: also what the devices themselves say.
pub fn run(
    events: &Receiver<Event>,
    painter: &mut dyn Painter,
    is_real: bool,
) -> Result<(), String> {
    let mut paper = Paper::new();
    paper.say(&format!("usrdeckd {}", version(env!("CARGO_PKG_VERSION"))));
    for (name, value) in usrdeck_core::crash::facts() {
        paper.say(&format!("{name}: {value}"));
    }
    if is_real {
        match reports::devices() {
            Ok(all) if all.is_empty() => paper.say("Devices: none"),
            Ok(all) => all
                .iter()
                .for_each(|device| paper.say(&format!("Device: {device}"))),
            Err(error) => paper.say(&format!("Devices: {error}")),
        }
    }
    let result = show(events, painter, is_real, &mut paper);
    result.map_err(|problem| paper.clean(&problem))
}

fn show(
    events: &Receiver<Event>,
    painter: &mut dyn Painter,
    is_real: bool,
    paper: &mut Paper,
) -> Result<(), String> {
    let mut decks: Vec<Checked> = Vec::new();
    let start = Instant::now();
    while start.elapsed() < TIME {
        match events.recv_timeout(STEP) {
            Ok(Event::Connected(screen)) => {
                let info = screen.info();
                paper.hide(&info.id, "(serial number)");
                describe(paper, &screen);
                if decks.is_empty() {
                    if is_real {
                        let own = paper.clone();
                        if let Err(error) = reports::watch(move |report| own.say(report)) {
                            paper.say(&format!("Cannot listen to the messages: {error}"));
                        }
                    }
                    paper.say("Press keys, turn dials, tap and swipe. This ends after 20 s.");
                }
                screen.set_brightness(70);
                for key in 0..info.keys() {
                    let picture =
                        painter.paint(&key_picture(key, info), info.key_size, info.key_size);
                    screen.set_key(key, Arc::new(picture));
                }
                decks.push(Checked { screen, step: 0 });
            }
            Ok(Event::Disconnected(id)) => {
                decks.retain(|deck| deck.screen.info().id != id);
                paper.say("The deck is gone. Plug it in again to go on.");
            }
            Ok(Event::Blocked(blocked)) => {
                for blocked in &blocked {
                    paper.say(&blocked.problem);
                }
                // This comes after all decks that were found.
                if decks.is_empty() {
                    let problem = blocked.into_iter().next().map(|blocked| blocked.problem);
                    return Err(problem.unwrap_or_else(|| "there is no deck".into()));
                }
            }
            Ok(Event::Input(id, input)) => {
                let place = decks.iter().position(|deck| deck.screen.info().id == id);
                match place {
                    Some(place) if decks.len() > 1 => {
                        paper.say(&format!("Deck {}: {}", place + 1, words(input)));
                    }
                    _ => paper.say(&words(input)),
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err("the deck thread ended".into()),
        }
        // The line moves, so only small parts of the strip are sent.
        for deck in &mut decks {
            if let Some((width, height)) = deck.screen.info().strip {
                deck.step += 1;
                let picture = strip_picture(deck.step, deck.screen.info().dials, width, height);
                let picture = painter.paint(&picture, width, height);
                deck.screen.set_strip(Arc::new(picture));
            }
        }
    }
    for deck in &decks {
        let (name, traffic) = (&deck.screen.info().name, deck.screen.traffic());
        paper.say(&format!(
            "{name}: {} pictures with {} kB, {:.1} ms for each, at most {:.1} ms, {} left out.",
            traffic.pictures,
            traffic.bytes / 1000,
            traffic.average_ms,
            traffic.longest_ms,
            traffic.dropped
        ));
        let error = traffic.last_error.unwrap_or_else(|| "none".into());
        paper.say(&format!("{name}: last error: {error}"));
    }
    Ok(())
}

fn describe(paper: &Paper, screen: &Screen) {
    let (info, facts) = (screen.info(), screen.facts());
    let name = &info.name;
    let strip = info.strip.map_or("no strip".into(), |(width, height)| {
        format!("strip {width} x {height}")
    });
    paper.say(&format!(
        "{name}: {} x {} keys, {} dials, {} touch keys, {strip}",
        info.columns, info.rows, info.dials, info.touch_keys
    ));
    let format = |format: &Option<PictureFormat>| {
        let format = format.as_ref();
        format.map_or("none".into(), PictureFormat::to_string)
    };
    paper.say(&format!(
        "{name}: firmware {}, keys {}, whole strip {}",
        facts.firmware.as_deref().unwrap_or("not known"),
        format(&facts.key_format),
        format(&facts.strip_format)
    ));
}

fn number(number: u32, area: Area) -> Shape {
    Shape::Text {
        area,
        text: number.to_string(),
        size: area.height * 0.4,
        color: "#ffffff".into(),
        bold: true,
        mono: false,
        align: Align::Center,
    }
}

/// The corner shows whether the picture is turned or mirrored.
fn key_picture(key: u8, deck: &DeckInfo) -> Drawing {
    let size = deck.key_size as f32;
    let area = |size| Area {
        x: 0.0,
        y: 0.0,
        width: size,
        height: size,
    };
    Drawing {
        background: Some(COLORS[usize::from(key) % COLORS.len()].into()),
        shapes: vec![
            Shape::Box {
                area: area(size * 0.2),
                color: "#ffffff".into(),
                radius: 0.0,
            },
            number(u32::from(key) + 1, area(size)),
        ],
        ..Drawing::default()
    }
}

/// One part for each dial.
fn strip_picture(step: u32, dials: u8, width: u32, height: u32) -> Drawing {
    let parts = usize::from(dials.max(1));
    let part = width as f32 / parts as f32;
    let mut shapes = Vec::new();
    for (index, color) in COLORS.iter().cycle().take(parts).enumerate() {
        let area = Area {
            x: part * index as f32,
            y: 0.0,
            width: part,
            height: height as f32,
        };
        shapes.push(Shape::Box {
            area,
            color: (*color).into(),
            radius: 0.0,
        });
        shapes.push(number(index as u32 + 1, area));
    }
    shapes.push(Shape::Box {
        area: Area {
            x: (step * 8 % width) as f32,
            y: 0.0,
            width: 8.0,
            height: height as f32,
        },
        color: "#ffffff".into(),
        radius: 0.0,
    });
    Drawing {
        shapes,
        ..Drawing::default()
    }
}

/// Counts from one, as people do.
fn words(input: Input) -> String {
    let count = |index: u8| u32::from(index) + 1;
    match input {
        Input::KeyDown { key } => format!("Key {} pressed", count(key)),
        Input::KeyUp { key } => format!("Key {} released", count(key)),
        Input::DialTurn { dial, steps } => format!("Dial {} turned by {steps:+}", count(dial)),
        Input::DialDown { dial } => format!("Dial {} pressed", count(dial)),
        Input::DialUp { dial } => format!("Dial {} released", count(dial)),
        Input::Tap { x, y, long: false } => format!("Tap at {x}, {y}"),
        Input::Tap { x, y, long: true } => format!("Long tap at {x}, {y}"),
        Input::Swipe { from, to } => {
            format!("Swipe from {}, {} to {}, {}", from.0, from.1, to.0, to.1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_private_is_printed() {
        let mut paper = Paper::default();
        paper.hide("A00SA1234", "(serial number)");
        paper.hide(r"C:\Users\jo", "(home)");
        paper.hide("jo", "(user)");
        let text = r"cannot open C:\Users\jo\a of A00SA1234, major";
        let clean = r"cannot open (home)\a of (serial number), major";
        assert_eq!(paper.clean(text), clean);
    }
}
