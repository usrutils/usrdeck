// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! `--check-deck`: shows what the deck can do, without profiles and actions.

use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use usrdeck_core::draw::{Align, Area, Drawing, Shape};
use usrdeck_core::ipc::Input;
use usrdeck_core::model::DeckInfo;
use usrdeck_device::{Event, Screen, Source};

use crate::daemon::Painter;
use crate::layout;

const TIME: Duration = Duration::from_secs(20);
const STEP: Duration = Duration::from_millis(100);
const COLORS: [&str; 4] = ["#8a3b3b", "#3b6a8a", "#4d7a3b", "#7a5a2e"];

pub fn run(source: impl Source + 'static, painter: &mut dyn Painter) -> Result<(), String> {
    let (sender, events) = channel();
    let screen = Screen::start(source, move |event| {
        let _ = sender.send(event);
    });
    screen.set_brightness(70);
    let mut deck: Option<DeckInfo> = None;
    let start = Instant::now();
    let mut step: u32 = 0;
    loop {
        match events.recv_timeout(STEP) {
            Ok(Event::Connected(info)) => {
                println!("Found {} with the serial number {}.", info.name, info.id);
                println!("Press keys, turn and press dials, tap and swipe. This ends after 20 s.");
                for key in 0..layout::keys(&info) {
                    let picture =
                        painter.paint(&key_picture(key, &info), info.key_size, info.key_size);
                    screen.set_key(key, Arc::new(picture));
                }
                deck = Some(info);
            }
            Ok(Event::Disconnected(problem)) => {
                if deck.take().is_none() {
                    return Err(problem.unwrap_or_else(|| "there is no deck".into()));
                }
                println!("The deck is gone. Plug it in again to go on.");
            }
            Ok(Event::Input(input)) => println!("{}", words(input)),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err("the deck thread ended".into()),
        }
        if start.elapsed() > TIME {
            return Ok(());
        }
        // The line moves, so only small parts of the strip are sent.
        if let Some((width, height)) = deck.as_ref().and_then(|deck| deck.strip) {
            step += 1;
            let picture = painter.paint(&strip_picture(step, width, height), width, height);
            screen.set_strip(Arc::new(picture));
        }
    }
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

fn strip_picture(step: u32, width: u32, height: u32) -> Drawing {
    let part = width as f32 / 4.0;
    let mut shapes = Vec::new();
    for (index, color) in COLORS.iter().enumerate() {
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
