// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What the daemon does for pages beside the deck: values of the computer, the player, volumes,
//! notifications and programs. Who may ask is decided in `daemon::api`.

use std::collections::HashMap;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;

use serde_json::Value;
use usrdeck_builtin::services as values;
pub use values::{Answer, Ask, PlayerDo, Topic as Source};
use zbus::{Connection, Variant};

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
            Order::Open(address) => Box::new(move || run("xdg-open", &[address])),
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
    let mut child = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|error| format!("{program} did not start: {error}"))?;
    // Somebody has to wait for it, or it stays in the process list after its end.
    let waiting = thread::Builder::new().name("program".into());
    let _ = waiting.spawn(move || child.wait());
    Ok(Value::Null)
}

pub fn notify(title: &str, text: &str) -> Result<Value, String> {
    let show = async {
        let connection = Connection::session().await?;
        let hints: HashMap<&str, Variant<'_>> = HashMap::new();
        let actions: [&str; 0] = [];
        let text = escape(text);
        let content = (
            "usrdeck", 0u32, "usrdeck", title, text, actions, hints, -1i32,
        );
        let name = "org.freedesktop.Notifications";
        let path = "/org/freedesktop/Notifications";
        let method = connection.call_method(Some(name), path, Some(name), "Notify", &content);
        method.await?;
        zbus::Result::Ok(())
    };
    futures_lite::future::block_on(show)
        .map_err(|error| format!("cannot show a notification: {error}"))?;
    Ok(Value::Null)
}

/// The text of a notification can have links and pictures. Pages do not get that.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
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
    fn notifications_have_no_markup() {
        assert_eq!(escape("a <b>&"), "a &lt;b&gt;&amp;");
    }

    #[test]
    fn a_missing_program_is_an_error() {
        assert!(run("/no/such/program", &[]).is_err());
        assert!(run("true", &[]).is_ok());
    }
}
