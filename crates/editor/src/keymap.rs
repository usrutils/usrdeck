// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Which keys run which command. Keys are written like `ctrl-shift-c`, and the keys of a
//! sequence are separated by spaces, like `g g`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use gpui::{
    App, KeyBinding, KeyBindingContextPredicate, KeybindingKeystroke, Keystroke, OperatingSystem,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::keys::{COMMANDS, Command};

const OS: OperatingSystem = OperatingSystem::Linux;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Entry {
    Keys(Vec<String>),
    /// Somebody edited the file. It stays there until the shortcut is changed here.
    Broken(Value),
}

/// Only what differs from the standard, by the id of the command. An empty list is no shortcut.
/// Commands of another version of usrdeck stay in the file.
pub type Keymap = BTreeMap<String, Entry>;

thread_local! {
    // The interface runs on one thread; menus and tips can name keys without the settings.
    static NOW: RefCell<Keymap> = const { RefCell::new(Keymap::new()) };
}

pub fn command(id: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|command| command.id == id)
}

/// The keys of the user, if they can be used.
fn own_keys<'a>(keymap: &'a Keymap, id: &str) -> Option<&'a Vec<String>> {
    match keymap.get(id)? {
        Entry::Keys(keys) => keys.iter().all(|keys| is_valid(keys)).then_some(keys),
        Entry::Broken(_) => None,
    }
}

pub fn keys_of(keymap: &Keymap, command: &Command) -> Vec<String> {
    let standard = || command.keys.iter().map(|keys| (*keys).into()).collect();
    own_keys(keymap, command.id).map_or_else(standard, Clone::clone)
}

/// Stores new keys for a command, or nothing when they are the usual ones.
pub fn set_keys(keymap: &mut Keymap, command: &Command, keys: Vec<String>) {
    if keys == command.keys {
        keymap.remove(command.id);
    } else {
        keymap.insert(command.id.into(), Entry::Keys(keys));
    }
}

/// Own keys of commands that exist here.
pub fn changes(keymap: &Keymap) -> usize {
    keymap.keys().filter(|id| command(id).is_some()).count()
}

/// Names of keys that are more than one character.
const NAMED: [&str; 29] = [
    "back",
    "backspace",
    "copy",
    "cut",
    "delete",
    "down",
    "end",
    "enter",
    "escape",
    "find",
    "forward",
    "help",
    "home",
    "insert",
    "left",
    "menu",
    "new",
    "open",
    "pagedown",
    "pageup",
    "paste",
    "pause",
    "print",
    "right",
    "save",
    "space",
    "tab",
    "undo",
    "up",
];

fn is_key(key: &str) -> bool {
    let function_key = || {
        key.strip_prefix('f')
            .and_then(|number| number.parse::<u8>().ok())
            .is_some_and(|number| (1..=35).contains(&number))
    };
    key.chars().count() == 1 || NAMED.contains(&key) || function_key() || key.starts_with("xf86")
}

/// None when the text is not a valid shortcut.
fn parse(keys: &str) -> Option<Vec<Keystroke>> {
    let strokes = keys
        .split_whitespace()
        .map(|stroke| {
            let stroke = Keystroke::parse_with_os(stroke, OS).ok()?;
            // `a->x` sets the typed character, which only tests need.
            (stroke.key_char.is_none() && is_key(&stroke.key)).then_some(stroke)
        })
        .collect::<Option<Vec<_>>>()?;
    (!strokes.is_empty()).then_some(strokes)
}

pub fn is_valid(keys: &str) -> bool {
    parse(keys).is_some()
}

/// The text for keys that were pressed. None when they cannot be a shortcut.
pub fn write(strokes: &[Keystroke]) -> Option<String> {
    let text: Vec<_> = strokes.iter().map(|stroke| stroke.unparse(OS)).collect();
    let text = text.join(" ");
    // One dead key has no name, which would silently drop out of a sequence.
    parse(&text)
        .is_some_and(|parsed| parsed.len() == strokes.len())
        .then_some(text)
}

/// With shift, the system reports `>` instead of `shift-.`, here for the US layout.
fn shifted(key: &str) -> Option<&'static str> {
    const PLAIN: &str = "`1234567890-=[]\\;',./";
    const SHIFTED: &str = "~!@#$%^&*()_+{}|:\"<>?";
    let mut chars = key.chars();
    let (key, None) = (chars.next()?, chars.next()) else {
        return None;
    };
    let ix = PLAIN.find(key)?;
    SHIFTED.get(ix..=ix)
}

/// Two shortcuts are the same when this is the same.
fn same_form(keys: &str) -> Option<Vec<Keystroke>> {
    let mut strokes = parse(keys)?;
    for stroke in &mut strokes {
        if stroke.modifiers.shift
            && let Some(key) = shifted(&stroke.key)
        {
            stroke.modifiers.shift = false;
            stroke.key = key.into();
        }
    }
    Some(strokes)
}

pub fn same(a: &str, b: &str) -> bool {
    a == b || same_form(a).is_some_and(|a| Some(a) == same_form(b))
}

/// Whether the pressed keys run `keys`, or are the start of it.
pub fn starts_with(keys: &str, pressed: &[Keystroke]) -> bool {
    [parse(keys), same_form(keys)]
        .into_iter()
        .flatten()
        .any(|strokes| {
            pressed.len() <= strokes.len()
                && pressed.iter().zip(strokes).all(|(pressed, stroke)| {
                    pressed.should_match(&KeybindingKeystroke::from_keystroke(stroke))
                })
        })
}

/// The key would write something in a text field.
fn types_text(stroke: &Keystroke) -> bool {
    let modifiers = &stroke.modifiers;
    let is_plain = !modifiers.control && !modifiers.alt && !modifiers.platform;
    is_plain && (stroke.key.chars().count() == 1 || stroke.key == "space")
}

/// What is wrong with the entry in the file, in words for people.
pub fn problem(keymap: &Keymap, command: &Command) -> Option<String> {
    match keymap.get(command.id)? {
        Entry::Broken(_) => {
            Some("The entry in editor.toml is not a list of keys. The usual keys work.".into())
        }
        Entry::Keys(keys) => {
            let keys = keys.iter().find(|keys| !is_valid(keys))?;
            Some(format!(
                "editor.toml has {keys:?} here, which is not a key. The usual keys work."
            ))
        }
    }
}

/// Names in the file that are no command of this version.
pub fn unknown(keymap: &Keymap) -> Vec<&str> {
    let ids = keymap.keys().map(String::as_str);
    ids.filter(|id| command(id).is_none()).collect()
}

fn bindings(keymap: &Keymap, cx: &App) -> Vec<KeyBinding> {
    let mut bindings = Vec::new();
    // The last binding wins, so keys of the user win over the usual ones.
    let is_own = |command: &&Command| own_keys(keymap, command.id).is_some();
    let (own, usual): (Vec<_>, Vec<_>) = COMMANDS.iter().partition(is_own);
    for command in usual.into_iter().chain(own) {
        for keys in keys_of(keymap, command) {
            let Some(strokes) = same_form(&keys) else {
                continue;
            };
            let mut forms = vec![keys];
            forms.extend(write(&strokes).filter(|form| *form != forms[0]));
            let mut place = command.place.context().to_string();
            // In a text field, letters are text.
            if strokes.first().is_some_and(types_text) {
                place.push_str(" && !Input && !Code");
            }
            for form in forms {
                let place = KeyBindingContextPredicate::parse(&place).ok().map(Rc::new);
                match KeyBinding::load(&form, (command.action)(), place, false, None, cx) {
                    Ok(binding) => bindings.push(binding),
                    Err(error) => eprintln!("usrdeck: {}: {error}", command.name),
                }
            }
        }
    }
    bindings
}

/// Replaces all bindings of the app, so it counts at once and in every window.
pub fn apply(keymap: &Keymap, cx: &mut App) {
    let bindings = bindings(keymap, cx);
    cx.clear_key_bindings();
    cx.bind_keys(bindings);
    // Later ones win, so a field and an open menu keep their own keys.
    cx.bind_keys(crate::input::keys());
    cx.bind_keys(crate::code::keys());
    cx.bind_keys(crate::menu::keys());
    NOW.with_borrow_mut(|now| now.clone_from(keymap));
}

/// The first shortcut of a command, as people read it.
pub fn first_key(id: &str) -> Option<String> {
    let command = command(id);
    debug_assert!(command.is_some(), "{id}");
    let keys = NOW.with_borrow(|now| keys_of(now, command?).into_iter().next())?;
    Some(display(&keys))
}

/// A tip with the shortcut behind it.
pub fn with_key(text: &str, id: &str) -> String {
    match first_key(id) {
        Some(keys) => format!("{text}, {keys}"),
        None => text.into(),
    }
}

/// The other commands that have these keys in the same place.
pub fn others(keymap: &Keymap, command: &Command, keys: &str) -> Vec<&'static Command> {
    let others = COMMANDS.iter().filter(|other| {
        other.id != command.id
            && other.place.meets(command.place)
            && keys_of(keymap, other).iter().any(|other| same(other, keys))
    });
    others.collect()
}

/// `Ctrl+Shift+C`. Invalid keys are shown as they are.
pub fn display(keys: &str) -> String {
    let Some(strokes) = parse(keys) else {
        return keys.into();
    };
    let strokes = strokes.iter().map(|stroke| {
        let held = &stroke.modifiers;
        let held = [
            (held.control, "Ctrl+"),
            (held.alt, "Alt+"),
            (held.platform, "Super+"),
            (held.shift, "Shift+"),
        ];
        let held = held.into_iter().filter(|(held, _)| *held);
        let mut text: String = held.map(|(_, name)| name).collect();
        text.push_str(&key_name(&stroke.key));
        text
    });
    strokes.collect::<Vec<_>>().join(" ")
}

/// Whether a search finds these keys, as they are shown or as they are in the file.
pub fn is_found(keys: &str, query: &str) -> bool {
    let shown = display(keys).to_lowercase();
    !query.is_empty() && (shown.contains(query) || keys.to_lowercase().contains(query))
}

fn key_name(key: &str) -> String {
    match key {
        "up" => "↑".into(),
        "down" => "↓".into(),
        "left" => "←".into(),
        "right" => "→".into(),
        "escape" => "Esc".into(),
        "pageup" => "Page up".into(),
        "pagedown" => "Page down".into(),
        key if key.chars().count() == 1 => key.to_uppercase(),
        key => {
            let (first, rest) = key.split_at(1);
            first.to_uppercase() + rest
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;

    fn keymap(toml: &str) -> Keymap {
        toml_edit::de::from_str(toml).unwrap()
    }

    fn keys(keymap: &Keymap, id: &str) -> Vec<String> {
        keys_of(keymap, command(id).unwrap())
    }

    #[test]
    fn the_usual_keys_are_valid_and_mean_one_thing() {
        for command in COMMANDS {
            for keys in command.keys {
                assert!(is_valid(keys), "{keys}");
                let others = others(&Keymap::new(), command, keys);
                assert!(others.is_empty(), "{} {keys}", command.id);
            }
            let same = COMMANDS.iter().filter(|other| other.id == command.id);
            assert_eq!(same.count(), 1, "{}", command.id);
        }
    }

    #[test]
    fn own_keys_replace_the_usual_ones() {
        let mut map = keymap("undo = [\"u\"]\nredo = []\nfly = [\"f1\"]\n");
        assert_eq!(keys(&map, "undo"), ["u"]);
        assert!(keys(&map, "redo").is_empty());
        assert_eq!(keys(&map, "copy"), ["ctrl-c"]);
        assert_eq!(unknown(&map), ["fly"]);
        assert_eq!(changes(&map), 2);
        // Only what differs is kept, and what this version does not know.
        for id in ["undo", "redo"] {
            let command = command(id).unwrap();
            let usual = command.keys.iter().map(|keys| (*keys).into()).collect();
            set_keys(&mut map, command, usual);
        }
        assert_eq!(map, keymap("fly = [\"f1\"]"));
    }

    #[test]
    fn broken_entries_leave_the_usual_keys() {
        let text = "undo = 3\nredo = [\"ctrl-r\", \"entr\"]\ncopy = [\"ctrl-\"]\n";
        let map = keymap(text);
        assert_eq!(keys(&map, "undo"), ["ctrl-z"]);
        assert_eq!(keys(&map, "redo"), ["ctrl-shift-z", "ctrl-y"]);
        assert_eq!(keys(&map, "copy"), ["ctrl-c"]);
        let problem = |id: &str| problem(&map, command(id).unwrap());
        assert!(problem("redo").unwrap().contains("\"entr\""));
        assert!(problem("undo").is_some() && problem("copy").is_some());
        assert!(problem("cut").is_none());
        // They are still in the file for whoever wrote them.
        assert_eq!(keymap(&toml_edit::ser::to_string(&map).unwrap()), map);
    }

    #[gpui::test]
    fn applying_again_replaces(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let count = |cx: &App| cx.key_bindings().borrow().bindings().len();
            apply(&Keymap::new(), cx);
            let before = count(cx);
            apply(&keymap("undo = []"), cx);
            assert_eq!(count(cx), before - 1);
            assert_eq!(with_key("Undo", "undo"), "Undo");
            assert_eq!(with_key("Copy", "copy"), "Copy, Ctrl+C");
        });
    }

    #[test]
    fn finds_who_else_has_a_key() {
        let map =
            keymap("undo = [\"ctrl->\"]\ncopy = [\"ctrl-shift-.\"]\ncode-apply = [\"ctrl->\"]");
        let undo = command("undo").unwrap();
        let ids: Vec<_> = others(&map, undo, "ctrl->").iter().map(|c| c.id).collect();
        // The window for code never has the focus together with the deck.
        assert_eq!(ids, ["copy"]);
        let close = command("close-window").unwrap();
        assert_eq!(others(&map, close, "ctrl->").len(), 3);
    }

    #[test]
    fn shows_keys_for_people() {
        assert_eq!(display("shift-ctrl-c"), "Ctrl+Shift+C");
        assert_eq!(display("g g"), "G G");
        assert_eq!(display("alt-left"), "Alt+←");
        assert_eq!(display("ctrl--"), "Ctrl+-");
        assert_eq!(display("super-pageup"), "Super+Page up");
        assert_eq!(display("not a-key"), "not a-key");
    }

    #[test]
    fn matches_what_was_pressed() {
        let press = |keys: &str| {
            keys.split(' ')
                .map(|key| Keystroke::parse_with_os(key, OS).unwrap())
                .collect::<Vec<_>>()
        };
        assert!(starts_with("g g", &press("g")) && starts_with("g g", &press("g g")));
        assert!(!starts_with("g", &press("g g")) && !starts_with("shift-g", &press("g")));
        // What Linux reports for shift and the period key on a US keyboard.
        assert!(starts_with("ctrl-shift-.", &press("ctrl->")));
        assert_eq!(write(&press("ctrl-shift-a -")).unwrap(), "ctrl-shift-a -");
        assert_eq!(write(&press("ctrl")), None);
    }

    /// The tables in the docs come from `COMMANDS`. To write them again:
    /// `USRDECK_WRITE_DOCS=1 cargo test -p usrdeck docs_have_all_commands`
    #[test]
    fn docs_have_all_commands() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/customize/keys.md");
        let page = std::fs::read_to_string(path).unwrap();
        let mut groups: Vec<(&str, String)> = Vec::new();
        for command in COMMANDS {
            let known = groups.iter().position(|(group, _)| *group == command.group);
            let at = known.unwrap_or_else(|| {
                let head = "| Command | Name in the file | Keys |\n|---|---|---|\n";
                groups.push((command.group, head.into()));
                groups.len() - 1
            });
            let keys: Vec<_> = command
                .keys
                .iter()
                .map(|keys| format!("`{keys}`"))
                .collect();
            let row = format!(
                "| {} | `{}` | {} |\n",
                command.name,
                command.id,
                keys.join(" or ")
            );
            groups[at].1.push_str(&row);
        }
        let tables: Vec<_> = groups
            .iter()
            .map(|(group, table)| format!("### {group}\n\n{table}"))
            .collect();
        let (start, end) = ("<!-- commands -->\n", "<!-- /commands -->");
        let (before, rest) = page.split_once(start).unwrap();
        let (_, after) = rest.split_once(end).unwrap();
        let expected = format!("{before}{start}\n{}\n{end}{after}", tables.join("\n"));
        if std::env::var_os("USRDECK_WRITE_DOCS").is_some() {
            std::fs::write(path, &expected).unwrap();
        } else {
            assert_eq!(page, expected, "see above how to write the page again");
        }
    }
}
