// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What the daemon does for pages beside the deck: values of the computer, the player, volumes,
//! notifications and programs. Who may ask is decided in `daemon::api`.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;

use serde_json::Value;
use usrdeck_builtin::services as values;
use usrdeck_core::process;
pub use values::{Answer, Ask, PlayerDo, Topic as Source};

#[cfg(target_os = "linux")]
pub use linux::notify;
#[cfg(windows)]
pub use windows::notify;

pub enum Order {
    Ask(Ask),
    Notify {
        title: String,
        text: String,
    },
    Run {
        program: String,
        arguments: Vec<String>,
    },
    /// Checked already, see `address`.
    Open(String),
}

pub trait Services {
    /// Returns at once. The answer comes as `Answer::Reply`.
    fn ask(&mut self, id: u64, order: Order);
    /// Whether somebody wants `Answer::Changed`.
    fn watch(&mut self, source: Source, is_on: bool);
}

/// Never answers. The calls end when their time is over.
pub struct Nothing;

impl Services for Nothing {
    fn ask(&mut self, _: u64, _: Order) {}

    fn watch(&mut self, _: Source, _: bool) {}
}

/// The real ones.
pub struct System {
    /// Asks nobody and has no thread while no page wants something.
    values: values::Services,
    answer: Arc<dyn Fn(Answer) + Send + Sync>,
}

impl System {
    /// `answer` is called on other threads.
    pub fn start(answer: impl Fn(Answer) + Send + Sync + 'static) -> Self {
        let answer = Arc::new(answer);
        let own = answer.clone();
        Self {
            values: values::Services::start(move |message| own(message)),
            answer,
        }
    }
}

impl Services for System {
    fn ask(&mut self, id: u64, order: Order) {
        let work: Box<dyn FnOnce() -> Result<Value, String> + Send> = match order {
            Order::Ask(ask) => return self.values.ask(id, ask),
            Order::Notify { title, text } => Box::new(move || notify(&title, &text)),
            Order::Run { program, arguments } => Box::new(move || run(&program, &arguments)),
            Order::Open(address) => Box::new(move || open(&address)),
        };
        let answer = self.answer.clone();
        let work = move || answer(Answer::Reply { id, result: work() });
        // When there is no thread, the call ends after its time.
        let _ = thread::Builder::new().name("service".into()).spawn(work);
    }

    fn watch(&mut self, source: Source, is_on: bool) {
        self.values.watch(source, is_on);
    }
}

/// An address for the browser, as it is written in a URL. Nothing else may be opened: a file or
/// the address of another program could start something.
pub fn address(text: &str) -> Result<String, String> {
    let is_plain = text.len() <= 8192 && text.chars().all(|letter| letter.is_ascii_graphic());
    let lower = text.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"));
    if is_plain
        && rest.is_some_and(|rest| {
            rest.starts_with(|first: char| first.is_alphanumeric() || first == '[')
        })
    {
        Ok(text.into())
    } else {
        Err("only addresses with http or https can be opened".into())
    }
}

/// Starts a program that goes on without usrdeck.
pub fn run(program: &str, arguments: &[String]) -> Result<Value, String> {
    let mut command = Command::new(program);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    process::start_detached(command)
        .map_err(|error| format!("{program} did not start: {error}"))?;
    Ok(Value::Null)
}

fn open(address: &str) -> Result<Value, String> {
    process::open(address).map_err(|error| format!("cannot open {address}: {error}"))?;
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pages_of_the_web_are_opened() {
        for good in [
            "https://example.org/a?b=c#d",
            "HTTP://localhost:80",
            "http://[::1]/",
        ] {
            assert!(address(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "file:///etc/passwd",
            "/etc/passwd",
            "javascript:alert(1)",
            "https://",
            "https://a b",
            "--help",
            "steam://run/1",
            "https://-x",
            "https:// x",
        ] {
            assert!(address(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_missing_program_is_an_error() {
        assert!(run("/no/such/program", &[]).is_err());
        assert!(run(if cfg!(windows) { "hostname" } else { "true" }, &[]).is_ok());
    }
}
