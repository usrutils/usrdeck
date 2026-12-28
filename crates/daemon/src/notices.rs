// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Notifications that other programs send to the desktop. usrdeck only reads along, so the desktop
//! shows them as always.
//!
//! What they say is private. It stays in memory until the deck has shown it, and never goes into a
//! log, a file, the statistics, or to anybody on the socket.

#[cfg(target_os = "linux")]
mod linux;
pub mod queue;

use std::fmt;
use std::sync::mpsc::SyncSender;

use image::RgbaImage;

use crate::daemon::Event;

/// Letters that are kept of each text.
const LONGEST_TITLE: usize = 200;
const LONGEST_TEXT: usize = 500;

#[derive(Clone, Default, PartialEq)]
pub struct Notice {
    pub app: String,
    pub title: String,
    pub text: String,
    /// Small already, at most `SIDE` wide and high.
    pub picture: Option<RgbaImage>,
    pub is_urgent: bool,
    /// It takes the place of an older one, for example with a new volume.
    pub is_update: bool,
}

/// Until the value is dropped.
#[cfg(target_os = "linux")]
pub fn listen(events: SyncSender<Event>) -> Result<Box<dyn Send>, String> {
    let tell = move |notice| {
        // A daemon that is too busy shows fewer.
        let _ = events.try_send(Event::Notice(notice));
    };
    Ok(Box::new(linux::Listener::start(tell)?))
}

/// See `usrdeck_core::notice::PROBLEM`.
#[cfg(windows)]
pub fn listen(_: SyncSender<Event>) -> Result<Box<dyn Send>, String> {
    Err(usrdeck_core::notice::PROBLEM.unwrap_or_default().into())
}

/// The longest side of `Notice::picture`: the height of a strip.
#[cfg(target_os = "linux")]
pub const SIDE: u32 = 100;

/// Without the texts, because this can end up in a log or in a crash report.
impl fmt::Debug for Notice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Notice")
    }
}

impl Notice {
    /// From what a program sent: with markup, in any length.
    pub fn new(app: &str, title: &str, text: &str) -> Self {
        let app = short(app, usrdeck_core::notice::LONGEST_APP);
        Self {
            app: if app.is_empty() {
                "Notification".into()
            } else {
                app
            },
            title: short(title, LONGEST_TITLE),
            text: short(&plain(text), LONGEST_TEXT),
            ..Self::default()
        }
    }
}

/// In one line.
fn short(text: &str, letters: usize) -> String {
    // Long enough for everything that is kept, also with many spaces.
    let start: String = text.chars().take(letters * 4).collect();
    let words: Vec<&str> = start
        .split(|letter: char| letter.is_whitespace() || letter.is_control())
        .filter(|word| !word.is_empty())
        .collect();
    words.join(" ").chars().take(letters).collect()
}

/// Without the markup that a notification can have. Other text with a `<` stays.
fn plain(text: &str) -> String {
    const TAGS: [&str; 6] = ["b", "i", "u", "a", "img", "br"];
    let mut plain = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        let (before, tag) = rest.split_at(start);
        plain.push_str(before);
        let name = tag[1..].trim_start_matches('/');
        let end = name.find(|letter: char| !letter.is_ascii_alphanumeric());
        let is_tag = TAGS.contains(&name[..end.unwrap_or(name.len())].to_lowercase().as_str());
        match tag.find('>').filter(|_| is_tag) {
            Some(end) => {
                if name.starts_with("br") {
                    plain.push(' ');
                }
                rest = &tag[end + 1..];
            }
            None => {
                plain.push('<');
                rest = &tag[1..];
            }
        }
    }
    plain.push_str(rest);
    // This one last, or `&amp;lt;` would become `<`.
    plain
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_goes_and_other_text_stays() {
        for (text, expected) in [
            ("a <b>big</b> dog", "a big dog"),
            ("one<br/>two", "one two"),
            ("<a href=\"x\">link</a> &amp; more", "link & more"),
            ("1 < 2 and 3 > 2", "1 < 2 and 3 > 2"),
            ("<body>", "<body>"),
            ("end <", "end <"),
            ("<b", "<b"),
            ("&amp;lt;", "&lt;"),
            ("a\n\n  b\u{7}c", "a b c"),
            ("<ü> <b>ü</b>", "<ü> ü"),
        ] {
            assert_eq!(Notice::new("App", "", text).text, expected);
        }
    }

    #[test]
    fn texts_are_short_and_never_printed() {
        let long = "secret ".repeat(10_000);
        let notice = Notice::new(&long, &long, &long);
        assert_eq!(notice.app.chars().count(), 60);
        assert!(notice.title.len() <= LONGEST_TITLE && notice.text.len() <= LONGEST_TEXT);
        assert!(!format!("{notice:?}").contains("secret"));
        assert_eq!(Notice::new(" ", "", "").app, "Notification");
    }
}
