// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Answers and events for people. Keys and dials count from 1.

use std::collections::BTreeMap;
use std::fmt::Write;

use serde_json::Value;
use usrdeck_core::action::{ActionInfo, Place};
use usrdeck_core::block::Branch;
use usrdeck_core::deck::{DeckDetails, DeckStatus};
use usrdeck_core::grant::{CodeState, Permission};
use usrdeck_core::ipc::{Event, Input, PluginInfo, PluginKind, Status};
use usrdeck_core::model::{Gesture, Item, Link, Page, Profile, Widget};
use usrdeck_core::show::{Runs, Show};
use usrdeck_core::span::KeySize;
use usrdeck_core::stats::{Statistics, meters};

use crate::cli::ChangeName;
use crate::conditions::heading;
use crate::spot::{Spot, name_of};
use crate::values::{allowed, plain};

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
    if status.standby {
        text.push_str("Standby     on\n");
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

/// A star marks the one that the other commands are about.
pub fn decks(decks: &[DeckStatus]) -> String {
    if decks.is_empty() {
        return "No deck is connected.".into();
    }
    let lines = decks.iter().map(|status| {
        let mark = if status.is_chosen { '*' } else { ' ' };
        let problem = status.problem.as_ref();
        let problem = problem.map_or(String::new(), |problem| format!(": {problem}"));
        format!("{mark} {}  {}{problem}", status.deck.name, status.deck.id)
    });
    lines.collect::<Vec<_>>().join("\n")
}

pub fn deck(details: &DeckDetails) -> String {
    let (deck, facts, traffic) = (&details.deck, &details.facts, &details.traffic);
    let mut lines = Vec::new();
    let mut add = |name: &str, value: String| lines.push(format!("{name:<14}  {value}"));
    add("Name", deck.name.clone());
    add("Serial number", deck.id.clone());
    if let Some(firmware) = &facts.firmware {
        add("Firmware", firmware.clone());
    }
    let size = format!("{} x {}, {} pixels", deck.columns, deck.rows, deck.key_size);
    add("Keys", size);
    if deck.touch_keys > 0 {
        add("Touch keys", deck.touch_keys.to_string());
    }
    add("Dials", deck.dials.to_string());
    if let Some((width, height)) = deck.strip {
        add("Touch strip", format!("{width} x {height} pixels"));
    }
    let formats = [
        ("Key pictures", &facts.key_format),
        ("Strip pictures", &facts.strip_format),
    ];
    for (name, format) in formats {
        if let Some(format) = format {
            add(name, format.to_string());
        }
    }
    if let Some(usb) = &facts.usb {
        add("USB id", format!("{:04x}:{:04x}", usb.vendor, usb.product));
        add("USB name", format!("{} {}", usb.manufacturer, usb.name));
        add(
            "USB device",
            format!("{}, interface {}", usb.device, usb.interface),
        );
        if let Some(port) = &usb.port {
            add("USB port", port.clone());
        }
        if let Some(speed) = usb.speed {
            add("USB speed", format!("{speed} Mbit/s"));
        }
    }
    let slowed = if details.is_slowed {
        ", because the computer is busy"
    } else {
        ""
    };
    let (now, limit) = (traffic.pictures_per_second, details.limit);
    add(
        "Pictures",
        format!("{now} a second, at most {limit} of a part{slowed}"),
    );
    if let Some(processor) = details.processor {
        add("Processor", format!("{processor} % busy"));
    }
    let (pictures, size, dropped) = (traffic.pictures, traffic.bytes / 1024, traffic.dropped);
    add(
        "Sent",
        format!("{pictures} pictures, {size} KiB, {dropped} replaced before their turn"),
    );
    let (average, longest) = (traffic.average_ms, traffic.longest_ms);
    add(
        "Time for one",
        format!("{average:.1} ms, at most {longest:.1} ms"),
    );
    if let Some(error) = &traffic.last_error {
        add("Last problem", error.clone());
    }
    lines.join("\n")
}

/// A star marks the open one.
pub fn list<'a>(entries: impl IntoIterator<Item = (&'a str, String)>, open: &str) -> String {
    let entries: Vec<_> = entries.into_iter().collect();
    let width = entries.iter().map(|(_, name)| name.chars().count()).max();
    let width = width.unwrap_or_default();
    let lines = entries.iter().map(|(id, name)| {
        let mark = if *id == open { '*' } else { ' ' };
        format!("{mark} {name:<width$}  {id}")
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// Keys or dials as people count them.
pub fn counted(indexes: &[u8]) -> Vec<u32> {
    indexes.iter().map(|index| count(*index)).collect()
}

fn joined(indexes: &[u8]) -> String {
    let numbers = counted(indexes).into_iter();
    numbers
        .map(|number| number.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn place(place: Place) -> &'static str {
    match place {
        Place::Key => "a key",
        Place::Dial => "a dial",
        Place::Strip => "the strip",
    }
}

pub fn title(item: &Item) -> String {
    match &item.look.title {
        Some(title) => format!("{} ({})", item.action, title.replace('\n', " ")),
        None => item.action.clone(),
    }
}

fn dials(widget: &Widget) -> String {
    match widget.dials.len() {
        0 => String::new(),
        1 => format!(", dial {}", joined(&widget.dials)),
        _ => format!(", dials {}", joined(&widget.dials)),
    }
}

/// The dial or key that an item is linked to.
pub fn linked_to(link: Link) -> Spot {
    match link {
        Link::Key(key) => Spot::Key(key),
        Link::Dial(dial) => Spot::Dial(dial),
    }
}

fn row(place: &str, item: &Item, more: &str) -> String {
    let links = item.links.iter();
    let links: String = links
        .map(|link| format!(", linked to {}", linked_to(*link)))
        .collect();
    format!("{place:<10}  {}{more}{links}", title(item))
}

pub fn items(items: &[(Spot, &Item)]) -> String {
    let lines = items.iter().map(|(spot, item)| {
        let place = spot.to_string();
        format!("{}  {}", row(&place, item, ""), item.id)
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn places(
    keys: &BTreeMap<u8, Item>,
    dials_of: &BTreeMap<u8, Item>,
    strip: &[Widget],
) -> Vec<String> {
    let keys = keys.iter();
    let keys = keys.map(|(key, item)| row(&Spot::Key(*key).to_string(), item, ""));
    let own = dials_of.iter();
    let own = own.map(|(dial, item)| row(&Spot::Dial(*dial).to_string(), item, ""));
    let widgets = strip.iter().map(|widget| {
        let more = format!(", {} pixels{}", widget.width, dials(widget));
        row(&Spot::Strip(widget.x).to_string(), &widget.item, &more)
    });
    keys.chain(own).chain(widgets).collect()
}

fn on_page(page: &Page) -> Vec<String> {
    let mut lines = places(&page.keys, &page.dials, &page.strip);
    let background = page.strip_background.iter();
    lines.extend(background.map(|item| row("background", item, "")));
    for show in &page.shows {
        lines.push(format!("Slideshow {}", show_line(show)));
        lines.extend(slides(show).into_iter().map(|line| format!("  {line}")));
    }
    for block in &page.blocks {
        lines.push(format!("Conditions {}", heading(block)));
        for (ix, branch) in block.branches.iter().enumerate() {
            let otherwise = if branch.when.is_none() {
                ", otherwise"
            } else {
                ""
            };
            lines.push(format!("  Branch {}{otherwise}", ix + 1));
            lines.extend(
                on_branch(branch)
                    .into_iter()
                    .map(|line| format!("    {line}")),
            );
        }
    }
    lines
}

pub fn on_branch(branch: &Branch) -> Vec<String> {
    let mut lines = places(&branch.keys, &BTreeMap::new(), &branch.strip);
    let dial = branch.dial.iter();
    lines.extend(dial.map(|item| row("dial", item, "")));
    let background = branch.background.iter();
    lines.extend(background.map(|item| row("background", item, "")));
    lines
}

fn slides(show: &Show) -> Vec<String> {
    let mut lines = Vec::new();
    for (ix, slide) in show.slides.iter().enumerate() {
        let picture = slide.picture.as_ref();
        let picture = picture.map_or(String::new(), |picture| format!(", picture {picture}"));
        // Without a time of the slideshow, nothing changes by itself.
        let time = show.time_of(ix).filter(|_| slide.stay.is_some());
        let time = time.map_or(String::new(), |time| format!(", {time} s"));
        lines.push(format!("Slide {}{time}{picture}", ix + 1));
        let places = places(&slide.keys, &BTreeMap::new(), &slide.strip).into_iter();
        lines.extend(places.map(|line| format!("  {line}")));
    }
    lines
}

/// One line about a slideshow.
pub fn show_line(show: &Show) -> String {
    let mut parts = Vec::new();
    if !show.keys.is_empty() {
        parts.push(format!("keys {}", joined(&show.keys)));
    }
    if let Some(strip) = show.strip {
        parts.push(format!("strip {} to {}", strip.x, strip.range().end));
    }
    parts.push(format!("{} slides", show.slides.len()));
    parts.push(match show.every {
        Some(every) => format!("every {every} s"),
        None => "changes by hand".into(),
    });
    match show.runs {
        Runs::Short => parts.push("runs the action".into()),
        Runs::Held => parts.push("holds the action".into()),
        Runs::No => {}
    }
    for gesture in &show.changes_on {
        parts.push(match gesture {
            Gesture::Press => "next one on press".into(),
            Gesture::Tap => "next one on tap".into(),
            _ => continue,
        });
    }
    parts.push(format!(
        "{} {} ms",
        ChangeName(show.change.kind).name(),
        show.change.ms
    ));
    format!("{} ({}): {}", name_of(show), show.id, parts.join(", "))
}

pub fn show(show: &Show) -> String {
    let lines = [show_line(show)].into_iter().chain(slides(show));
    lines.collect::<Vec<_>>().join("\n")
}

pub fn profile(profile: &Profile) -> String {
    let mut lines = vec![format!("{} ({})", profile.name, profile.id)];
    let mut add = |heading: String, page: &Page| {
        lines.push(format!("\n{heading}"));
        lines.extend(on_page(page).into_iter().map(|line| format!("  {line}")));
    };
    for page in &profile.pages {
        let path = profile.path(&page.id);
        let names: Vec<_> = path.iter().map(|page| page.name.as_str()).collect();
        add(format!("{} ({})", names.join(" / "), page.id), page);
    }
    if !profile.pinned.is_empty() {
        add("Pinned to all pages".into(), &profile.pinned);
    }
    lines.join("\n")
}

/// Everything about one item.
pub fn item(
    heading: &str,
    item: &Item,
    widget: Option<&Widget>,
    size: KeySize,
    actions: &[ActionInfo],
) -> String {
    let mut lines = vec![heading.to_owned()];
    if let Some(widget) = widget {
        let end = widget.x.saturating_add(widget.width);
        lines.push(format!(
            "Strip       {} to {end}{}",
            widget.x,
            dials(widget)
        ));
    }
    if !size.is_one() {
        let KeySize { columns, rows } = size;
        lines.push(format!("Keys        {columns} wide, {rows} high"));
    }
    for link in &item.links {
        lines.push(format!("Linked to   {}", linked_to(*link)));
    }
    about(item, actions, &mut lines);
    let gesture = |when: Gesture| match when {
        Gesture::Press => "Press",
        Gesture::PressTwice => "Double press",
        Gesture::Turn => "Turn",
        Gesture::TurnPressed => "Press and turn",
        Gesture::Tap => "Tap",
        Gesture::Swipe => "Swipe",
    };
    let mut part = |heading: String, item: &Item| {
        let mut own = Vec::new();
        about(item, actions, &mut own);
        lines.push(format!("\n{heading}"));
        lines.extend(own.into_iter().map(|line| format!("  {line}")));
    };
    for extra in &item.extras {
        part(
            format!("Extra action: {}", gesture(extra.when)),
            &extra.item,
        );
    }
    if let Some(menu) = &item.menu {
        for (side, button) in [("left", &menu.left), ("right", &menu.right)] {
            if let Some(button) = button {
                part(format!("Menu: {side} button"), button);
            }
        }
    }
    lines.join("\n")
}

fn about(item: &Item, actions: &[ActionInfo], lines: &mut Vec<String>) {
    let info = actions.iter().find(|info| info.id == item.action);
    let name = info.map_or("no running plugin has it", |info| info.name.as_str());
    lines.push(format!("Action      {} ({name})", item.action));
    lines.push(format!("Id          {}", item.id));
    let look = &item.look;
    let looks = [
        ("Title", &look.title),
        ("Icon", &look.icon),
        ("Color", &look.color),
        ("Icon color", &look.icon_color),
        ("Background", &look.background),
        ("Accent", &look.accent),
        ("Font", &look.font),
    ];
    for (name, value) in looks {
        if let Some(value) = value {
            lines.push(format!("{name:<10}  {}", value.replace('\n', "\\n")));
        }
    }
    if let Some(effect) = look.effect {
        let effect = serde_json::to_value(effect).unwrap_or_default();
        lines.push(format!("Effect      {}", plain(&effect)));
    }
    if look.hide_title {
        lines.push("Title       hidden".into());
    }
    if let Value::Object(settings) = &item.settings {
        for (name, value) in settings {
            lines.push(format!("Setting     {name}={}", plain(value)));
        }
    }
}

pub fn actions<'a>(actions: impl Iterator<Item = &'a ActionInfo>) -> String {
    let actions: Vec<_> = actions.collect();
    let width = actions.iter().map(|info| info.id.len()).max().unwrap_or(0);
    let lines = actions
        .iter()
        .map(|info| format!("{:<width$}  {}: {}", info.id, info.category, info.name));
    lines.collect::<Vec<_>>().join("\n")
}

pub fn action(info: &ActionInfo) -> String {
    let places = info.places.iter().map(|own| place(*own));
    let mut lines = vec![format!("{} ({})", info.name, info.id)];
    if !info.note.is_empty() {
        lines.push(info.note.clone());
    }
    let places = places.collect::<Vec<_>>().join(", ");
    lines.push(format!("Fits on {places}"));
    if info.menu.is_some() {
        lines.push("Suggests buttons for item menu suggested".into());
    }
    if info.settings_page.is_some() {
        lines.push("Has a settings page, see plugin settings".into());
    }
    let width = info.fields.iter().map(|field| field.key.len()).max();
    let width = width.unwrap_or(0);
    for field in &info.fields {
        let default = match &field.default {
            Value::Null => String::new(),
            Value::String(text) if text.is_empty() => String::new(),
            value => format!(", {} by default", plain(value)),
        };
        lines.push(format!(
            "  {:<width$}  {}: {}{default}",
            field.key,
            field.label,
            allowed(field)
        ));
    }
    lines.join("\n")
}

pub fn statistics(statistics: &Statistics) -> String {
    let total = statistics.year.total();
    let mut lines = Vec::new();
    if !statistics.is_on {
        lines.push("It does not count now. usrdeckctl settings set statistics on".to_owned());
    }
    if statistics.year.days.is_empty() {
        lines.push(format!("There is nothing from {}.", statistics.year.year));
        return lines.join("\n");
    }
    let (hours, minutes) = (total.on / 3600, total.on / 60 % 60);
    lines.push(format!(
        "Year           {}, {} days",
        statistics.year.year,
        statistics.year.days.len()
    ));
    lines.push(format!("Connected      {hours} h {minutes} min"));
    lines.push(format!("Key presses    {}", total.key_presses()));
    lines.push(format!(
        "Dials          {} steps, about {:.1} m",
        total.steps(),
        meters(total.steps())
    ));
    lines.push(format!("Taps           {}", total.all_taps()));
    lines.push(format!("Swipes         {}", total.swipes));
    let mut keys: Vec<_> = total.keys.iter().collect();
    keys.sort_by_key(|(_, presses)| std::cmp::Reverse(**presses));
    for (key, presses) in keys.into_iter().take(5) {
        lines.push(format!("{:<13}  {presses}", Spot::Key(*key).to_string()));
    }
    for (dial, used) in &total.dials {
        lines.push(format!(
            "{:<13}  {} turns, {} presses",
            Spot::Dial(*dial).to_string(),
            used.turns,
            used.presses
        ));
    }
    let mut actions: Vec<_> = total.actions.iter().collect();
    actions.sort_by_key(|(_, uses)| std::cmp::Reverse(**uses));
    for (action, uses) in actions.into_iter().take(10) {
        lines.push(format!("{action}  {uses}"));
    }
    lines.join("\n")
}

pub fn plugins(plugins: &[PluginInfo]) -> String {
    if plugins.is_empty() {
        return "There are no plugins.".into();
    }
    let lines = plugins.iter().map(|plugin| {
        let state = match &plugin.problem {
            _ if plugin.removed => "removed",
            _ if plugin.changed => "off, because its files were changed. See plugin add",
            Some(problem) => problem.as_str(),
            None if plugin.running => "running",
            None => "stopped",
        };
        let origin = match plugin.kind {
            PluginKind::BuiltIn => ", comes with usrdeck",
            _ => "",
        };
        let (name, version, id) = (&plugin.name, &plugin.version, &plugin.id);
        format!("{name} {version} ({id}{origin}): {state}")
    });
    lines.collect::<Vec<_>>().join("\n")
}

pub fn plugin(plugin: &PluginInfo) -> String {
    let mut lines = vec![plugins(std::slice::from_ref(plugin))];
    if !plugin.author.is_empty() {
        lines.push(format!("Author      {}", plugin.author));
    }
    if let Some(options) = &plugin.options {
        if !options.status.is_empty() {
            lines.push(format!("Status      {}", options.status));
        }
        for field in &options.fields {
            let value = options.values.get(&field.key).unwrap_or(&field.default);
            lines.push(format!("Setting     {}={}", field.key, plain(value)));
        }
        for button in &options.buttons {
            let state = if button.is_on { "" } else { ", not now" };
            lines.push(format!(
                "Button      {} ({}){state}",
                button.id, button.label
            ));
        }
    }
    let is_allowed = |permission| {
        let granted = plugin.granted.as_ref();
        granted.is_some_and(|granted| granted.contains(permission))
    };
    lines.extend(plugin.wants.iter().map(|permission| {
        let state = if is_allowed(permission) {
            ""
        } else {
            ", not allowed yet"
        };
        format!("Asks for    {permission}{state}")
    }));
    let apis = plugin.apis.iter();
    lines.extend(apis.map(|api| format!("Offers      {}: {}", api.name, api.note)));
    lines.join("\n")
}

pub fn permissions(permissions: &[Permission]) -> String {
    if permissions.is_empty() {
        return "It asks for nothing. It can draw, and keep data of its own.".into();
    }
    let lines = permissions.iter().map(|permission| {
        let mark = if permission.is_dangerous() {
            "! "
        } else {
            "  "
        };
        format!("{mark}{permission}: {}", permission.text())
    });
    lines.collect::<Vec<_>>().join("\n")
}

pub fn code(all: &[CodeState]) -> String {
    if all.is_empty() {
        return "There is no code that needs permission.".into();
    }
    let names = |permissions: &[Permission]| {
        let names: Vec<_> = permissions.iter().map(Permission::to_string).collect();
        if names.is_empty() {
            "nothing".into()
        } else {
            names.join(", ")
        }
    };
    let lines = all.iter().map(|state| {
        let granted = match &state.granted {
            Some(granted) => format!("may use {}", names(granted)),
            None => "not allowed yet".into(),
        };
        let wants = names(&state.wants);
        format!(
            "{} ({}): asks for {wants}, {granted}",
            state.name, state.subject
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
        Event::Conditions(conditions) => format!("{} conditions available", conditions.len()),
        Event::Block(state) => match state.open {
            Some(open) => format!("If block {} shows branch {}", state.block, open + 1),
            None => format!("If block {} shows nothing", state.block),
        },
        Event::Picture { .. } => return None,
        Event::Input(input) => words(*input),
        Event::Decks(decks) => format!("{} decks connected", decks.len()),
        Event::Code(_) => "What code may do changed".into(),
        Event::Console(line) => {
            let place = line
                .line
                .map_or(String::new(), |number| format!(", line {number}"));
            format!("Page {}{place}: {}", line.item, line.text)
        }
        Event::Panel { item: Some(item) } => format!("{item} covers the touch strip"),
        Event::Panel { item: None } => "Nothing covers the touch strip".into(),
        Event::Browser(browser) if browser.enabled => "The plugin browser is on".into(),
        Event::Browser(_) => "The plugin browser is off".into(),
        Event::Installing(_) => return None,
        Event::Plugins(_) => "The list of plugins changed".into(),
        Event::Settings(_) => "Settings saved".into(),
        Event::Slide { show, index } => format!("Slide {} of {show}", index + 1),
        Event::Failed { item, message } => format!("Failed: {message} ({item})"),
        Event::Routines(all) => format!("{} routines saved", all.len()),
        Event::Routine(state) if state.is_running => format!("Routine {} runs", state.id),
        Event::Routine(state) => {
            let error = state.last.as_ref().and_then(|last| last.error.as_ref())?;
            format!("Routine {} failed: {error}", state.id)
        }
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
        let text = list([("a", "Games".into()), ("b", "OBS".into())], "b");
        assert_eq!(text, "  Games  a\n* OBS    b");
    }

    #[test]
    fn counts_from_one() {
        let text = event(&Event::Input(Input::DialTurn { dial: 0, steps: 2 }));
        assert_eq!(text.as_deref(), Some("Dial 1 turned by +2"));
    }
}
