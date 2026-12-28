// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use usrdeck_core::action::Only;

use super::*;

/// The action as the daemon has it, with these soundboards.
fn play(boards: &[(&str, &str)]) -> ActionInfo {
    let mut info = actions()[0].clone();
    info.id = "soundboard/play".into();
    info.name = "Play a sound".into();
    info.places = vec![Place::Key, Place::Dial, Place::Strip];
    let options = boards.iter().map(|(id, note)| Choice {
        value: json!(id),
        label: if id.is_empty() { "usrdeck" } else { id }.into(),
        note: (*note).into(),
    });
    let kind = FieldKind::Choice {
        options: options.collect(),
        search: None,
    };
    let mut board = field("board", json!(""), kind);
    board.ask = true;
    let mut file = field(
        "file",
        json!(""),
        FieldKind::File {
            extensions: Vec::new(),
        },
    );
    file.only = Some(Only {
        key: "board".into(),
        values: vec![json!("")],
    });
    let mut sound = field("sound_mixer", json!(false), FieldKind::Switch);
    sound.only = Some(Only {
        key: "board".into(),
        values: vec![json!("mixer")],
    });
    info.fields = vec![board, file, sound];
    info
}

fn open_with<'a>(cx: &'a mut TestAppContext, boards: &[(&str, &str)]) -> Test<'a> {
    let mut test = open(cx);
    let mut all = actions();
    all.push(play(boards));
    test.tell(News::Actions(all));
    test
}

fn board_of(test: &mut Test<'_>, key: u8) -> Option<serde_json::Value> {
    let page = test.page();
    let item = page.keys.get(&key)?;
    (item.action == "soundboard/play").then(|| item.settings["board"].clone())
}

#[gpui::test]
fn asks_which_soundboard(cx: &mut TestAppContext) {
    let mut test = open_with(cx, &[("", ""), ("mixer", ""), ("gone", "not there now")]);
    test.drag_to("action soundboard/play", "key 6", NONE);
    assert_eq!(board_of(&mut test, 6), None, "it waits for the answer");
    assert!(test.is_drawn("menu usrdeck") && !test.is_drawn("menu gone"));
    test.keys("escape");
    assert_eq!(board_of(&mut test, 6), None);

    test.drag_to("action soundboard/play", "key 6", NONE);
    test.click("menu mixer");
    assert_eq!(board_of(&mut test, 6), Some(json!("mixer")));
    assert!(test.is_drawn("switch sound_mixer") && !test.is_drawn("choose file"));

    // The last answer comes first, and the keyboard can say it.
    test.click("key 5");
    test.drag_to("action soundboard/play", "key 5", NONE);
    test.keys("down enter");
    assert_eq!(board_of(&mut test, 5), Some(json!("mixer")));

    test.keys("ctrl-z");
    assert_eq!(board_of(&mut test, 5), None, "one step");
}

#[gpui::test]
fn one_soundboard_is_no_question(cx: &mut TestAppContext) {
    let mut test = open_with(cx, &[("", ""), ("gone", "not there now")]);
    test.drag_to("action soundboard/play", "key 6", NONE);
    assert_eq!(board_of(&mut test, 6), Some(json!("")));
    assert!(test.is_drawn("choose file") && !test.is_drawn("switch sound_mixer"));
}

/// Files that can be played, with as little in them as possible.
fn sound_files(names: &[&str]) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("usrdeck-sounds-{}", spot::new_id()));
    for name in names {
        let path = folder.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let samples = [0_u8; 1600];
        let mut wav = Vec::new();
        wav.extend(b"RIFF");
        wav.extend((36 + samples.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16_u32.to_le_bytes());
        for word in [1_u16, 1] {
            wav.extend(word.to_le_bytes());
        }
        wav.extend(8000_u32.to_le_bytes());
        wav.extend(16000_u32.to_le_bytes());
        for word in [2_u16, 16] {
            wav.extend(word.to_le_bytes());
        }
        wav.extend(b"data");
        wav.extend((samples.len() as u32).to_le_bytes());
        wav.extend(samples);
        std::fs::write(path, wav).unwrap();
    }
    folder
}

impl Test<'_> {
    fn drop_paths(&mut self, spot: Spot, paths: &[PathBuf]) {
        let paths = gpui::ExternalPaths(paths.iter().cloned().collect());
        self.editor
            .update(self.cx, |this, cx| this.drop_files(spot, &paths, cx));
        self.cx.run_until_parked();
    }

    fn sound_titles(&mut self) -> Vec<String> {
        let page = self.page();
        let items = page.keys.values();
        let items = items.filter(|item| item.action == "soundboard/play");
        items.filter_map(|item| item.look.title.clone()).collect()
    }
}

#[gpui::test]
fn one_dropped_sound_goes_on_the_key(cx: &mut TestAppContext) {
    let mut test = open_with(cx, &[("", ""), ("mixer", "")]);
    let folder = sound_files(&["a.wav", "b.wav"]);
    let file = |test: &mut Test<'_>| test.page().keys[&6].settings["file"].clone();
    test.drop_paths(Spot::Key(6), &[folder.join("a.wav")]);
    assert_eq!(file(&mut test), json!(folder.join("a.wav")));
    assert_eq!(board_of(&mut test, 6), Some(json!("")));
    test.drop_paths(Spot::Key(6), &[folder.join("b.wav")]);
    assert_eq!(file(&mut test), json!(folder.join("b.wav")));
    test.keys("ctrl-z ctrl-z");
    assert!(!test.page().keys.contains_key(&6));
}

#[gpui::test]
fn a_dropped_folder_becomes_a_soundboard(cx: &mut TestAppContext) {
    let mut test = open_with(cx, &[("", "")]);
    test.cx.simulate_resize(size(px(1180.), px(1600.)));
    let folder = sound_files(&["1 horn.wav", "2 bell.wav", "deep/drum.wav"]);
    std::fs::write(folder.join("broken.wav"), "no sound").unwrap();
    let before = test.profile();
    test.drop_paths(Spot::Key(6), std::slice::from_ref(&folder));
    assert!(test.is_drawn("sound 2") && !test.is_drawn("sound 3"));
    assert!(test.is_drawn("left out"), "it says what cannot be played");
    assert!(test.is_drawn("preview 0") && test.is_drawn("preview 2"));
    assert_eq!(test.profile(), before, "nothing is in it yet");

    // Another name, and one less.
    test.click("rename sound 0");
    test.cx.simulate_input("Loud");
    test.keys("enter");
    test.click("remove sound 1");
    assert!(!test.is_drawn("sound 2"));
    test.click("Color One per folder");
    test.click("button Create");
    assert_eq!(test.sound_titles().len(), 2);
    assert!(test.sound_titles().contains(&"Loud".to_string()));
    let profile = test.profile();
    assert_eq!(profile.soundboards.len(), 1);
    assert_eq!(profile.pages.len(), before.pages.len() + 1);

    // It can be changed later, all in one step.
    let id = profile.soundboards[0].id.clone();
    test.editor
        .update(test.cx, |this, cx| this.change_soundboard(&id, cx));
    test.cx.run_until_parked();
    assert!(!test.is_drawn("soundboard name"));
    test.click("Names on the keys");
    test.click("button Save");
    let hidden = |test: &mut Test<'_>| {
        let page = test.page();
        let mut keys = page.keys.values();
        keys.any(|item| item.action == "soundboard/play" && item.look.hide_title)
    };
    assert!(hidden(&mut test));
    test.keys("ctrl-z");
    assert!(!hidden(&mut test));
    test.keys("ctrl-z");
    assert_eq!(test.profile(), before);
}

#[gpui::test]
fn a_soundboard_of_a_plugin(cx: &mut TestAppContext) {
    let mut test = open_with(cx, &[("", ""), ("mixer", "")]);
    test.cx.simulate_resize(size(px(1180.), px(1600.)));
    test.editor.update(test.cx, |this, cx| {
        this.new_soundboard(soundboard::Goes::NewPages, Vec::new(), cx)
    });
    test.cx.run_until_parked();
    test.calls();
    test.click("button From mixer");
    let asks = |call: &Call| matches!(call, Call::Sounds { board } if board == "mixer");
    assert!(test.calls().iter().any(asks));
    let sounds = json!([{"id": "x", "name": "Horn"}, {"id": "y", "name": "Bell"}]);
    let sounds = serde_json::from_value(sounds).unwrap();
    test.tell(News::Sounds("another".into(), Err("too late".into())));
    test.tell(News::Sounds("mixer".into(), Ok(sounds)));
    assert!(test.is_drawn("sound 1") && !test.is_drawn("copy sounds"));
    test.click("place Free keys");
    assert!(!test.is_drawn("controls for pages"));
    test.click("button Create");
    assert_eq!(test.sound_titles().len(), 2);
    // Escape closes the next one, and nothing is left of it.
    let before = test.profile();
    test.editor.update(test.cx, |this, cx| {
        this.new_soundboard(soundboard::Goes::NewProfile, Vec::new(), cx)
    });
    test.cx.run_until_parked();
    assert!(test.is_drawn("soundboard head"));
    test.keys("escape");
    assert!(!test.is_drawn("soundboard head"));
    assert_eq!(test.profile(), before);
}

#[gpui::test]
fn a_folder_can_be_left(cx: &mut TestAppContext) {
    let mut test = open_with(cx, &[("", "")]);
    test.cx.simulate_resize(size(px(1180.), px(1800.)));
    let folder = sound_files(&["a.wav", "b.wav"]);
    test.drop_paths(Spot::Key(6), &[folder.join("a.wav"), folder.join("b.wav")]);
    test.click("place Folder");
    test.click("button Create");
    let page = test.page();
    assert!(page.parent.is_some());
    assert_eq!(page.keys[&0].action, "builtin/folder-back");
    assert_eq!(test.sound_titles().len(), 2);
}

#[gpui::test]
fn an_export_asks_about_the_sounds(cx: &mut TestAppContext) {
    let mut test = open_with(cx, &[("", "")]);
    let export = |test: &mut Test<'_>| {
        test.editor.update_in(test.cx, |this, window, cx| {
            this.ask_and_export(usrdeck_convert::Format::Usrdeck, window, cx)
        });
        test.cx.run_until_parked();
    };
    export(&mut test);
    assert!(!test.is_drawn("menu Without the sound files"));
    assert!(test.cx.did_prompt_for_new_path());
    let file = test.file.with_file_name("plain.json");
    test.cx.simulate_new_path_selection(|_| Some(file));

    let folder = sound_files(&["a.wav"]);
    test.drop_paths(Spot::Key(6), &[folder.join("a.wav")]);
    export(&mut test);
    assert!(
        !test.cx.did_prompt_for_new_path(),
        "it waits for the answer"
    );
    assert!(test.is_drawn("menu With the sound files, 2 kB"));
}

/// Prints how long the window takes with a large soundboard. Only useful with `--release`, where
/// nothing can be clicked by its name.
#[cfg(target_os = "linux")]
#[gpui::test]
#[ignore = "measures time"]
fn many_sounds_are_quick(cx: &mut TestAppContext) {
    let mut test = open_with(cx, &[("", "")]);
    let sound = |ix: usize| usrdeck_core::soundboard::Sound {
        source: format!("/sounds/{}/{ix}.ogg", ix % 40),
        name: format!("Sound {ix}"),
        group: format!("Folder {}", ix % 40),
        ..Default::default()
    };
    let sounds: Vec<_> = (0..5000).map(sound).collect();
    let mut last = Instant::now();
    let mut time = |what: &str| {
        println!("{what}: {:.1} ms", last.elapsed().as_secs_f64() * 1e3);
        last = Instant::now();
    };
    test.editor.update(test.cx, |this, cx| {
        this.new_soundboard(soundboard::Goes::NewPages, Vec::new(), cx);
        this.take_sounds(sounds, cx);
    });
    test.cx.run_until_parked();
    time("pages made and drawn");
    test.editor
        .update(test.cx, |this, cx| this.try_soundboard_for_tests(cx));
    test.cx.run_until_parked();
    time("other pages and colors");
    test.cx.refresh().unwrap();
    test.cx.run_until_parked();
    time("drawn again");
    test.editor
        .update(test.cx, |this, cx| this.finish_soundboard(cx));
    test.cx.run_until_parked();
    time("created");
    test.editor
        .update(test.cx, |this, cx| this.select(vec![Spot::Key(1)], cx));
    test.cx.run_until_parked();
    time("a key selected");
    test.keys("delete");
    time("a key deleted");
    test.keys("ctrl-z");
    time("undone");
    test.cx.refresh().unwrap();
    test.cx.run_until_parked();
    time("drawn again");
}
