// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Talks to OpenXLR through its program `openxlr-control`, one JSON message per line.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};

use super::state::State;
use crate::worker::{Number, spawn};

const PROGRAM: &str = "openxlr-control";
/// What OpenXLR takes and sends at most.
const LONGEST_TO: usize = 64 * 1024;
const LONGEST_FROM: u64 = 8 * 1024 * 1024;

/// Left and right, from 0 to 1, by `ch:<id>` and `mix:<id>`.
pub type Levels = HashMap<String, (f32, f32)>;

#[derive(Debug)]
pub enum News {
    State(Box<State>),
    Levels(Levels),
    /// The answer to the command with this number.
    Result(u64, Option<String>),
    /// The connection is over. The text says why it never started, if it is known.
    Closed(Option<String>),
}

/// The running program. It ends by itself when this is dropped and its input closes.
pub struct Link {
    /// Every news comes with it.
    pub connection: Number,
    input: Box<dyn Write + Send>,
    /// Levels come 15 times a second. They are thrown away unread while nothing shows them.
    listens: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    number: u64,
}

impl Drop for Link {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
    }
}

impl Link {
    pub fn start(tell: impl Fn(Number, News) -> bool + Send + 'static) -> Result<Self, String> {
        let child = Command::new(PROGRAM)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let mut child = child.map_err(|_| "OpenXLR is not installed".to_string())?;
        let pipes = child.stdin.take().zip(child.stdout.take());
        let (input, output): (ChildStdin, _) =
            pipes.ok_or_else(|| "OpenXLR cannot be reached".to_string())?;
        let link = Self::over(Box::new(input));
        let connection = link.connection;
        let (listens, stopped) = (link.listens.clone(), link.stopped.clone());
        spawn("openxlr", move || {
            let tell = |news| tell(connection, news);
            let problem = read(BufReader::new(output), &listens, &stopped, &tell);
            let _ = child.wait();
            if !stopped.load(Ordering::Relaxed) {
                tell(News::Closed(problem));
            }
        });
        Ok(link)
    }

    pub fn over(input: Box<dyn Write + Send>) -> Self {
        Self {
            connection: Number::next(),
            input,
            listens: Arc::default(),
            stopped: Arc::default(),
            number: 0,
        }
    }

    pub fn listen(&self, on: bool) {
        self.listens.store(on, Ordering::Relaxed);
    }

    /// Returns the number of the answer.
    pub fn send(&mut self, mut command: Value) -> Result<u64, String> {
        self.number += 1;
        command["requestId"] = json!(self.number.to_string());
        let mut line = command.to_string();
        line.push('\n');
        if line.len() > LONGEST_TO {
            return Err("This is too long for OpenXLR".into());
        }
        let sent = self.input.write_all(line.as_bytes());
        let sent = sent.and_then(|()| self.input.flush());
        sent.map_err(|_| "OpenXLR does not answer".to_string())?;
        Ok(self.number)
    }
}

/// Until the end of the output. Returns the reason if there was no connection.
fn read(
    mut output: impl BufRead,
    listens: &AtomicBool,
    stopped: &AtomicBool,
    tell: &impl Fn(News) -> bool,
) -> Option<String> {
    let mut line = Vec::new();
    loop {
        line.clear();
        let mut limited = output.by_ref().take(LONGEST_FROM);
        match limited.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return None,
            Ok(_) if line.last() != Some(&b'\n') && line.len() as u64 == LONGEST_FROM => {
                return Some("OpenXLR sent something too long".into());
            }
            Ok(_) => {}
        }
        // Keeps reading, or the program could not write and would never end.
        if stopped.load(Ordering::Relaxed) {
            continue;
        }
        let is_levels = line.starts_with(br#"{"type":"meters""#);
        if is_levels && !listens.load(Ordering::Relaxed) {
            continue;
        }
        let Ok(message) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        let words = |key: &str| message[key].as_str().map(String::from);
        let news = match message["type"].as_str() {
            Some("state") => News::State(Box::new(State::read(&message))),
            Some("meters") => News::Levels(levels(&message["levels"])),
            Some("commandResult") => {
                let number = words("requestId").and_then(|number| number.parse().ok());
                let Some(number) = number else {
                    continue;
                };
                News::Result(number, words("error"))
            }
            Some("controlError") => return words("message"),
            _ => continue,
        };
        if !tell(news) {
            stopped.store(true, Ordering::Relaxed);
        }
    }
}

fn levels(message: &Value) -> Levels {
    let read = |(key, value): (&String, &Value)| {
        if !key.starts_with("ch:") && !key.starts_with("mix:") {
            return None;
        }
        // In steps that one can see, so silence and noise do not draw all the time.
        let part =
            |index: usize| Some((value.get(index)?.as_f64()? * 100.0).round() as f32 / 100.0);
        let left = part(0)?;
        Some((key.clone(), (left, part(1).unwrap_or(left))))
    };
    message
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(read)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn hear(output: &str, listen: bool) -> (Vec<News>, Option<String>) {
        let news = Mutex::new(Vec::new());
        let listens = AtomicBool::new(listen);
        let tell = |one| {
            news.lock().unwrap().push(one);
            true
        };
        let end = read(output.as_bytes(), &listens, &AtomicBool::new(false), &tell);
        (news.into_inner().unwrap(), end)
    }

    #[test]
    fn messages() {
        let output = concat!(
            r#"{"type":"controlReady"}"#,
            "\nnot json\n",
            r#"{"type":"meters","levels":{"ch:music":[0.386,0.2],"in:a":[1,1,0]}}"#,
            "\n",
            r#"{"type":"commandResult","requestId":"7","error":"no"}"#,
            "\n",
            r#"{"type":"commandResult","requestId":"8"}"#,
            "\n",
        );
        let (news, end) = hear(output, true);
        assert_eq!(end, None);
        let [
            News::Levels(levels),
            News::Result(7, Some(error)),
            News::Result(8, None),
        ] = &news[..]
        else {
            panic!("{news:?}");
        };
        assert_eq!(levels.len(), 1);
        assert_eq!(levels["ch:music"], (0.39, 0.2));
        assert_eq!(error, "no");
        assert_eq!(hear(output, false).0.len(), 2);
    }

    #[test]
    fn the_reason_of_a_failure_is_kept() {
        let output = r#"{"type":"controlError","reason":"notRunning","message":"Start it."}"#;
        assert_eq!(hear(output, true).1, Some("Start it.".into()));
    }

    #[test]
    fn long_commands_are_not_sent() {
        let mut link = Link::over(Box::new(Vec::new()));
        assert_eq!(link.send(json!({"cmd": "getState"})), Ok(1));
        let long = "x".repeat(LONGEST_TO);
        assert!(link.send(json!({"cmd": long})).is_err());
    }
}
