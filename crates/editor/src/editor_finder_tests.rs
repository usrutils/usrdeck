// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Settings that a plugin searches for.

use usrdeck_core::action::{Found, Search};
use usrdeck_core::block::{Block, Branch, Condition, ConditionInfo};
use usrdeck_core::ipc::PluginKind;

use super::*;
use crate::finder::PAUSE;

const BOX: &str = "search place";

fn place(value: &str, label: &str, note: &str) -> Choice {
    Choice {
        value: json!(value),
        label: label.into(),
        note: note.into(),
    }
}

fn place_field(options: Vec<Choice>) -> Field {
    let search = Search {
        placeholder: "Search for a town…".into(),
        icon: String::new(),
        help_label: "How to enter a place".into(),
        old_text: Some("search".into()),
    };
    let kind = FieldKind::Choice {
        options,
        search: Some(search),
    };
    let mut place = field("place", json!(""), kind);
    place.note = "Names by somebody".into();
    place.help = Some("https://example.org/help".into());
    place
}

fn weather() -> ActionInfo {
    let mut weather = actions().remove(3);
    weather.id = "weather/weather".into();
    weather.name = "Weather".into();
    weather.fields = vec![place_field(vec![place("", "As in the plugin: Rome", "")])];
    weather
}

/// The first key has the weather, and is open.
fn open_weather(cx: &mut TestAppContext, settings: serde_json::Value) -> Test<'_> {
    let mut test = open(cx);
    let mut all = actions();
    all.push(weather());
    test.tell(News::Actions(all));
    let mut profile = profile();
    let page = &mut profile.pages[0];
    let own = page.keys.get_mut(&0).unwrap();
    own.action = "weather/weather".into();
    own.settings = settings;
    test.tell(News::Profile(Box::new(profile)));
    test.click("key 5");
    test.click("key 0");
    test.calls();
    test
}

impl Test<'_> {
    /// The searches since the last time: the action, the text and the known values.
    fn searches(&mut self) -> Vec<(String, String, Vec<serde_json::Value>)> {
        let calls = self.calls_now().into_iter();
        let searches = calls.filter_map(|call| match call {
            Call::LookUp {
                action,
                key,
                text,
                known,
            } => {
                assert_eq!(key, "place");
                Some((action, text, known))
            }
            _ => None,
        });
        searches.collect()
    }

    fn wait(&mut self) {
        self.cx.executor().advance_clock(PAUSE * 2);
        self.cx.run_until_parked();
    }

    fn found_all(&mut self, found: Found) {
        let number = self.editor.read_with(self.cx, |this, cx| {
            this.finder.as_ref().unwrap().read(cx).number()
        });
        self.tell(News::Found(number, Ok(found)));
    }

    fn found(&mut self, options: Vec<Choice>) {
        self.found_all(Found {
            options,
            ..Found::default()
        });
    }

    fn settings(&mut self) -> serde_json::Value {
        self.page().keys[&0].settings.clone()
    }

    fn is_box_focused(&mut self) -> bool {
        let editor = self.editor.clone();
        self.cx
            .update(|window, cx| editor.read(cx).is_box_focused("place", window))
    }
}

fn berlins() -> Vec<Choice> {
    vec![
        place("1 1 Berlin", "Berlin", "Germany"),
        place("2 2 Berlin", "Berlin", "New Hampshire, United States"),
    ]
}

#[gpui::test]
fn a_place_is_searched_for_and_chosen(cx: &mut TestAppContext) {
    let mut test = open_weather(cx, json!({}));
    assert!(test.searches().is_empty(), "nothing costs anything before");
    test.click(BOX);
    assert!(test.is_drawn("finder") && test.is_drawn("find help"));
    let asked = test.searches();
    assert_eq!(asked[0].0, "weather/weather");
    assert_eq!(asked[0].1, "");
    test.found(vec![place("3 3 Rome", "Rome", "Italy")]);
    assert!(test.is_drawn("found 0"));

    // After a pause and not for every letter.
    test.cx.simulate_input("B");
    test.wait();
    assert!(test.searches().is_empty());
    assert!(test.is_drawn("find note"));
    test.cx.simulate_input("er");
    test.cx.simulate_input("lin");
    test.wait();
    let asked = test.searches();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].1, "Berlin");
    test.found(berlins());
    assert!(test.is_drawn("found 1") && test.settings() == json!({}));

    // The old ones stay until there are new ones, but Enter does not take one of them.
    test.keys("backspace");
    assert!(test.is_drawn("found 1"));
    test.keys("enter");
    assert_eq!(test.settings(), json!({}));
    assert_eq!(test.searches()[0].1, "Berli");
    // It was not clear which one, so it stays open.
    test.found(berlins());
    assert!(test.is_drawn("finder"));

    test.keys("down enter");
    assert_eq!(test.settings()["place"], "2 2 Berlin");
    assert!(!test.is_drawn("finder") && test.is_box_focused());
    test.keys("ctrl-z");
    assert_eq!(test.settings(), json!({}));
    test.keys("ctrl-shift-z");
    test.click("clear place");
    assert_eq!(test.settings()["place"], "");
    assert!(!test.is_drawn("finder"));
}

#[gpui::test]
fn enter_before_the_answer_takes_the_only_one(cx: &mut TestAppContext) {
    let mut test = open_weather(cx, json!({}));
    // A letter opens the box, too.
    test.click(BOX);
    test.keys("escape");
    assert!(test.is_box_focused());
    test.keys("p");
    test.cx.simulate_input("aris");
    test.keys("enter");
    test.searches();
    let paris = place("4 4 Paris", "Paris", "France");
    test.found(vec![paris]);
    assert_eq!(test.settings()["place"], "4 4 Paris");
    assert!(!test.is_drawn("finder"));

    // Opening it and Enter alone changes nothing.
    test.click(BOX);
    test.found(berlins());
    test.keys("enter");
    assert!(!test.is_drawn("finder"));
    test.click(BOX);
    test.found(vec![
        place("4 4 Paris", "Paris", "France"),
        berlins().remove(0),
    ]);
    test.keys("enter");
    assert_eq!(test.settings()["place"], "4 4 Paris");

    // Without results, the link to the guide comes first.
    test.click(BOX);
    test.keys("tab");
    assert!(test.is_drawn("finder"));
    test.keys("shift-tab");
    test.cx.simulate_input("Ber");
    test.wait();
    test.found(berlins());
    assert!(!test.is_drawn("find help"));
    // The mouse over an old row does not count for a new text.
    test.cx.simulate_input("li");
    let old = test.at("found 1");
    test.cx.simulate_mouse_move(old, None, NONE);
    test.keys("enter");
    assert_eq!(test.settings()["place"], "4 4 Paris");
    test.keys("escape");

    // Escape, Tab and a click elsewhere keep the old one.
    for leave in ["escape", "tab", "shift-tab"] {
        test.click(BOX);
        test.cx.simulate_input("Berlin");
        test.wait();
        test.found(berlins());
        test.keys(leave);
        assert!(!test.is_drawn("finder"), "{leave}");
        assert_eq!(test.is_box_focused(), leave == "escape", "{leave}");
        assert_eq!(test.settings()["place"], "4 4 Paris");
    }
    test.click(BOX);
    test.found(berlins());
    test.click("key 5");
    assert!(!test.is_drawn("finder"));
    assert_eq!(test.settings()["place"], "4 4 Paris");
    test.click("key 0");
    test.click(BOX);
    test.found(berlins());
    // Above them is what the plugin has.
    test.click("found 0");
    assert_eq!(test.settings()["place"], "");
}

#[gpui::test]
fn an_old_text_is_searched_for_when_the_box_opens(cx: &mut TestAppContext) {
    let mut test = open_weather(cx, json!({"search": "Berlin", "unit": 1}));
    assert!(test.searches().is_empty());
    test.click(BOX);
    test.cx.run_until_parked();
    assert_eq!(test.searches()[0].1, "Berlin");
    assert_eq!(test.settings()["search"], "Berlin");
    test.found(berlins());
    test.click("found 0");
    assert_eq!(test.settings(), json!({"place": "1 1 Berlin", "unit": 1}));
    test.keys("ctrl-z");
    assert_eq!(test.settings(), json!({"search": "Berlin", "unit": 1}));
}

#[gpui::test]
fn problems_are_told_in_the_list(cx: &mut TestAppContext) {
    let mut test = open_weather(cx, json!({}));
    test.click(BOX);
    test.cx.simulate_input("Berlin");
    test.wait();
    test.searches();
    test.found_all(Found {
        problem: Some("The server cannot be reached".into()),
        ..Found::default()
    });
    assert!(test.is_drawn("find problem"));
    test.click("button Try again");
    assert_eq!(test.searches()[0].1, "Berlin");
    // An answer to an older search is ignored.
    test.tell(News::Found(1, Ok(Found::default())));
    assert!(!test.is_drawn("find note"));
    test.found_all(Found {
        note: "No place found".into(),
        ..Found::default()
    });
    assert!(test.is_drawn("find note"));

    test.tell(News::Offline("gone".into()));
    test.cx.simulate_input("x");
    test.wait();
    assert!(test.is_drawn("find problem"));
    assert!(test.searches().is_empty());
}

#[gpui::test]
fn places_from_everywhere_are_known(cx: &mut TestAppContext) {
    let mut test = open_weather(cx, json!({"place": "3 3 Rome"}));
    // Its name is not among the options, as nothing shows it.
    test.click("key 5");
    test.searches();
    test.click("key 0");
    let asked = test.searches();
    assert!(asked.is_empty(), "asked once: {asked:?}");

    let mut other = test.profile();
    other.id = "two".into();
    other.name = "Two".into();
    let own = other.pages[1].keys.entry(3).or_insert(item("far", "x"));
    own.action = "weather/weather".into();
    own.settings = json!({"place": "5 5 Oslo"});
    let foreign = other.pages[1].keys.entry(4).or_insert(item("no", "x"));
    foreign.settings = json!({"place": "nothing of this plugin"});
    test.tell(News::Profile(Box::new(other)));
    test.click(BOX);
    let asked = test.searches();
    assert_eq!(asked[0].2, [json!("3 3 Rome"), json!("5 5 Oslo")]);
}

#[gpui::test]
fn plugins_and_conditions_have_the_same_box(cx: &mut TestAppContext) {
    let mut test = open_weather(cx, json!({}));
    let mut info = plugin("weather", PluginKind::BuiltIn);
    info.options = Some(Options {
        fields: vec![place_field(Vec::new())],
        ..Options::default()
    });
    test.tell(News::Plugins(vec![info]));
    test.editor.update(test.cx, |this, cx| {
        this.open_settings(Category::Plugins, cx)
    });
    test.cx.run_until_parked();
    test.calls();
    test.click("search plugin weather place");
    assert_eq!(test.searches()[0].0, "weather");
    test.found(berlins());
    test.click("found 1");
    let calls = test.calls();
    let is_set = |call: &Call| {
        matches!(call, Call::SetPluginOptions { id, values }
            if id == "weather" && values["place"] == "2 2 Berlin")
    };
    assert!(calls.iter().any(is_set), "{calls:?}");
    test.editor.update(test.cx, |this, cx| {
        this.settings_open = None;
        cx.notify();
    });

    test.tell(News::Conditions(vec![ConditionInfo {
        id: "weather/rains".into(),
        name: "It rains".into(),
        category: "Weather".into(),
        note: String::new(),
        icon: String::new(),
        sentence: "It rains in {place}".into(),
        fields: vec![place_field(Vec::new())],
        help: None,
    }]));
    let mut profile = test.profile();
    let page = &mut profile.pages[0];
    page.keys.remove(&0);
    let when = Condition::Test(usrdeck_core::block::Test {
        id: "t".into(),
        kind: "weather/rains".into(),
        settings: json!({}),
    });
    let branch = |id: &str, when: Option<Condition>| -> Branch {
        let when = serde_json::to_value(when).unwrap();
        let keys = json!({"0": item(id, "clock")});
        serde_json::from_value(json!({"id": id, "when": when, "keys": keys})).unwrap()
    };
    let block = json!({"id": "block", "keys": [0], "branches":
        [branch("yes", Some(when)), branch("no", None)]});
    page.blocks = vec![serde_json::from_value::<Block>(block).unwrap()];
    test.tell(News::Profile(Box::new(profile)));
    test.click("key 5");
    test.click("key 0");
    test.click("branch 1");
    test.calls();
    test.click("search t place");
    assert_eq!(test.searches()[0].0, "weather/rains");
    test.found(berlins());
    test.click("found 0");
    let block = test.profile().pages[0].blocks[0].clone();
    let settings = &block.tests().next().unwrap().settings;
    assert_eq!(settings["place"], "1 1 Berlin");
}

#[gpui::test]
fn near_the_lower_edge_it_opens_upwards(cx: &mut TestAppContext) {
    let mut test = open_weather(cx, json!({}));
    test.cx.simulate_resize(size(px(760.), px(600.)));
    test.cx.run_until_parked();
    let closed = test.cx.debug_bounds(BOX).unwrap();
    test.click(BOX);
    let many = (0..20).map(|ix| place(&format!("{ix} 1 A"), "A very long name", "Somewhere"));
    test.found(many.collect());
    test.wait();
    let window = size(px(760.), px(600.));
    let open = test.cx.debug_bounds("finder").unwrap();
    assert!(
        open.top() >= px(0.) && open.bottom() <= window.height,
        "{open:?}"
    );
    assert!(
        open.left() >= px(0.) && open.right() <= window.width,
        "{open:?}"
    );
    if window.height - closed.bottom() < px(240.) {
        assert!((open.bottom() - closed.bottom()).abs() <= px(1.));
    } else {
        assert!((open.top() - closed.top()).abs() <= px(1.));
    }
}

#[gpui::test]
fn a_switch_leads_to_what_it_needs(cx: &mut TestAppContext) {
    let mut test = open(cx);
    let mut sky = field("sky", json!(false), FieldKind::Switch);
    sky.needs = Some("place".into());
    let mut plugin = weather();
    plugin.fields.push(sky);
    let mut all = actions();
    all.push(plugin);
    test.tell(News::Actions(all));
    let mut profile = profile();
    let own = profile.pages[0].keys.get_mut(&0).unwrap();
    own.action = "weather/weather".into();
    own.settings = json!({});
    test.tell(News::Profile(Box::new(profile)));
    test.click("key 5");
    test.click("key 0");

    test.click("switch sky");
    assert!(test.is_drawn("notice"));
    let state = |test: &mut Test<'_>| {
        let page = test.page();
        let is_open = test
            .editor
            .read_with(test.cx, |this, _| this.finder.is_some());
        (page.keys[&0].settings["sky"].clone(), is_open)
    };
    assert_eq!(state(&mut test), (json!(null), true));
    test.keys("escape");
    test.editor.update(test.cx, |this, cx| {
        this.change_item("place", |item| item.settings = json!({"place": "1,2"}), cx);
    });
    test.cx.run_until_parked();
    test.click("switch sky");
    assert_eq!(state(&mut test), (json!(true), false));
}

/// Rain and snow of the weather are set for the whole plugin.
#[gpui::test]
fn a_switch_of_a_plugin_leads_there_too(cx: &mut TestAppContext) {
    let mut test = open_weather(cx, json!({}));
    let mut sky = field("sky", json!(false), FieldKind::Switch);
    sky.needs = Some("place".into());
    let with = |place: &str| {
        let values = json!({"place": place, "sky": false});
        let mut info = plugin("weather", PluginKind::BuiltIn);
        info.options = Some(Options {
            fields: vec![place_field(Vec::new()), sky.clone()],
            values: values.as_object().unwrap().clone(),
            ..Options::default()
        });
        News::Plugins(vec![info])
    };
    test.tell(with(""));
    test.editor.update(test.cx, |this, cx| {
        this.open_settings(Category::Plugins, cx)
    });
    test.cx.run_until_parked();
    let is_turned_on = |test: &mut Test<'_>| {
        test.calls().iter().any(
            |call| matches!(call, Call::SetPluginOptions { values, .. } if values["sky"] == true),
        )
    };
    test.click("switch plugin weather sky");
    assert!(!is_turned_on(&mut test) && test.is_drawn("notice"));
    let is_open = |test: &mut Test<'_>| {
        test.editor
            .read_with(test.cx, |this, _| this.finder.is_some())
    };
    assert!(is_open(&mut test));
    test.keys("escape");
    test.tell(with("2 2 Berlin"));
    test.click("switch plugin weather sky");
    assert!(is_turned_on(&mut test) && !is_open(&mut test));
}
