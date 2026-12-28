// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use serde_json::json;
use usrdeck_core::block::{Branch, Condition, Test};
use usrdeck_core::grant::hash_item;
use usrdeck_core::model::{Extra, Gesture, Link, Look};
use usrdeck_core::show::{Show, Slide};

use super::*;

const PICTURE: &[u8] = br##"<svg viewBox="0 0 4 2"><path d="M0 0h2v2z" fill="#f00"/></svg>"##;

fn deck(columns: u8, rows: u8, dials: u8, strip: Option<u32>) -> DeckInfo {
    DeckInfo {
        id: String::new(),
        name: String::new(),
        columns,
        rows,
        key_size: 120,
        dials,
        touch_keys: 0,
        strip: strip.map(|width| (width, 100)),
        simulated: true,
    }
}

fn plus() -> DeckInfo {
    deck(4, 2, 4, Some(800))
}

fn actions() -> Vec<ActionInfo> {
    serde_json::from_value(json!([
        {"id": "builtin/run", "name": "Run", "category": "", "icon": "",
         "places": ["key", "dial", "strip"], "width": 300, "fields": [
            {"type": "program", "key": "command", "label": "Command", "default": ""},
            {"type": "folder", "key": "folder", "label": "Folder", "default": ""}]},
        {"id": "web/custom", "name": "Custom", "category": "", "icon": "", "places": ["key"],
         "fields": [{"type": "code", "language": "js", "key": "js", "label": "JS"}]},
        {"id": "test/town", "name": "Town", "category": "", "icon": "", "places": ["key"],
         "fields": [{"type": "choice", "key": "place", "label": "Place", "default": "",
                     "options": [], "search": {}}]}
    ]))
    .unwrap()
}

fn conditions() -> Vec<ConditionInfo> {
    serde_json::from_value(json!([
        {"id": "when/program", "name": "Program", "category": "", "icon": "", "fields": [
            {"type": "program", "key": "program", "label": "Program"}]}
    ]))
    .unwrap()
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
        size: Default::default(),
    }
}

fn plain(id: &str) -> Item {
    item(id, "builtin/run", json!({}))
}

fn widget(x: u32, width: u32, dials: &[u8], id: &str) -> Widget {
    Widget {
        x,
        width,
        dials: dials.into(),
        item: plain(id),
    }
}

fn page(id: &str) -> Page {
    Page {
        id: id.into(),
        ..Page::default()
    }
}

fn profile(pages: Vec<Page>) -> Profile {
    Profile {
        format: FORMAT,
        id: "private-id".into(),
        name: "Private name".into(),
        pages,
        pinned: Page::default(),
        soundboards: Vec::new(),
    }
}

fn on(page: &str) -> At {
    At {
        page: Some(page.into()),
        inside: None,
    }
}

fn share(profile: &Profile, page: &str, spots: &[Spot]) -> Shared {
    let (actions, conditions) = (actions(), conditions());
    let known = Known {
        actions: &actions,
        conditions: &conditions,
    };
    pick(profile, &on(page), spots, &plus(), "Mine", known).unwrap()
}

fn put(
    shared: &Shared,
    profile: &Profile,
    at: &At,
    spot: Spot,
    replace: bool,
) -> Result<Placed, Refused> {
    let actions = actions();
    let known = Known {
        actions: &actions,
        conditions: &[],
    };
    shared.place(profile, at, &spot, &plus(), known, replace)
}

struct Files(tempfile::TempDir);

impl Files {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn store(&self) -> Store {
        Store::at(self.0.path().join("pictures"), self.0.path().join("none"))
    }

    fn read(&self, text: &str) -> Result<Read, String> {
        let path = self.0.path().join("a.usrdeckitem");
        std::fs::write(&path, text).unwrap();
        read_into(&path, &self.store())
    }

    fn through(&self, shared: &Shared) -> (Shared, String) {
        let path = self.0.path().join("b.usrdeckitem");
        let report = shared.write_from(&path, &self.store()).unwrap();
        assert_eq!(report.notes, shared.notes);
        let read = read_into(&path, &self.store()).unwrap();
        assert!(read.notes.is_empty(), "{:?}", read.notes);
        (read.shared, std::fs::read_to_string(path).unwrap())
    }
}

/// Two keys and a widget that take turns, with a picture and a key that changes the slide.
fn slideshow(picture: &str) -> Page {
    let slide = |name: &str| {
        let mut key = plain(&format!("{name}-key"));
        key.look.icon = Some(picture.into());
        key.extras.push(Extra {
            when: Gesture::Press,
            item: plain(&format!("{name}-extra")),
        });
        let next = item(
            &format!("{name}-next"),
            "builtin/slideshow",
            json!({"show": "show"}),
        );
        Slide {
            keys: [(1, key), (2, next)].into(),
            strip: vec![widget(200, 400, &[1, 2], &format!("{name}-widget"))],
            picture: Some(picture.into()),
            stay: None,
        }
    };
    Page {
        shows: vec![Show {
            id: "show".into(),
            name: "Mine".into(),
            keys: vec![1, 2],
            strip: Some(Stretch { x: 200, width: 400 }),
            slides: vec![slide("one"), slide("two")],
            ..Show::default()
        }],
        keys: [(0, plain("other"))].into(),
        ..page("home")
    }
}

#[test]
fn a_slideshow_goes_through_a_file() {
    let files = Files::new();
    let picture = files.store().add(PICTURE, "").unwrap();
    let from = profile(vec![slideshow(&picture)]);
    let shared = share(&from, "home", &[Spot::Key(2), Spot::Strip(300)]);
    let (shared, text) = files.through(&shared);
    for private in ["private-id", "Private name", "other", "home"] {
        assert!(!text.contains(private), "{private}");
    }
    assert!(text.contains("data:image/"));

    let goal = profile(vec![page("a")]);
    let placed = put(&shared, &goal, &on("a"), Spot::Key(5), false).unwrap();
    assert_eq!(placed.spots, [Spot::Key(5), Spot::Key(6), Spot::Strip(200)]);
    let show = &placed.profile.pages[0].shows[0];
    assert_eq!((show.slides.len(), show.keys.as_slice()), (2, &[5, 6][..]));
    let slide = &show.slides[1];
    assert_eq!(slide.picture.as_deref(), Some(picture.as_str()));
    assert_eq!(slide.keys[&5].look.icon.as_deref(), Some(picture.as_str()));
    assert_eq!(slide.keys[&5].extras.len(), 1);
    assert_eq!(slide.keys[&6].settings["show"], show.id.as_str());
    assert_eq!(slide.strip[0].dials, [1, 2]);

    // Once more on the same page, with other ids.
    let error = put(&shared, &placed.profile, &on("a"), Spot::Key(0), false).unwrap_err();
    assert_eq!(error, Refused::Unfit(PARTLY.into()));
    let two = profile(vec![placed.profile.pages[0].clone(), page("b")]);
    let again = put(&shared, &two, &on("b"), Spot::Key(0), false).unwrap();
    let mut ids = HashSet::new();
    for page in &again.profile.pages {
        assert!(ids.insert(page.shows[0].id.clone()));
        for item in page.items().flat_map(Item::with_extras) {
            assert!(ids.insert(item.id.clone()), "{}", item.id);
        }
    }
}

const PARTLY: &str = "a slideshow or something with conditions is there, and it has more places";

#[test]
fn a_folder_brings_its_pages() {
    let folder = |id: &str, to: &str| item(id, FOLDER, json!({"page": to}));
    let from = profile(vec![
        Page {
            keys: [(3, folder("f", "in")), (4, folder("up", "home"))].into(),
            ..page("home")
        },
        Page {
            parent: Some("home".into()),
            keys: [
                (0, folder("g", "deep")),
                (1, item("p", "builtin/page", json!({"to": "home"}))),
            ]
            .into(),
            ..page("in")
        },
        Page {
            parent: Some("in".into()),
            keys: [(9, plain("far"))].into(),
            ..page("deep")
        },
        page("elsewhere"),
    ]);
    let shared = share(&from, "home", &[Spot::Key(3)]);
    assert_eq!(shared.notes, ["It opens a page that is not in the file."]);
    let (shared, _) = Files::new().through(&Shared {
        notes: Vec::new(),
        ..shared
    });
    let goal = profile(vec![page("a"), page("b")]);
    let pinned = At::default();
    for (at, parent) in [(on("b"), "b"), (pinned, "a")] {
        let placed = put(&shared, &goal, &at, Spot::Key(0), false).unwrap();
        assert_eq!(placed.notes.len(), 1, "key 10 is not on this deck");
        let pages = &placed.profile.pages;
        assert_eq!(pages.len(), 4);
        assert_eq!(pages[2].parent.as_deref(), Some(parent));
        assert_eq!(pages[3].parent.as_deref(), Some(pages[2].id.as_str()));
        assert_eq!(pages[2].keys[&0].settings["page"], pages[3].id.as_str());
        let key = &page_of(&placed.profile, &at).unwrap().keys[&0];
        assert_eq!(key.settings["page"], pages[2].id.as_str());
        assert!(!["in", "deep"].contains(&pages[2].id.as_str()));
    }
    // It leads back to its own page, which is not a part of it.
    assert_eq!(share(&from, "home", &[Spot::Key(4)]).profile.pages.len(), 1);
}

#[test]
fn nothing_goes_away_without_a_word() {
    let from = profile(vec![Page {
        keys: [(0, plain("a")), (5, plain("b"))].into(),
        strip: vec![widget(400, 400, &[2, 3], "w")],
        ..page("home")
    }]);
    let mut goal = profile(vec![Page {
        keys: [(1, plain("old"))].into(),
        dials: [(0, plain("dial"))].into(),
        strip: vec![
            widget(0, 200, &[], "left"),
            widget(200, 200, &[1], "right"),
            widget(400, 200, &[2], "last"),
        ],
        ..page("home")
    }]);
    let keys = share(&from, "home", &[Spot::Key(5), Spot::Key(0)]);
    let at = on("home");
    let taken = |spots: &[Spot]| Refused::Taken(spots.into());
    let error = put(&keys, &goal, &at, Spot::Key(1), false).unwrap_err();
    assert_eq!(error, taken(&[Spot::Key(1)]));
    let placed = put(&keys, &goal, &at, Spot::Key(1), true).unwrap();
    assert_eq!(placed.spots, [Spot::Key(1), Spot::Key(6)]);
    assert_eq!(placed.profile.pages[0].strip, goal.pages[0].strip);
    for wrong in [Spot::Key(3), Spot::Key(4), Spot::Key(8), Spot::Dial(0)] {
        let error = put(&keys, &goal, &at, wrong, true).unwrap_err();
        assert!(matches!(error, Refused::Unfit(_)), "{wrong}");
    }

    let wide = share(&from, "home", &[Spot::Dial(3)]);
    let error = put(&wide, &goal, &at, Spot::Strip(600), true).unwrap_err();
    assert!(error.to_string().contains("400 pixels"), "{error}");
    let error = put(&wide, &goal, &at, Spot::Strip(450), false).unwrap_err();
    assert_eq!(error, taken(&[Spot::Strip(400)]));
    goal.pages[0].strip.pop();
    let placed = put(&wide, &goal, &at, Spot::Strip(400), false).unwrap();
    assert_eq!(placed.profile.pages[0].strip[2].dials, [2, 3]);
    let error = put(&wide, &goal, &at, Spot::Strip(100), false).unwrap_err();
    assert_eq!(error, taken(&[Spot::Strip(0), Spot::Strip(200)]));
    let placed = put(&wide, &goal, &at, Spot::Strip(100), true).unwrap();
    let strip = &placed.profile.pages[0].strip;
    assert_eq!((strip.len(), strip[0].dials.as_slice()), (1, &[1][..]));
    assert_eq!(placed.notes.len(), 1, "another item has dial 1");
}

#[test]
fn a_single_item_can_change_its_place() {
    let mut key = plain("a");
    key.links = vec![Link::Dial(1)];
    let from = profile(vec![Page {
        keys: [(0, key), (1, item("t", "test/town", json!({})))].into(),
        ..page("home")
    }]);
    let goal = profile(vec![Page {
        strip: vec![widget(300, 100, &[1], "w")],
        ..page("home")
    }]);
    let at = on("home");
    let shared = share(&from, "home", &[Spot::Key(0)]);
    let same = put(&shared, &goal, &at, Spot::Key(7), false).unwrap();
    assert_eq!(same.profile.pages[0].keys[&7].links, [Link::Dial(1)]);
    let placed = put(&shared, &goal, &at, Spot::Strip(100), false).unwrap();
    let new = &placed.profile.pages[0].strip[0];
    assert_eq!((new.x, new.width), (100, 200), "there is no room for 300");
    assert!(new.item.links.is_empty());
    let error = put(&shared, &goal, &at, Spot::Strip(280), false).unwrap_err();
    assert!(matches!(error, Refused::Unfit(_)));
    // The dial of a widget is in use.
    let error = put(&shared, &goal, &at, Spot::Dial(1), false).unwrap_err();
    assert_eq!(error, Refused::Taken(vec![Spot::Dial(1)]));
    let placed = put(&shared, &goal, &at, Spot::Dial(1), true).unwrap();
    assert!(placed.profile.pages[0].strip[0].dials.is_empty());
    let town = share(&from, "home", &[Spot::Key(1)]);
    let error = put(&town, &goal, &at, Spot::Strip(0), false).unwrap_err();
    assert_eq!(error.to_string(), "Town does not fit on the touch strip");
}

#[test]
fn single_items_come_from_slides_and_go_there() {
    let from = profile(vec![slideshow("ph-bold:play")]);
    let slide = |slide| At {
        page: Some("home".into()),
        inside: Some(Inside::Slide {
            show: "show".into(),
            slide,
        }),
    };
    let known = Known::default();
    let shared = pick(&from, &slide(1), &[Spot::Key(1)], &plus(), "", known).unwrap();
    assert!(shared.profile.pages[0].shows.is_empty());
    let placed = put(&shared, &from, &slide(0), Spot::Key(2), true).unwrap();
    let show = &placed.profile.pages[0].shows[0];
    assert_eq!(show.slides[0].keys[&2].action, "builtin/run");
    assert_eq!(show.slides[1], from.pages[0].shows[0].slides[1]);
    let error = put(&shared, &from, &slide(0), Spot::Key(3), true).unwrap_err();
    assert!(matches!(error, Refused::Unfit(_)));
    let whole = share(&from, "home", &[Spot::Key(1)]);
    let error = put(&whole, &from, &slide(0), Spot::Key(1), true).unwrap_err();
    assert!(matches!(error, Refused::Unfit(_)));
}

#[test]
fn blocks_keep_their_branches() {
    let test = Test {
        id: "test".into(),
        kind: "when/program".into(),
        settings: json!({"program": "example"}),
    };
    let branch = |id: &str, when| Branch {
        id: id.into(),
        when,
        dial: Some(plain(id)),
        ..Branch::default()
    };
    let from = profile(vec![Page {
        blocks: vec![Block {
            id: "block".into(),
            dial: Some(0),
            branches: vec![
                branch("yes", Some(Condition::Test(test))),
                branch("no", None),
            ],
            ..Block::default()
        }],
        ..page("home")
    }]);
    let shared = share(&from, "home", &[Spot::Dial(0)]);
    let conditions = conditions();
    let known = Known {
        actions: &[],
        conditions: &conditions,
    };
    let contents = shared.contents(known);
    assert_eq!(contents[0].kind, ContentKind::Program);
    let (shared, _) = Files::new().through(&shared);
    let placed = put(&shared, &from, &on("home"), Spot::Dial(2), false).unwrap();
    let blocks = &placed.profile.pages[0].blocks;
    assert_eq!((blocks[0].dial, blocks[1].dial), (Some(0), Some(2)));
    assert_ne!(blocks[1].tests().next().unwrap().id, "test");
    assert_eq!(blocks[1].otherwise(), Some(1));
}

#[test]
fn says_what_is_in_it() {
    let code = json!({"js": "fetch()", "data": {"mine": 1}, "wants": ["system"]});
    let from = profile(vec![Page {
        keys: [
            (
                0,
                item(
                    "a",
                    "builtin/run",
                    json!({"command": "echo\n\u{202e}hi", "folder": "/made/up"}),
                ),
            ),
            (1, item("b", "web/custom", code.clone())),
            (2, item("c", "test/town", json!({"place": "1 2 Town"}))),
            (
                3,
                item(
                    "d",
                    "com.example/x",
                    json!({"to": ["https://example.org"], "n": 1}),
                ),
            ),
            (
                4,
                item(
                    "e",
                    "builtin/multi",
                    json!({"do1": "run", "with1": "ls", "do2": "wait", "with2": "5"}),
                ),
            ),
        ]
        .into(),
        ..page("home")
    }]);
    let shared = share(&from, "home", &[0, 1, 2, 3, 4].map(Spot::Key));
    let actions = actions();
    let known = Known {
        actions: &actions,
        conditions: &[],
    };
    let contents = shared.contents(known);
    let found: Vec<(ContentKind, &str)> = contents
        .iter()
        .map(|content| (content.kind, content.value.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            (ContentKind::Command, "echo  hi"),
            (ContentKind::Command, "ls"),
            (ContentKind::Code, ""),
            (
                ContentKind::Permission,
                "Read the values of this computer, such as load and temperatures"
            ),
            (ContentKind::Path, "/made/up"),
            (ContentKind::Address, "https://example.org"),
            (ContentKind::Place, "1 2 Town"),
        ]
    );
    let missing = shared.missing(known);
    let plugins: Vec<&str> = missing.iter().map(|one| one.plugin.as_str()).collect();
    assert_eq!(plugins, ["builtin", "com.example"]);

    // Its page starts anew, and the user has to allow the code again.
    let placed = put(
        &shared,
        &profile(vec![page("a")]),
        &on("a"),
        Spot::Key(0),
        false,
    );
    let placed = placed.unwrap();
    let new = &placed.profile.pages[0].keys[&1];
    assert_eq!(new.settings["data"], Value::Null);
    assert_eq!(new.settings["js"], "fetch()");
    assert_ne!(hash_item(&new.id, &new.settings), hash_item("b", &code));
}

#[test]
fn names_are_in_the_list() {
    let mut folder = item("f", FOLDER, json!({"page": "in"}));
    let mut extra = plain("e");
    extra.look.title = Some("Call 0123".into());
    folder.extras.push(Extra {
        when: Gesture::Press,
        item: extra,
    });
    let from = profile(vec![
        Page {
            keys: [(0, folder)].into(),
            ..slideshow("ph-bold:play")
        },
        Page {
            name: "Family".into(),
            parent: Some("home".into()),
            ..page("in")
        },
    ]);
    let shared = share(&from, "home", &[Spot::Key(0), Spot::Key(1)]);
    let contents = shared.contents(Known::default());
    for name in ["Call 0123", "Family", "Mine"] {
        let is_there =
            |content: &Content| content.kind == ContentKind::Text && content.value == name;
        assert!(contents.iter().any(is_there), "{name}");
    }
}

#[test]
fn bad_files_are_refused() {
    let files = Files::new();
    let shared = share(
        &profile(vec![slideshow("ph-bold:play")]),
        "home",
        &[Spot::Key(1)],
    );
    let (_, text) = files.through(&shared);
    let with = |change: &dyn Fn(&mut Value)| {
        let mut value: Value = serde_json::from_str(&text).unwrap();
        change(&mut value);
        files.read(&value.to_string())
    };
    assert!(with(&|_| ()).is_ok());
    let newer = with(&|file| file["format"] = 99.into()).unwrap_err();
    assert_eq!(newer, "this file was made with a newer usrdeck");
    for wrong in [
        with(&|file| file["kind"] = "else".into()),
        with(&|file| file["profile"]["pages"] = json!([])),
        with(&|file| file["profile"]["pages"][0]["shows"] = json!([])),
        with(&|file| file["profile"]["pages"][0]["shows"][0]["keys"] = json!([1, 200])),
        with(&|file| file["deck"]["strip"] = 100.into()),
        with(&|file| file["deck"] = Value::Null),
        files.read("PK"),
        files.read(r#"{"usrdeck": 1}"#),
    ] {
        assert!(wrong.is_err());
    }
    // What lies outside of the slideshow, and a picture of the reader, do not come in.
    let read = with(&|file| {
        let slide = &mut file["profile"]["pages"][0]["shows"][0]["slides"][0];
        slide["keys"]["7"] = slide["keys"]["1"].clone();
        slide["picture"] = "/made/up.png".into();
    });
    let read = read.unwrap();
    let slide = &read.shared.profile.pages[0].shows[0].slides[0];
    assert!(!slide.keys.contains_key(&7) && slide.picture.is_none());
    assert_eq!(read.notes.len(), 1);
    // The import of profiles says where it belongs.
    let path = files.0.path().join("b.usrdeckitem");
    let error = crate::import_into(&path, &files.store()).unwrap_err();
    assert!(error.contains("place on a page"), "{error}");
}

#[test]
fn other_decks_have_other_places() {
    let from = profile(vec![Page {
        keys: [(3, plain("a")), (4, plain("b"))].into(),
        ..page("home")
    }]);
    // The last key of the first row and the first one of the second.
    let shared = share(&from, "home", &[Spot::Key(3), Spot::Key(4)]);
    let goal = profile(vec![page("a")]);
    let large = deck(8, 4, 0, None);
    let known = Known::default();
    let placed = shared.place(&goal, &on("a"), &Spot::Key(3), &large, known, false);
    assert_eq!(placed.unwrap().spots, [Spot::Key(3), Spot::Key(8)]);
    let error = shared.place(&goal, &on("a"), &Spot::Strip(0), &large, known, false);
    assert!(matches!(error, Err(Refused::Unfit(_))));
}
