// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The connection to the daemon.

use std::io::{self, BufRead, BufReader, Write};
use std::time::Duration;

use serde_json::Value;
use usrdeck_core::ipc::{Call, Event, Message, Outcome, Request};
use usrdeck_core::local::Stream;
use usrdeck_core::paths;

use crate::Problem;

pub struct Client {
    reader: BufReader<Stream>,
    last: u64,
}

impl Client {
    pub fn connect() -> Result<Self, Problem> {
        let path = paths::socket();
        let stream = Stream::connect(&path).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => Problem::NotRunning,
            _ => Problem::Failed(format!("cannot open {}: {error}", path.display())),
        })?;
        Ok(Self {
            reader: BufReader::new(stream),
            last: 0,
        })
    }

    /// For completions. A shell must not hang when the daemon is busy.
    pub fn connect_shortly() -> Result<Self, Problem> {
        let client = Self::connect()?;
        let patience = Some(Duration::from_millis(700));
        let stream = client.reader.get_ref();
        stream.set_read_timeout(patience).map_err(lost)?;
        stream.set_write_timeout(patience).map_err(lost)?;
        Ok(client)
    }

    /// The answer to one call.
    pub fn call(&mut self, call: Call) -> Result<Value, Problem> {
        self.call_with(call, &mut |_| ())
    }

    /// `heard` gets the events until then.
    pub fn call_with(
        &mut self,
        call: Call,
        heard: &mut dyn FnMut(Event),
    ) -> Result<Value, Problem> {
        self.last += 1;
        let request = Request {
            id: self.last,
            call,
        };
        let mut text =
            serde_json::to_string(&request).map_err(|error| Problem::Failed(error.to_string()))?;
        text.push('\n');
        self.reader
            .get_mut()
            .write_all(text.as_bytes())
            .map_err(lost)?;
        loop {
            match self.read()?.ok_or(Problem::Lost)? {
                Message::Reply { id, result } if id == self.last => {
                    return match result {
                        Outcome::Ok(value) => Ok(value),
                        Outcome::Error(error) => Err(Problem::Failed(error)),
                    };
                }
                Message::Event(event) => heard(event),
                Message::Reply { .. } => {}
            }
        }
    }

    pub fn get<T: serde::de::DeserializeOwned>(&mut self, call: Call) -> Result<T, Problem> {
        serde_json::from_value(self.call(call)?).map_err(|error| Problem::Failed(error.to_string()))
    }

    /// Waits for the next event after `Call::Subscribe`. None: the daemon has ended.
    pub fn event(&mut self) -> Result<Option<Event>, Problem> {
        loop {
            match self.read()? {
                Some(Message::Event(event)) => return Ok(Some(event)),
                Some(Message::Reply { .. }) => {}
                None => return Ok(None),
            }
        }
    }

    fn read(&mut self) -> Result<Option<Message>, Problem> {
        let mut line = String::new();
        if self.reader.read_line(&mut line).map_err(lost)? == 0 {
            return Ok(None);
        }
        let message = serde_json::from_str(&line)
            .map_err(|error| Problem::Failed(format!("cannot read the answer: {error}")))?;
        Ok(Some(message))
    }
}

fn lost(_: io::Error) -> Problem {
    Problem::Lost
}
