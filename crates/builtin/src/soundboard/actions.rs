// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The actions for soundboards and their settings.

use serde_json::{Value, json};
use usrdeck_core::action::{ActionInfo, Choice, Field, FieldKind, Search};
use usrdeck_core::soundboard::Board;

use super::settings::sound_key;
use crate::dress::{long_field, progress_fields};
use crate::fields::{
    self, ALL, PICTURES, action, advanced, choice, help, note, number, only, switch, text,
};
use crate::known::Known;

const CATEGORY: &str = "Soundboard";
const GUIDE: &str = "soundboard/";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Play,
    Stop,
    Volume,
}

impl Kind {
    pub fn from_id(id: &str) -> Option<Self> {
        Some(match id.strip_prefix("soundboard/")? {
            "play" => Self::Play,
            "stop" => Self::Stop,
            "volume" => Self::Volume,
            _ => return None,
        })
    }
}

/// What can be chosen now.
pub struct Lists {
    pub boards: Vec<Board>,
    /// Chosen by items, but not there now.
    pub missing: Vec<Board>,
    /// By board, ids and names.
    pub sounds: Vec<(String, Known)>,
    pub outputs: Known,
}

impl Lists {
    pub fn name<'a>(&'a self, board: &'a str) -> &'a str {
        let mut all = self.boards.iter().chain(&self.missing);
        let found = all.find(|one| one.id == board);
        found.map_or(board, |one| &one.name)
    }

    pub fn known(&self, board: &str) -> Option<&Known> {
        let found = self.sounds.iter().find(|(id, _)| id == board);
        found.map(|(_, known)| known)
    }

    fn all(&self) -> impl Iterator<Item = &Board> {
        self.boards.iter().chain(&self.missing)
    }

    fn board_field(&self) -> Field {
        let option = |id: &str, name: &str, note: &str| Choice {
            value: json!(id),
            label: name.into(),
            note: note.into(),
        };
        let mut field = choice("board", "Soundboard", &[("", "usrdeck")]);
        if let FieldKind::Choice { options, .. } = &mut field.kind {
            options.extend(self.boards.iter().map(|one| option(&one.id, &one.name, "")));
            let missing = self.missing.iter();
            options.extend(missing.map(|one| option(&one.id, &one.name, "not there now")));
        }
        field.ask = true;
        field
    }
}

/// With minutes, such as `1:30`.
fn time(key: &str, label: &str) -> Field {
    text(key, label, "0:00")
}

fn own(field: Field) -> Field {
    only(field, "board", "")
}

pub fn infos(lists: &Lists) -> Vec<ActionInfo> {
    let guide = |info: ActionInfo| ActionInfo {
        help: Some(format!("https://deck.usrutils.org/guide/{GUIDE}")),
        ..info
    };
    vec![
        guide(action(
            "soundboard/play",
            "Play a sound",
            CATEGORY,
            "speaker-high",
            ALL,
            "Plays a sound of a soundboard. A dial changes its volume",
            play_fields(lists),
        )),
        guide(action(
            "soundboard/stop",
            "Stop all sounds",
            CATEGORY,
            "stop",
            ALL,
            "Stops what the soundboard plays",
            vec![
                lists.board_field(),
                own(note(
                    text("group", "Only the group", ""),
                    "Empty for all sounds",
                )),
            ],
        )),
        guide(action(
            "soundboard/volume",
            "Volume of the soundboard",
            CATEGORY,
            "speaker-simple-high",
            ALL,
            "Of all its sounds together. A dial changes it",
            volume_fields(lists),
        )),
    ]
}

fn volume_fields(lists: &Lists) -> Vec<Field> {
    let presses = [
        ("stop", "Stop all sounds"),
        ("up", "Louder"),
        ("down", "Quieter"),
        ("nothing", "Nothing"),
    ];
    let mut all = vec![
        lists.board_field(),
        choice("press", "When pressed", &presses),
        number("step", "Step", 5, (1, 25, 1)),
    ];
    all.extend(progress_fields());
    all
}

fn play_fields(lists: &Lists) -> Vec<Field> {
    let mut file = own(note(
        text("file", "File", ""),
        "OGG Vorbis, MP3, FLAC or WAV",
    ));
    file.kind = FieldKind::File {
        extensions: usrdeck_soundboard::ENDINGS.map(String::from).into(),
    };
    let mut all = vec![lists.board_field(), file];
    for board in lists.all() {
        let known = lists.known(&board.id).map(|known| known.list.as_slice());
        let options = known.unwrap_or_default().iter().map(|(id, name)| Choice {
            value: json!(id),
            label: name.clone(),
            note: String::new(),
        });
        let search = Search {
            placeholder: "Search for a sound…".into(),
            icon: "ph-bold:speaker-high".into(),
            ..Search::default()
        };
        let field = fields::search(&sound_key(&board.id), "Sound", options.collect(), search);
        all.push(only(field, "board", &board.id));
    }
    let presses = [
        ("again", "Play it from the start"),
        ("stop", "Stop it"),
        ("on-top", "Play it once more on top"),
        ("hold", "Play only while the key is held"),
    ];
    let silences = [
        ("nothing", "Nothing"),
        ("group", "Sounds of the same group"),
        ("all", "All other sounds"),
    ];
    let mut outputs = vec![(String::new(), "The usual output".to_owned())];
    outputs.extend(lists.outputs.list.iter().cloned());
    all.extend([
        own(choice("press", "Pressed while it plays", &presses)),
        own(switch("loop", "Repeat until it is stopped", false)),
        number("volume", "Volume", 100, (0, 100, 1)),
        own(choice("silences", "When it starts, stop", &silences)),
        own(only_group(text("group", "Group", ""))),
        own(help(
            note(
                choice("output", "Output", &outputs),
                "Others in a call hear it through a virtual device",
            ),
            "soundboard/#in-a-call",
        )),
        advanced(own(time("start", "Start at"))),
        advanced(own(note(
            time("end", "End at"),
            "0 for the end of the file",
        ))),
        advanced(own(seconds("fade_in", "Fade in"))),
        advanced(own(note(
            seconds("fade_out", "Fade out"),
            "Also when it is stopped",
        ))),
        advanced(own(note(
            decibels(),
            "Evens out sounds that are more or less loud, in dB",
        ))),
        advanced(switch("time", "Show the time left", false)),
        advanced(note(
            switch("cover", "Picture over the whole key", false),
            "For an icon that is a picture, such as a cover",
        )),
        advanced(long_field()),
    ]);
    all.extend(progress_fields());
    all
}

fn only_group(field: Field) -> Field {
    note(field, "A name that several sounds share, such as music")
}

fn seconds(key: &str, label: &str) -> Field {
    let mut field = number(key, label, 0, (0, 60, 1));
    field.kind = FieldKind::Number {
        min: 0.0,
        max: 60.0,
        step: 0.1,
    };
    field
}

fn decibels() -> Field {
    let mut field = number("boost", "Louder or quieter", 0, (0, 30, 1));
    field.kind = FieldKind::Number {
        min: -30.0,
        max: 30.0,
        step: 0.5,
    };
    field
}

/// For what has no picture on a dial.
pub fn has_picture(place: usrdeck_core::action::Place) -> bool {
    PICTURES.contains(&place)
}

/// The value of a choice, for the search.
pub fn option(id: &str, name: &str, group: &str) -> Choice {
    Choice {
        value: Value::from(id),
        label: name.into(),
        note: group.into(),
    }
}
