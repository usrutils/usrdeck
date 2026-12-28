// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::sync::mpsc::channel;

use serde_json::json;

use super::*;

#[test]
fn all_sounds_can_be_read_and_fit_together() {
    assert_eq!(SOUNDS.len(), 20);
    let whole: usize = SOUNDS.iter().map(|sound| sound.file.len()).sum();
    assert!(whole < 1024 * 1024, "{whole}");
    for sound in SOUNDS {
        let samples = decode::bytes(sound.file).unwrap();
        assert_eq!((samples.rate, samples.channels), (44_100, 1));
        let seconds = samples.list.len() as f32 / 44_100.0;
        assert!((1.5..10.0).contains(&seconds), "{}: {seconds}", sound.name);
        let peak = samples.list.iter().map(|one| one.unsigned_abs()).max();
        assert!((6000..30_000).contains(&peak.unwrap()), "{}", sound.name);
        // From the end to the start there is no step that one could hear.
        let step = i32::from(samples.list[0]) - i32::from(*samples.list.last().unwrap());
        assert!(step.abs() < 700, "{}: {step}", sound.name);
        // Vorbis works in blocks. The silence of a last one that is not full would be a gap.
        let tenth = 441;
        assert_eq!(samples.list.len() % tenth, 0, "{}", sound.name);
    }
}

#[test]
fn files_of_the_user_are_checked() {
    let folder = std::env::temp_dir().join(format!("usrdeck-alarms-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let bell = folder.join("bell");
    let known = SOUNDS.iter().find(|sound| sound.name == "bell").unwrap();
    std::fs::write(&bell, known.file).unwrap();
    assert!(!decode::file(&bell).unwrap().list.is_empty());
    std::fs::write(&bell, &known.file[..known.file.len() / 2]).unwrap();
    assert!(!decode::file(&bell).unwrap().list.is_empty(), "cut off");
    let other = folder.join("other");
    std::fs::write(&other, "This is a text. ".repeat(500)).unwrap();
    assert!(decode::file(&other).unwrap_err().contains("it is no OGG"));
    assert!(decode::file(&folder).unwrap_err().contains("is not a file"));
    assert!(decode::file(Path::new("/dev/zero")).is_err());
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn settings_name_the_sound() {
    let read = |settings: Value| Source::read(&settings);
    assert!(matches!(read(json!({})), Ok(None)));
    assert!(matches!(
        read(json!({"sound": "bell"})),
        Ok(Some(Source::Known(_)))
    ));
    let own = json!({"sound": "bell", "sound_file": "/a.mp3"});
    assert!(matches!(read(own), Ok(Some(Source::Own(_)))));
    let (send, problems) = channel();
    let wrong = json!({"sound": "../bell"});
    assert!(start(&wrong, move |problem| send.send(problem).unwrap()).is_none());
    assert_eq!(problems.recv().unwrap(), "There is no sound ../bell");
    for (settings, works) in [
        (json!({}), true),
        (json!({"sound_file": "/nowhere"}), false),
    ] {
        let (send, results) = channel();
        let alarm = try_out(&settings, move |result| send.send(result).unwrap());
        assert_eq!(alarm.is_none(), works);
        assert_eq!(results.recv().unwrap().is_ok(), works);
        assert!(alarm.is_none_or(|alarm| alarm.is_over()));
    }
}

#[test]
fn the_settings_have_all_sounds() {
    let fields = fields();
    let FieldKind::Choice { options, .. } = &fields[0].kind else {
        panic!("no choice");
    };
    assert_eq!(options.len(), SOUNDS.len() + 1);
    assert_eq!(
        (&options[0].value, &fields[0].default),
        (&json!(""), &json!(""))
    );
}

/// Plays a second of each sound that `USRDECK_SOUNDS` names, or of all.
#[test]
#[ignore = "can be heard, run it with a sound server of its own"]
fn sounds_on_this_computer() {
    let wanted = std::env::var("USRDECK_SOUNDS").unwrap_or_default();
    for sound in SOUNDS {
        if !wanted.is_empty() && !wanted.split(',').any(|name| name == sound.name) {
            continue;
        }
        let settings = json!({"sound": sound.name, "sound_volume": 100});
        let alarm = start(&settings, |problem| panic!("{problem}")).unwrap();
        std::thread::sleep(Duration::from_secs(3));
        alarm.stop();
        std::thread::sleep(Duration::from_millis(400));
        assert!(alarm.is_over(), "{}", sound.name);
    }
}
