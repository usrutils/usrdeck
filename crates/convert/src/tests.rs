// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::io::Write;

use serde_json::{Value, json};
use usrdeck_core::model::{Extra, FORMAT, Gesture, Item, Look, Menu, Page, Widget};
use usrdeck_core::show::{Show, Slide, Stretch};
use zip::write::SimpleFileOptions;

use super::*;

/// Pictures are known by their content and not by their ending.
const PICTURE: &[u8] = br##"<svg viewBox="0 0 4 2"><path d="M0 0h2v2z" fill="#f00"/></svg>"##;

struct Place(tempfile::TempDir);

impl Place {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn path(&self, name: &str) -> PathBuf {
        let path = self.0.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        path
    }

    fn write(&self, name: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.path(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn import(&self, path: &Path) -> Result<Imported, String> {
        import_into(path, &self.store())
    }

    fn export(&self, profile: &Profile, format: Format, path: &Path) -> Result<Report, String> {
        export_from(profile, format, path, &self.store())
    }

    fn store(&self) -> Store {
        Store::at(self.0.path().join("pictures"), self.0.path().join("none"))
    }

    /// The name that the picture of these tests gets.
    fn picture(&self) -> Option<String> {
        Some(self.store().add(PICTURE, "").unwrap())
    }

    fn zip(&self, name: &str, files: &[(&str, &[u8])]) -> PathBuf {
        let mut archive = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, bytes) in files {
            archive
                .start_file(*name, SimpleFileOptions::default())
                .unwrap();
            archive.write_all(bytes).unwrap();
        }
        self.write(name, archive.finish().unwrap().into_inner())
    }
}

fn item(id: &str, action: &str, settings: Value) -> Item {
    Item {
        id: id.into(),
        action: action.into(),
        settings,
        look: Look::default(),
        extras: Vec::new(),
        menu: None,
        links: Vec::new(),
        size: usrdeck_core::span::KeySize::default(),
    }
}

fn profile(place: &Place) -> Profile {
    let picture = place.write("play.png", PICTURE);
    let mut play = item(
        "a",
        "com.example.music/com.example.music.play",
        json!({"list": 7}),
    );
    play.look = Look {
        title: Some("Play".into()),
        icon: Some(picture.to_string_lossy().into_owned()),
        color: Some("#ff8800".into()),
        background: None,
        hide_title: true,
        ..Look::default()
    };
    Profile {
        format: FORMAT,
        id: "music".into(),
        name: "Music".into(),
        pages: vec![Page {
            id: "7c1f6a52-6d31-4c57-9d5c-0c1f8f1f2b11".into(),
            name: "First".into(),
            keys: [
                (5, play),
                (0, item("b", "builtin/made-up", json!({"x": [1, 2]}))),
            ]
            .into(),
            dials: [].into(),
            strip: vec![foreign::widget(
                2,
                item(
                    "c",
                    "com.example.mixer/com.example.mixer.level",
                    json!({"to": "mic"}),
                ),
            )],
            ..Page::default()
        }],
        pinned: Page::default(),
        soundboards: Vec::new(),
    }
}

/// Ids are new after an import, and a picture is somewhere else.
fn comparable(place: &Place, profile: &Profile) -> Value {
    let mut value = serde_json::to_value(profile).unwrap();
    value["id"] = Value::Null;
    for page in value["pages"].as_array_mut().unwrap() {
        page["id"] = Value::Null;
    }
    fn clean(value: &mut Value, picture: &Value) {
        match value {
            Value::Object(object) => {
                if object.contains_key("action") {
                    object.remove("id");
                }
                if let Some(Value::String(icon)) = object.get("icon")
                    && usrdeck_core::paths::is_path(icon)
                {
                    assert_eq!(std::fs::read(icon).unwrap(), PICTURE);
                    object.insert("icon".into(), picture.clone());
                }
                object.values_mut().for_each(|it| clean(it, picture));
            }
            Value::Array(list) => list.iter_mut().for_each(|it| clean(it, picture)),
            _ => {}
        }
    }
    clean(&mut value, &place.picture().into());
    value
}

#[test]
fn every_format_survives_a_round_trip() {
    for format in Format::ALL {
        let place = Place::new();
        let before = profile(&place);
        let path = place.path(&format!("out/Music.{}", format.extension()));
        let report = place.export(&before, format, &path).unwrap();
        assert_eq!(report.files, std::slice::from_ref(&path));
        let after = place.import(&path).unwrap();
        assert_eq!(after.notes, [""; 0], "{format:?}");
        let mut expected = comparable(&place, &before);
        let mut found = comparable(&place, &after.profiles[0]);
        if matches!(format, Format::OpenDeck | Format::MandoDeck) {
            // A page has no name there.
            for value in [&mut expected, &mut found] {
                value["pages"][0]["name"] = Value::Null;
            }
        }
        assert_eq!(found, expected, "{format:?}");
        assert_ne!(after.profiles[0].id, before.id);
    }
}

#[test]
fn wide_widgets_become_dials_elsewhere() {
    let place = Place::new();
    let mut profile = profile(&place);
    profile.pages[0].strip = vec![Widget {
        x: 0,
        width: 600,
        dials: vec![0, 1],
        item: item("w", "com.example.a/com.example.a.b", Value::Null),
    }];
    let path = place.path("wide.streamDeckProfile");
    let report = place.export(&profile, Format::Elgato, &path).unwrap();
    assert!(report.notes.iter().any(|note| note.contains("a quarter")));
    let after = place.import(&path).unwrap().profiles.remove(0);
    let widget = &after.pages[0].strip[0];
    assert_eq!(
        (widget.x, widget.width, &widget.dials[..]),
        (0, 200, &[0][..])
    );
}

#[test]
fn pages_become_files_and_never_replace_others() {
    let place = Place::new();
    let mut profile = profile(&place);
    profile.pages.push(Page {
        id: "two".into(),
        ..Page::default()
    });
    let path = place.path("Music.json");
    let report = place.export(&profile, Format::OpenDeck, &path).unwrap();
    assert_eq!(report.files, [path.clone(), place.path("Music 2.json")]);
    std::fs::remove_file(&path).unwrap();
    place.export(&profile, Format::OpenDeck, &path).unwrap_err();
    assert!(!path.exists());
}

fn opendeck_slot(image: &str) -> Value {
    let state = |image: &str, text: &str| {
        json!({"image": image, "text": text, "show": true, "colour": "#FFFFFF",
               "background_colour": "#102030"})
    };
    json!({
        "action": {
            "name": "Play", "uuid": "com.example.music.play", "plugin": "com.example.music.sdPlugin",
            "icon": "plugins/com.example.music.sdPlugin/play.png",
            "states": [state("plugins/com.example.music.sdPlugin/play.png", "")],
        },
        "context": "Keypad.1.0",
        "states": [state(image, "Go")],
        "current_state": 0,
        "settings": {"list": 7},
        "children": null,
    })
}

#[test]
fn reads_opendeck_folders_with_pictures() {
    let place = Place::new();
    let profile = |image: &str| {
        json!({"keys": [null, opendeck_slot(image)], "sliders": [null, opendeck_slot(image)],
               "infobars": []})
        .to_string()
    };
    place.write("images/deck/Work/Keypad.1.0/0.png", PICTURE);
    place.write("deck/secret.png", PICTURE);
    place.write("profiles/deck.json", r#"{"selected_profile": "Work"}"#);
    place.write("profiles/deck/Work.json", profile("0.png"));
    let usual = "plugins/com.example.music.sdPlugin/play.png";
    place.write("profiles/deck/Usual.json", profile(usual));
    let after = place.import(&place.path("profiles")).unwrap();
    assert_eq!(after.notes, [""; 0]);
    let names: Vec<_> = after.profiles.iter().map(|it| it.name.as_str()).collect();
    assert_eq!(names, ["Usual", "Work"]);
    let page = &after.profiles[1].pages[0];
    let key = &page.keys[&1];
    assert_eq!(key.action, "com.example.music/com.example.music.play");
    assert_eq!(key.look.title.as_deref(), Some("Go"));
    assert_eq!(key.look.color, None);
    assert_eq!(key.look.background.as_deref(), Some("#102030"));
    assert_eq!(key.look.icon, place.picture());
    assert_eq!((page.strip[0].x, page.strip[0].width), (200, 200));
    assert_eq!(page.dial(1).unwrap().settings, json!({"list": 7}));
    // The plugin brings its own picture.
    assert_eq!(after.profiles[0].pages[0].keys[&1].look.icon, None);
}

#[test]
fn pictures_outside_the_settings_folder_are_left_out() {
    let place = Place::new();
    let secret = place.write("secret.png", PICTURE);
    for image in ["../secret.png", secret.to_str().unwrap()] {
        let profile = json!({"keys": [opendeck_slot(image)], "sliders": []}).to_string();
        let path = place.write("config/profiles/deck/Bad.json", profile);
        let after = place.import(&path).unwrap();
        assert_eq!(after.profiles[0].pages[0].keys[&0].look.icon, None);
        assert_eq!(after.notes.len(), 1);
    }
}

fn elgato_files(page: &Value) -> Vec<(String, Vec<u8>)> {
    let root = "AAAAAAAA-0000-4000-8000-000000000000.sdProfile";
    let first = "bbbbbbbb-0000-4000-8000-000000000001";
    let folder = "cccccccc-0000-4000-8000-000000000002";
    let manifest = json!({"Device": {"Model": "20GAA9901"}, "Name": "Studio", "Version": "3.0",
        "Pages": {"Current": first, "Default": first, "Pages": [first]}});
    let child = json!({"Controllers": [{"Type": "Keypad", "Actions": {
        "0,0": {"UUID": "com.example.a.b", "Settings": null, "States": [{}]},
        "1,0": {"UUID": "com.elgato.streamdeck.profile.backtoparent", "Settings": {}}}}]});
    let page_path = |id: &str| format!("{root}/Profiles/{}", id.to_uppercase());
    vec![
        (format!("{root}/manifest.json"), manifest.to_string().into()),
        (
            format!("{}/manifest.json", page_path(first)),
            page.to_string().into(),
        ),
        (
            format!("{}/Images/A.png", page_path(first)),
            PICTURE.to_vec(),
        ),
        (
            format!("{}/manifest.json", page_path(folder)),
            child.to_string().into(),
        ),
    ]
}

fn zip_of(place: &Place, files: &[(String, Vec<u8>)]) -> PathBuf {
    let files: Vec<_> = files
        .iter()
        .map(|(name, it)| (name.as_str(), &it[..]))
        .collect();
    place.zip("a.streamDeckProfile", &files)
}

#[test]
fn reads_elgato_pages_folders_and_steps() {
    let place = Place::new();
    let steps =
        json!([{"Actions": [{"UUID": "com.example.a.b", "States": [{"Image": "Images/A.png"}]}]}]);
    let page = json!({"Name": "Main", "Controllers": [
        {"Type": "Keypad", "Actions": {
            "1,2": {"UUID": "com.example.a.b", "Plugin": {"UUID": "com.example.a"}, "Name": "Both",
                "Settings": {"n": 1}, "State": 0, "Actions": steps,
                "States": [{"Title": "Hi", "Image": "Images/A.png", "ShowTitle": false}]},
            "0,0": {"UUID": "com.elgato.streamdeck.profile.openchild",
                "Settings": {"ProfileUUID": "CCCCCCCC-0000-4000-8000-000000000002"}},
            "x": {"UUID": "com.example.a.b"}}},
        {"Type": "Encoder", "Actions": null}]});
    let after = place.import(&zip_of(&place, &elgato_files(&page))).unwrap();
    let profile = &after.profiles[0];
    assert_eq!(profile.name, "Studio");
    assert_eq!(profile.pages.len(), 2);
    let [main, folder] = &profile.pages[..] else {
        panic!("{:?}", profile.pages);
    };
    assert_eq!(main.keys[&0].action, "builtin/folder");
    assert_eq!(main.keys[&0].settings, json!({"page": folder.id}));
    assert_eq!(folder.keys[&1].action, "builtin/folder-back");
    assert_eq!(folder.parent.as_ref(), Some(&main.id));
    let key = &main.keys[&11];
    assert_eq!(key.action, "com.example.a/com.example.a.b");
    assert!(key.look.hide_title && key.look.icon.is_some());
    // Unknown place, steps and another deck.
    assert_eq!(after.notes.len(), 3, "{:?}", after.notes);

    // The steps come back in the format that they are from.
    let out = place.path("b.streamDeckProfile");
    let mut small = profile.clone();
    let key = small.pages[0].keys.remove(&11).unwrap();
    small.pages[0].keys.insert(0, key.clone());
    place.export(&small, Format::Elgato, &out).unwrap();
    let again = place.import(&out).unwrap();
    assert_eq!(again.profiles[0].pages[0].keys[&0].settings, key.settings);
    assert!(key.settings["elgato:actions"][0]["Actions"][0]["States"][0]["Image"].is_null());
}

/// Such as a photo, a long GIF or a video next to the keys.
#[test]
fn large_files_do_not_stop_an_elgato_profile() {
    let place = Place::new();
    let key = |image: &str| json!({"UUID": "com.example.a.b", "States": [{"Image": image}]});
    let page = json!({"Controllers": [{"Type": "Keypad", "Actions": {
        "0,0": key("Images/A.png"), "1,0": key("Images/B.gif"), "2,0": key("Images/C.bmp"),
    }}]});
    let mut files = elgato_files(&page);
    let picture = |ending: &str, bytes: Vec<u8>| {
        let (name, _) = files
            .iter()
            .find(|(name, _)| name.ends_with("A.png"))
            .unwrap();
        (name.replace("A.png", ending), bytes)
    };
    // A bitmap with 2600 x 2600 pixels.
    let mut large = b"BM".to_vec();
    for number in [0_u32, 0, 54, 40, 2600, 2600, 24 << 16 | 1, 0, 0, 0, 0, 0, 0] {
        large.extend(number.to_le_bytes());
    }
    large.resize(54 + 2600 * 2600 * 3, 90);
    let mut huge = b"GIF89a".to_vec();
    huge.resize(129 * 1024 * 1024, 0);
    let more = [
        picture("B.gif", huge),
        picture("C.bmp", large),
        picture("D.mp4", vec![7; 30 * 1024 * 1024]),
    ];
    files.extend(more);
    let imported = place.import(&zip_of(&place, &files)).unwrap();
    let keys = &imported.profiles[0].pages[0].keys;
    assert_eq!(keys.len(), 3);
    assert!(
        keys[&0].look.icon.is_some() && keys[&2].look.icon.is_some(),
        "{:?}",
        imported.notes
    );
    assert!(keys[&1].look.icon.is_none());
    let too_large = "Left out pictures that are too large: 1.";
    assert!(
        imported.notes.iter().any(|note| note == too_large),
        "{:?}",
        imported.notes
    );
}

#[test]
fn bad_archives_are_refused() {
    let place = Place::new();
    let outside = place.zip("a", &[("x/../../evil", b"x")]);
    assert!(
        place
            .import(&outside)
            .unwrap_err()
            .contains("forbidden path")
    );
    let absolute = place.zip("b", &[("/etc/evil", b"x")]);
    assert!(
        place
            .import(&absolute)
            .unwrap_err()
            .contains("forbidden path")
    );
    let large = place.zip("c", &[("a.json", &vec![0; 17 * 1024 * 1024])]);
    assert!(
        place
            .import(&large)
            .unwrap_err()
            .contains("unpacks to more")
    );
    let names: Vec<_> = (0..10_001).map(|number| number.to_string()).collect();
    let many: Vec<_> = names.iter().map(|name| (name.as_str(), &b""[..])).collect();
    assert!(
        place
            .import(&place.zip("d", &many))
            .unwrap_err()
            .contains("too many")
    );
    assert!(place.import(&place.zip("e", &[("a", b"x")])).is_err());
    assert!(
        place
            .import(&place.write("f", b"PK\x03\x04 cut off"))
            .is_err()
    );
    assert!(place.import(&place.write("g", b"{}")).is_err());
    assert!(!place.0.path().join("pictures").exists());
}

#[test]
fn own_files_cannot_name_pictures_of_the_reader() {
    let place = Place::new();
    let mut profile = profile(&place);
    let path = place.path("a.usrdeckprofile");
    place.export(&profile, Format::Usrdeck, &path).unwrap();
    let mut file: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    file["profile"]["pages"][0]["keys"]["5"]["look"]["icon"] = "/etc/passwd".into();
    let after = place.import(&place.write("b", file.to_string())).unwrap();
    assert_eq!(after.profiles[0].pages[0].keys[&5].look.icon, None);
    assert!(file["format"] == 1 && file["app"].is_string());
    // One from before there was `format` works too.
    file.as_object_mut().unwrap().remove("format");
    file.as_object_mut().unwrap().remove("app");
    let older = place.import(&place.write("older", file.to_string()));
    assert_eq!(older.unwrap().profiles.len(), 1);
    file["usrdeck"] = 99.into();
    let newer = place.import(&place.write("c", file.to_string()));
    assert!(newer.unwrap_err().contains("newer usrdeck"));

    // A name from an icon pack stays, a missing picture is reported.
    let look = &mut profile.pages[0].keys.get_mut(&5).unwrap().look;
    look.icon = Some("ph-bold:play".into());
    assert_eq!(
        place
            .export(&profile, Format::Usrdeck, &path)
            .unwrap()
            .notes
            .len(),
        0
    );
    let after = place.import(&path).unwrap();
    let look = &after.profiles[0].pages[0].keys[&5].look;
    assert_eq!(look.icon.as_deref(), Some("ph-bold:play"));
    profile.pages[0].keys.get_mut(&5).unwrap().look.icon = Some("/nowhere.png".into());
    assert_eq!(
        place
            .export(&profile, Format::Usrdeck, &path)
            .unwrap()
            .notes
            .len(),
        1
    );
}

#[test]
fn widgets_of_own_files_never_overlap() {
    let place = Place::new();
    let mut profile = profile(&place);
    let mut second = profile.pages[0].strip[0].clone();
    second.x += 100;
    profile.pages[0].strip.push(second);
    let path = place.path("a.usrdeckprofile");
    place.export(&profile, Format::Usrdeck, &path).unwrap();
    let after = place.import(&path).unwrap();
    assert_eq!(after.profiles[0].pages[0].strip.len(), 1);
    assert_eq!(after.notes.len(), 1);
}

/// A folder in a folder, something pinned, a slideshow, a menu and an added action.
fn rich(place: &Place) -> Profile {
    let mut profile = profile(place);
    let picture = place.path("play.png").to_string_lossy().into_owned();
    let open = |id: &str, page: &str| item(id, "builtin/folder", json!({"page": page}));
    let page = |id: &str, parent: &str| Page {
        id: id.into(),
        parent: Some(parent.into()),
        keys: [(
            0,
            item(&format!("{id}-back"), "builtin/folder-back", Value::Null),
        )]
        .into(),
        ..Page::default()
    };
    let mut button = item("m", "builtin/page", json!({"to": "deep"}));
    button.look.icon = Some(picture.clone());
    let first = profile.pages[0].id.clone();
    let mut folder = page("folder", &first);
    folder.keys.insert(1, open("o2", "deep"));
    folder.keys.get_mut(&1).unwrap().size.columns = 2;
    let main = &mut profile.pages[0];
    main.keys.insert(1, open("o1", "folder"));
    main.strip[0].item.menu = Some(Menu {
        left: Some(Box::new(button)),
        right: None,
    });
    main.strip[0].item.extras.push(Extra {
        when: Gesture::Turn,
        item: item("e", "builtin/folder", json!({"page": "folder"})),
    });
    let slide = |id: &str| Slide {
        keys: [(3, item(id, "com.example.a/com.example.a.b", Value::Null))].into(),
        strip: Vec::new(),
        picture: Some(picture.clone()),
        stay: Some(20),
    };
    main.shows.push(Show {
        id: "show".into(),
        keys: vec![2, 3],
        strip: Some(Stretch { x: 0, width: 200 }),
        changes_on: vec![Gesture::Press],
        slides: vec![slide("s1"), slide("s2")],
        ..Show::default()
    });
    profile.pages.extend([folder, page("deep", "folder")]);
    profile.pinned.keys.insert(7, open("p", "folder"));
    profile
}

fn check_ids(profile: &Profile) {
    let items = profile.all_pages().flat_map(Page::items);
    let ids: Vec<_> = items.flat_map(Item::with_extras).map(|it| &it.id).collect();
    assert_eq!(ids.iter().collect::<BTreeSet<_>>().len(), ids.len());
}

#[test]
fn own_files_keep_everything() {
    let place = Place::new();
    let before = rich(&place);
    let path = place.path("a.usrdeckprofile");
    assert_eq!(
        place.export(&before, Format::Usrdeck, &path).unwrap().notes,
        [""; 0]
    );
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("play.png"));
    let after = place.import(&path).unwrap();
    assert_eq!(after.notes, [""; 0]);
    let after = &after.profiles[0];
    check_ids(after);
    let [main, folder, deep] = &after.pages[..] else {
        panic!("{:?}", after.pages);
    };
    assert_ne!(folder.id, "folder");
    assert_eq!(folder.parent.as_ref(), Some(&main.id));
    assert_eq!(deep.parent.as_ref(), Some(&folder.id));
    let to_folder = json!({"page": folder.id});
    assert_eq!(main.keys[&1].settings, to_folder);
    assert_eq!(after.pinned.keys[&7].settings, to_folder);
    let widget = &main.strip[0].item;
    assert_eq!(widget.extras[0].item.settings, to_folder);
    let button = widget.menu.as_ref().unwrap().left.as_ref().unwrap();
    assert_eq!(button.settings, json!({"to": deep.id}));
    assert_eq!(main.shows[0].changes_on, [Gesture::Press]);
    let slide = &main.shows[0].slides[1];
    for picture in [&button.look.icon, &slide.picture] {
        assert_eq!(*picture, place.picture());
    }
    assert_eq!(slide.keys.len(), 1);
    assert_eq!(folder.keys[&1].size.columns, 2);
}

#[test]
fn elgato_files_keep_folders() {
    let place = Place::new();
    let before = rich(&place);
    let path = place.path("a.streamDeckProfile");
    let report = place.export(&before, Format::Elgato, &path).unwrap();
    for part in ["pinned", "slideshow", "behind", "menu", "added", "one key"] {
        let found = report.notes.iter().any(|note| note.contains(part));
        assert!(found, "{part}: {:?}", report.notes);
    }
    let after = place.import(&path).unwrap().profiles.remove(0);
    check_ids(&after);
    assert_eq!(after.pages.len(), 3);
    let main = after.pages.iter().find(|page| page.parent.is_none());
    let main = main.unwrap();
    let folder = main.keys[&1].settings["page"].as_str().unwrap();
    let folder = after.page(folder).unwrap();
    assert_eq!(folder.parent.as_ref(), Some(&main.id));
    let deep = after.page(folder.keys[&1].settings["page"].as_str().unwrap());
    let deep = deep.unwrap();
    assert_eq!(deep.parent.as_ref(), Some(&folder.id));
    assert!(folder.keys[&1].size.is_one());
    assert_eq!(deep.keys[&0].action, "builtin/folder-back");
    // The first slide, and the pinned key on every page.
    assert!(main.keys.contains_key(&3) && !main.keys.contains_key(&2));
    assert_eq!(main.keys[&7].action, "builtin/folder");
    assert_eq!(deep.keys[&7].action, "builtin/page");
}

#[test]
fn folders_that_no_key_opens_become_pages() {
    let place = Place::new();
    let mut profile = rich(&place);
    for page in &mut profile.pages {
        page.keys.retain(|_, item| item.action != "builtin/folder");
    }
    profile.pinned = Page::default();
    let path = place.path("a.streamDeckProfile");
    place.export(&profile, Format::Elgato, &path).unwrap();
    let after = place.import(&path).unwrap().profiles.remove(0);
    assert_eq!(after.pages.len(), 3);
    assert!(after.pages.iter().all(|page| page.parent.is_none()));
    let back = &after.pages[1].keys[&0];
    assert_eq!(back.settings, json!({"to": after.pages[0].id}));
}

#[test]
fn folders_of_own_files_are_checked() {
    let place = Place::new();
    let mut profile = rich(&place);
    profile.pages[1].parent = Some("deep".into());
    profile.pages.push(Page {
        id: "lost".into(),
        parent: Some("gone".into()),
        ..Page::default()
    });
    profile.pages[0].shows[0].slides[0].picture = Some("/etc/passwd".into());
    let file = json!({"usrdeck": 1, "profile": profile});
    let after = place.import(&place.write("a", file.to_string())).unwrap();
    let after = &after.profiles[0];
    assert_eq!(after.pages[1].parent, None);
    assert_eq!(after.pages[2].parent.as_ref(), Some(&after.pages[1].id));
    assert_eq!(after.pages[3].parent, None);
    assert_eq!(after.pages[0].shows[0].slides[0].picture, None);
}

#[test]
fn kept_pictures_go_into_every_format() {
    for format in Format::ALL {
        let place = Place::new();
        let mut profile = profile(&place);
        let icon = place.picture();
        profile.pages[0].keys.get_mut(&5).unwrap().look.icon = icon.clone();
        let path = place.path(&format!("out.{}", format.extension()));
        let report = place.export(&profile, format, &path).unwrap();
        assert!(!report.notes.iter().any(|note| note.contains("picture")));
        if format == Format::OpenDeck {
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(text.contains("data:image/png;base64,"));
        }
        // On another computer, where the picture is not there yet.
        std::fs::remove_dir_all(place.path("pictures")).unwrap();
        let after = place.import(&path).unwrap();
        assert_eq!(
            after.profiles[0].pages[0].keys[&5].look.icon, icon,
            "{format:?}"
        );
        assert!(place.store().path(&icon.unwrap()).is_some());
    }
}

#[test]
fn missing_pictures_are_reported() {
    let place = Place::new();
    let mut profile = profile(&place);
    let gone = format!("image:{}", "0".repeat(32));
    profile.pages[0].keys.get_mut(&5).unwrap().look.icon = Some(gone);
    let file = json!({"usrdeck": 1, "profile": profile});
    let after = place.import(&place.write("a", file.to_string())).unwrap();
    assert_eq!(after.notes.len(), 1);
    assert_eq!(after.profiles[0].pages[0].keys[&5].look.icon, None);
    for format in Format::ALL {
        let path = place.path(&format!("out.{}", format.extension()));
        let report = place.export(&profile, format, &path).unwrap();
        assert!(report.notes.iter().any(|note| note.contains("missing")));
    }
}

#[test]
fn conditions_follow_the_new_pages() {
    let place = Place::new();
    let mut profile = profile(&place);
    let old = profile.pages[0].id.clone();
    let test =
        |id: &str, page: Value| json!({"id": id, "kind": "when/page", "settings": {"page": page}});
    let any = json!({"any": [test("a", json!(old)), test("b", json!([old, "Other"]))]});
    profile.pages[0].blocks = serde_json::from_value(json!([
        {"id": "block", "keys": [7], "branches": [{"id": "one", "when": any}]}
    ]))
    .unwrap();
    let path = place.path("a.usrdeckprofile");
    place.export(&profile, Format::Usrdeck, &path).unwrap();
    let new = place.import(&path).unwrap().profiles.remove(0);
    let page = &new.pages[0];
    assert_ne!(page.id, old);
    let tests: Vec<&Value> = page.blocks[0]
        .tests()
        .map(|test| &test.settings["page"])
        .collect();
    assert_eq!(tests, [&json!(page.id), &json!([page.id, "Other"])]);
}
