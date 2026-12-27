// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Answers and events for people. Keys and dials count from 1.

use std::fmt::Write;

use usrdeck_core::ipc::{Event, Input, PluginInfo, Status};
use usrdeck_core::model::{Item, Profile};

fn count(index: u8) -> u32 {
    u32::from(index) + 1
}

pub fn status(status: &Status, profiles: &[Profile]) -> String {
    let deck = status.deck.as_ref().map_or("none", |deck| &deck.name);
    let profile = profiles.iter().find(|profile| profile.id == status.profile);
    let page = profile.and_then(|profile| {
        let page = profile.pages.iter().find(|page| page.id == status.page);
        page.map(|page| page.name.as_str())
    });
    let mut text = format!("Deck        {deck}\n");
    if let Some(problem) = &status.problem {
        let _ = writeln!(text, "Problem     {problem}");
    }
    let _ = write!(
        text,
        "Profile     {}\nPage        {}\nBrightness  {} %\nVersion     {}",
        profile.map_or(&status.profile, |profile| &profile.name),
        page.unwrap_or(&status.page),
        status.brightness,
        status.version,
    );
    text
}

/// A star marks the open one.
pub fn list<'a>(entries: impl IntoIterator<Item = (&'a str, &'a str)>, open: &str) -> String {
    let entries: Vec<_> = entries.into_iter().collect();
    let width = entries.iter().map(|(_, name)| name.chars().count()).max();
    let width = width.unwrap_or_default();
    let lines = entries.iter().map(|(id, name)| {
        let mark = if *id == open { '*' } else { ' ' };
        format!("{mark} {name:<width$}  {id}")
    });
    lines.collect::<Vec<_>>().join("\n")
}

pub fn profile(profile: &Profile) -> String {
    let title = |item: &Item| match &item.look.title {
        Some(title) => format!("{} ({})", item.action, title.replace('\n', " ")),
        None => item.action.clone(),
    };
    let mut lines = vec![format!("{} ({})", profile.name, profile.id)];
    for page in &profile.pages {
        lines.push(format!("\n{} ({})", page.name, page.id));
        for (key, item) in &page.keys {
            lines.push(format!("  Key {:<10} {}", count(*key), title(item)));
        }
        for (dial, item) in &page.dials {
            lines.push(format!("  Dial {:<9} {}", count(*dial), title(item)));
        }
        for widget in &page.strip {
            let end = widget.x.saturating_add(widget.width);
            let place = format!("{} to {end}", widget.x);
            let dials: Vec<_> = widget.dials.iter().map(|dial| count(*dial)).collect();
            let dials = match &dials[..] {
                [] => String::new(),
                [dial] => format!(", dial {dial}"),
                dials => format!(
                    ", dials {}",
                    dials
                        .iter()
                        .map(u32::to_string)
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
            };
            lines.push(format!("  Strip {place:<8} {}{dials}", title(&widget.item)));
        }
    }
    lines.join("\n")
}

pub fn plugins(plugins: &[PluginInfo]) -> String {
    if plugins.is_empty() {
        return "There are no plugins.".into();
    }
    let lines = plugins.iter().map(|plugin| {
        let state = match &plugin.problem {
            Some(problem) => problem.as_str(),
            None if plugin.running => "running",
            None => "stopped",
        };
        format!(
            "{} {} ({}): {state}",
            plugin.name, plugin.version, plugin.id
        )
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// None for events that say nothing in words.
pub fn event(event: &Event) -> Option<String> {
    Some(match event {
        Event::Status(status) => format!(
            "Status: {}, profile {}, page {}, brightness {} %",
            match (&status.deck, &status.problem) {
                (Some(deck), _) => &deck.name,
                (None, Some(problem)) => problem,
                (None, None) => "no deck",
            },
            status.profile,
            status.page,
            status.brightness
        ),
        Event::Profile(profile) => format!("Profile {} saved", profile.name),
        Event::ProfileDeleted { id } => format!("Profile {id} deleted"),
        Event::Actions(actions) => format!("{} actions available", actions.len()),
        Event::Picture { .. } => return None,
        Event::Input(input) => words(*input),
        Event::Failed { item, message } => format!("Failed: {message} ({item})"),
    })
}

fn words(input: Input) -> String {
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
    fn marks_the_open_one() {
        let text = list([("a", "Games"), ("b", "OBS")], "b");
        assert_eq!(text, "  Games  a\n* OBS    b");
    }

    #[test]
    fn counts_from_one() {
        let text = event(&Event::Input(Input::DialTurn { dial: 0, steps: 2 }));
        assert_eq!(text.as_deref(), Some("Dial 1 turned by +2"));
    }
}
