// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use super::*;

/// With 4 x 2 keys and 4 dials.
fn deck(dials: u8) -> DeckInfo {
    DeckInfo {
        id: String::new(),
        name: String::new(),
        columns: 4,
        rows: 2,
        key_size: 120,
        dials,
        touch_keys: 0,
        strip: (dials > 0).then_some((800, 100)),
        simulated: true,
    }
}

fn sound(name: &str, group: &str) -> Sound {
    Sound {
        source: format!("/sounds/{group}/{name}.ogg"),
        name: name.into(),
        group: group.into(),
        ..Sound::default()
    }
}

fn sounds(count: usize) -> Vec<Sound> {
    (1..=count)
        .map(|at| sound(&format!("take {at}"), ""))
        .collect()
}

fn paging() -> Paging {
    Paging {
        previous: Some(4),
        next: Some(7),
        number: Some(5),
        stop: Some(6),
        wraps: true,
        ..Paging::default()
    }
}

fn options(paging: Option<Paging>) -> Options {
    Options {
        paging,
        ..Options::default()
    }
}

/// The titles on a page, with a dot for a free key.
fn shown(profile: &Profile, page: usize) -> String {
    let keys = (0..8).map(|key| {
        let item = profile.pages[page].keys.get(&key);
        item.map_or(".", |item| match item.action.as_str() {
            "builtin/page" => match item.settings["to"].as_str() {
                Some("next") => ">",
                Some("previous") => "<",
                _ => "to",
            },
            "soundboard/stop" => "stop",
            _ => item.look.title.as_deref().unwrap_or("?"),
        })
    });
    keys.collect::<Vec<_>>().join("|").replace("take ", "")
}

fn check(profile: &Profile) {
    let mut ids = HashSet::new();
    for item in profile.all_pages().flat_map(Page::items) {
        assert!(ids.insert(&item.id), "an id is there twice");
    }
    for made in &profile.soundboards {
        for id in made.controls.iter().map(|it| &it.item) {
            assert!(ids.contains(id), "a control is only in the record");
        }
        assert!(made.sounds.iter().all(|it| ids.contains(&it.item)));
    }
}

#[test]
fn a_new_profile_has_pages_with_controls() {
    let (profile, report) =
        new_profile("Horns", &deck(0), options(Some(paging())), sounds(10)).unwrap();
    check(&profile);
    assert_eq!((report.sounds, report.new_pages), (10, 3));
    assert_eq!(shown(&profile, 0), "1|2|3|4|<|1/3|stop|>");
    assert_eq!(shown(&profile, 2), "9|10|.|.|<|3/3|stop|>");
    assert_eq!(profile.pages[2].name, "Horns");
    let (profile, _) = new_profile("Horns", &deck(0), options(None), sounds(10)).unwrap();
    assert_eq!(shown(&profile, 1), "9|10|.|.|.|.|.|.");
    let ends = Paging {
        wraps: false,
        ..paging()
    };
    let (profile, _) = new_profile("Horns", &deck(0), options(Some(ends)), sounds(10)).unwrap();
    assert_eq!(shown(&profile, 0), "1|2|3|4|.|1/3|stop|to");
    assert_eq!(
        profile.pages[0].keys[&7].settings["to"],
        *profile.pages[1].id
    );
    assert_eq!(shown(&profile, 2), "9|10|.|.|to|3/3|stop|.");
}

#[test]
fn a_dial_can_turn_the_pages() {
    let paging = usual_paging(&deck(4));
    let (profile, _) = new_profile("A", &deck(4), options(Some(paging)), sounds(9)).unwrap();
    check(&profile);
    assert_eq!(shown(&profile, 0), "1|2|3|4|5|6|7|stop");
    let widget = &profile.pages[1].strip[0];
    assert_eq!(
        (widget.x, widget.width, &widget.dials[..]),
        (600, 200, &[3][..])
    );
    assert_eq!(widget.item.look.title.as_deref(), Some("2/2"));
}

#[test]
fn each_folder_can_have_its_own_pages() {
    let mut all = sounds(5);
    all.extend([sound("b", "Jokes"), sound("a", "Jokes")]);
    let by_group = Options {
        pages_by_group: true,
        colors: Colors::ByGroup,
        keys: vec![1, 0, 1, 99],
        ..options(None)
    };
    let (profile, _) = new_profile("A", &deck(0), by_group, all).unwrap();
    let id = profile.soundboards[0].id.clone();
    let names: Vec<_> = profile
        .pages
        .iter()
        .map(|page| page.name.as_str())
        .collect();
    assert_eq!(names, ["A", "A", "A", "Jokes"]);
    assert_eq!(shown(&profile, 0), "2|1|.|.|.|.|.|.");
    assert_eq!(shown(&profile, 3), "b|a|.|.|.|.|.|.");
    let color = |page: usize| profile.pages[page].keys[&1].look.background.clone();
    assert!(color(0) == color(2) && color(0) != color(3));

    // More of a folder come after the others of this folder.
    let more = vec![
        sound("take 6", ""),
        sound("take 7", ""),
        sound("take 1", ""),
    ];
    let (profile, report) = add(&profile, &id, &deck(0), more).unwrap();
    check(&profile);
    assert_eq!((report.sounds, report.new_pages), (2, 1));
    assert_eq!(shown(&profile, 2), "6|5|.|.|.|.|.|.");
    assert_eq!(shown(&profile, 3), ".|7|.|.|.|.|.|.");
    assert_eq!(profile.pages[4].name, "Jokes");
}

#[test]
fn a_folder_and_the_free_keys_of_a_page() {
    let page = Page {
        id: "p".into(),
        keys: [(0, item("builtin/clock", json!({})))].into(),
        ..Page::default()
    };
    let profile = Profile {
        format: FORMAT,
        id: "x".into(),
        name: String::new(),
        pages: vec![
            page,
            Page {
                id: "q".into(),
                ..Page::default()
            },
        ],
        pinned: Page::default(),
        soundboards: Vec::new(),
    };
    let place = |key| Place::Folder {
        page: "p".into(),
        key,
    };
    let back = Paging {
        back: Some(0),
        ..paging()
    };
    let make = |place| {
        let options = options(Some(back.clone()));
        create(&profile, "S", &deck(0), options, sounds(9), place)
    };
    assert_eq!(make(place(0)).unwrap_err(), "key 1 is not free");
    let (new, _) = make(place(3)).unwrap();
    check(&new);
    let first = new.pages[0].keys[&3].settings["page"].as_str().unwrap();
    let first = new.page(first).unwrap();
    assert_eq!(first.parent.as_deref(), Some("p"));
    assert_eq!(first.keys[&0].action, "builtin/folder-back");
    // On pages next to others, the keys must not lead to these.
    let (new, _) = make(Place::Pages).unwrap();
    assert_eq!(shown(&new, 2), "1|2|3|4|to|1/3|stop|to");
    assert_eq!(new.pages[2].keys[&4].settings["to"], *new.pages[4].id);

    let (new, report) = make(Place::Free { page: "p".into() }).unwrap();
    check(&new);
    assert_eq!((report.sounds, report.left_over), (7, 2));
    assert_eq!((new.pages.len(), new.soundboards[0].sounds.len()), (2, 7));
}

#[test]
fn a_change_leaves_alone_what_somebody_has_changed() {
    let (mut profile, _) = new_profile("A", &deck(0), options(Some(paging())), sounds(10)).unwrap();
    let id = profile.soundboards[0].id.clone();
    let page = &mut profile.pages[0];
    page.keys.get_mut(&0).unwrap().look.background = Some("#112233".into());
    page.keys.get_mut(&1).unwrap().settings["volume"] = json!(20);
    page.keys.get_mut(&6).unwrap().look.title = Some("Quiet".into());
    page.keys.remove(&2);
    let old = page.keys[&0].id.clone();

    let mut new = options(Some(paging()));
    new.colors = Colors::One("#445566".into());
    new.settings.insert("volume".into(), json!(70));
    let (profile, _) = change(&profile, &id, &deck(0), new.clone()).unwrap();
    check(&profile);
    let of = |page: usize, key: u8| &profile.pages[page].keys[&key];
    assert_eq!(of(0, 0).look.background.as_deref(), Some("#112233"));
    assert_eq!(of(0, 0).settings["volume"], 70);
    assert_eq!(of(0, 1).look.background.as_deref(), Some("#445566"));
    assert_eq!(of(0, 1).settings["volume"], 20);
    assert_eq!(
        shown(&profile, 0),
        "1|2|.|4|<|1/3|Quiet|>".replace("Quiet", "stop")
    );

    // Without controls it needs fewer pages, and the deleted sound stays away.
    new.paging = None;
    let (short, _) = change(&profile, &id, &deck(0), new.clone()).unwrap();
    check(&short);
    assert_eq!(short.pages.len(), 2);
    assert_eq!(shown(&short, 0), "1|2|4|5|6|7|8|9");
    assert_eq!(short.pages[0].keys[&0].id, old);
    assert_eq!(short.pages[0].keys[&1].settings["volume"], 20);

    // With other keys, the control keeps what was changed about it.
    new.paging = Some(Paging {
        next: Some(3),
        ..paging()
    });
    let (other, _) = change(&profile, &id, &deck(0), new).unwrap();
    check(&other);
    assert_eq!(shown(&other, 0), "1|2|4|>|<|1/3|stop|5");
    let stop = &other.pages[0].keys[&6];
    assert_eq!(stop.look.title.as_deref(), Some("Quiet"));
}

#[test]
fn many_sounds_are_quick() {
    let start = std::time::Instant::now();
    let options = options(Some(paging()));
    let (profile, _) = new_profile("A", &deck(0), options.clone(), sounds(5000)).unwrap();
    let id = profile.soundboards[0].id.clone();
    let (profile, _) = add(&profile, &id, &deck(0), vec![sound("x", "")]).unwrap();
    let (profile, _) = change(
        &profile,
        &id,
        &deck(0),
        Options {
            order: Order::Added,
            ..options
        },
    )
    .unwrap();
    assert_eq!(profile.pages.len(), 1251);
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
}

#[test]
fn a_large_item_keeps_its_keys() {
    let mut wide = item("builtin/equalizer", json!({}));
    wide.size.columns = 3;
    let page = Page {
        id: "p".into(),
        keys: [(0, wide)].into(),
        ..Page::default()
    };
    let profile = Profile {
        format: FORMAT,
        id: "x".into(),
        name: String::new(),
        pages: vec![page],
        pinned: Page::default(),
        soundboards: Vec::new(),
    };
    let place = Place::Free { page: "p".into() };
    let (new, _) = create(&profile, "S", &deck(0), options(None), sounds(9), place).unwrap();
    assert_eq!(shown(&new, 0), "?|.|.|1|2|3|4|5");
}
