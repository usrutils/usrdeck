// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! If blocks in the editor.

use usrdeck_core::block::{Block, BlockState, Condition, ConditionInfo, MOST_BRANCHES, TestState};

use super::*;

const MENU: &str = "Show something else if…";

pub(super) fn conditions() -> Vec<ConditionInfo> {
    let text = FieldKind::Text {
        placeholder: String::new(),
    };
    let info = |id: &str, name: &str, sentence: &str, fields: Vec<Field>| ConditionInfo {
        id: format!("when/{id}"),
        name: name.into(),
        category: "Computer".into(),
        note: String::new(),
        icon: "ph-bold:app-window".into(),
        sentence: sentence.into(),
        fields,
        help: None,
    };
    let code = FieldKind::Code {
        language: "js".into(),
    };
    vec![
        info(
            "program",
            "Program",
            "{name} is open",
            vec![field("name", json!(""), text)],
        ),
        info("mute", "Muted", "The microphone is off", Vec::new()),
        info(
            "code",
            "JavaScript",
            "",
            vec![field("js", json!("true"), code)],
        ),
    ]
}

pub(super) fn open_with_conditions(cx: &mut TestAppContext) -> Test<'_> {
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(1300.)));
    test.tell(News::Conditions(conditions()));
    test
}

impl Test<'_> {
    /// Opens the menu of a place and turns it into a block.
    pub(super) fn make_block(&mut self, on: &str, condition: &str) {
        self.right_click(on);
        // On an empty place there is only one of them.
        let empty = "menu Show something if…";
        if self.is_drawn(empty) {
            self.click(empty);
        } else {
            self.click(&format!("menu {MENU}"));
        }
        self.click(&format!("menu {condition}"));
    }

    fn block(&mut self) -> Block {
        self.profile().pages[0].blocks[0].clone()
    }

    fn blocks(&mut self) -> usize {
        self.profile().pages[0].blocks.len()
    }

    /// The daemon found out what the tests say.
    pub(super) fn decide(&mut self, values: &[bool], open: Option<u32>, is_held: bool) {
        let block = self.block();
        let tests = block.tests().zip(values).map(|(test, value)| TestState {
            id: test.id.clone(),
            value: Some(*value),
            message: None,
        });
        self.tell(News::Block(BlockState {
            block: block.id.clone(),
            open,
            is_held,
            tests: tests.collect(),
        }));
    }

    fn holds(&mut self) -> Vec<Option<u32>> {
        let calls = self.calls().into_iter().filter_map(|call| match call {
            Call::HoldBranch { branch, .. } => Some(branch),
            _ => None,
        });
        calls.collect()
    }
}

#[gpui::test]
fn what_is_there_becomes_the_last_branch(cx: &mut TestAppContext) {
    let mut test = open_with_conditions(cx);
    test.calls();
    test.make_block("key 0", "Program");
    let block = test.block();
    assert_eq!((block.keys.as_slice(), block.branches.len()), (&[0][..], 2));
    assert!(block.branches[0].when.is_some() && block.branches[0].keys.is_empty());
    assert_eq!(block.branches[1].keys[&0].id, "a");
    assert_eq!(block.otherwise(), Some(1));
    // The new branch is open, here and on the deck.
    assert_eq!(test.on_keys(), [key(1, "keys")]);
    assert!(test.is_drawn("block mark"));
    let calls = test.calls();
    let save = calls
        .iter()
        .position(|call| matches!(call, Call::SaveProfile(_)));
    let hold = calls
        .iter()
        .position(|call| matches!(call, Call::HoldBranch { .. }));
    assert!(save.unwrap() < hold.unwrap());

    test.drag_to("action builtin/volume", "key 0", NONE);
    assert_eq!(test.block().branches[0].keys[&0].action, "builtin/volume");
    test.click("branch 2");
    assert_eq!(test.on_keys(), [key(0, "clock"), key(1, "keys")]);
    assert_eq!(test.holds(), [Some(1)]);
    test.keys("ctrl-z ctrl-z");
    assert_eq!(test.blocks(), 0);
    assert_eq!(test.on_keys(), [key(0, "clock"), key(1, "keys")]);
    assert_eq!(test.holds(), [None]);
}

#[gpui::test]
fn conditions_have_settings(cx: &mut TestAppContext) {
    let mut test = open_with_conditions(cx);
    test.make_block("key 0", "Program");
    let id = test.block().tests().next().unwrap().id.clone();
    test.click(&format!("field setting {id} name"));
    test.cx.simulate_input("Firefox");
    test.cx.run_until_parked();
    let first = |test: &mut Test<'_>| test.block().tests().next().unwrap().clone();
    assert_eq!(first(&mut test).settings, json!({"name": "Firefox"}));
    let words = |test: &mut Test<'_>| {
        test.editor.read_with(test.cx, |this, _| {
            let block = this.chosen_block().unwrap();
            this.words_of(block.branches[0].when.as_ref().unwrap())
        })
    };
    assert_eq!(words(&mut test), "Firefox is open");
    test.click(&format!("reset setting {id} name"));
    assert_eq!(first(&mut test).settings, json!({}));
    assert_eq!(words(&mut test), "… is open");
    test.keys("ctrl-z");
    assert_eq!(words(&mut test), "Firefox is open");

    test.click("choice Not true");
    assert_eq!(words(&mut test), "not (Firefox is open)");
    test.click("combine");
    test.click("menu Or");
    test.click("menu Muted");
    assert_eq!(
        words(&mut test),
        "not (Firefox is open) or the microphone is off"
    );
    test.click("choice All of");
    test.click("add condition");
    test.click("menu Muted");
    assert_eq!(
        words(&mut test),
        "not (Firefox is open) and the microphone is off and the microphone is off"
    );
    test.click("remove condition 3");
    test.click("remove condition 1");
    assert_eq!(words(&mut test), "the microphone is off");
    test.click("condition");
    test.click("menu Program");
    assert_eq!(first(&mut test).kind, "when/program");
}

#[gpui::test]
fn groups_have_an_end(cx: &mut TestAppContext) {
    let mut test = open_with_conditions(cx);
    test.make_block("key 0", "Muted");
    for path in ["", " 1", " 1 1", " 1 1 1"] {
        test.click(&format!("combine{path}"));
        test.click("menu And");
        test.click("menu Muted");
    }
    let when = test.block().branches[0].when.clone().unwrap();
    assert_eq!((when.depth(), when.tests().len()), (3, 4));
    let notice = test
        .editor
        .read_with(test.cx, |this, _| this.notice.is_some());
    assert!(notice);
}

#[gpui::test]
fn branches_move_copy_and_go(cx: &mut TestAppContext) {
    let mut test = open_with_conditions(cx);
    test.make_block("key 0", "Program");
    test.drag_to("action builtin/volume", "key 0", NONE);
    test.click("add branch");
    test.click("menu Muted");
    let kinds = |test: &mut Test<'_>| {
        let block = test.block();
        let kinds = block.branches.iter().map(|branch| {
            let tests = branch.tests();
            tests.first().map(|test| test.kind.replace("when/", ""))
        });
        kinds.map(Option::unwrap_or_default).collect::<Vec<_>>()
    };
    assert_eq!(kinds(&mut test), ["program", "mute", ""]);
    test.click("branch menu 1");
    test.click("menu Duplicate branch");
    let block = test.block();
    assert_eq!(kinds(&mut test), ["program", "program", "mute", ""]);
    assert_ne!(block.branches[0].keys[&0].id, block.branches[1].keys[&0].id);
    assert_ne!(
        block.branches[0].tests()[0].id,
        block.branches[1].tests()[0].id
    );
    test.click("branch menu 2");
    test.click("menu Move down");
    assert_eq!(kinds(&mut test), ["program", "mute", "program", ""]);
    // The last one is always the last one.
    test.click("branch menu 3");
    test.click("menu Move down");
    assert_eq!(kinds(&mut test), ["program", "mute", "program", ""]);
    test.keys("escape");
    test.click("branch menu 4");
    test.click("menu Remove branch");
    assert_eq!(kinds(&mut test), ["program", "mute", "program"]);
    // An action on "Otherwise" makes that branch again.
    test.drag_to("action builtin/clock", "branch rest", NONE);
    let block = test.block();
    assert_eq!(block.otherwise(), Some(3));
    assert_eq!(block.branches[3].keys[&0].action, "builtin/clock");
    test.drag_to("key 1", "branch 2", NONE);
    let page = test.profile().pages[0].clone();
    assert_eq!(page.blocks[0].branches[1].keys[&0].id, "b");
    assert!(!page.keys.contains_key(&1));
    test.click("branch menu 1");
    test.click("menu Remove all conditions, keep this item");
    assert_eq!(test.blocks(), 0);
    assert_eq!(test.on_keys(), [key(0, "volume")]);
}

#[gpui::test]
fn there_is_an_end_of_branches(cx: &mut TestAppContext) {
    let mut test = open_with_conditions(cx);
    test.make_block("key 0", "Muted");
    for _ in 0..MOST_BRANCHES {
        test.click("add branch");
        test.click("menu Muted");
    }
    assert_eq!(test.block().branches.len(), MOST_BRANCHES);
    assert_eq!(test.block().otherwise(), Some(MOST_BRANCHES - 1));
}

#[gpui::test]
fn shows_which_branch_is_true(cx: &mut TestAppContext) {
    let mut test = open_with_conditions(cx);
    test.make_block("key 0", "Program");
    test.decide(&[true], Some(0), true);
    assert!(test.is_drawn("now 1"));
    // Held open, although something else is true.
    test.decide(&[false], Some(0), true);
    assert!(!test.is_drawn("now 1") && test.is_drawn("now 2"));
    assert_eq!(test.on_keys(), [key(1, "keys")]);
    // Another place: the window goes along with the deck again.
    test.calls();
    test.click("key 1");
    assert_eq!(test.holds(), [None]);
    test.decide(&[false], Some(1), false);
    assert_eq!(test.on_keys(), [key(0, "clock"), key(1, "keys")]);
    test.decide(&[true], Some(0), false);
    assert_eq!(test.on_keys(), [key(1, "keys")]);
    // Only looking at it holds nothing.
    test.click("key 0");
    test.decide(&[false], Some(1), false);
    assert_eq!(test.on_keys(), [key(1, "keys")]);
    assert_eq!(test.holds(), []);
}

#[gpui::test]
fn the_strip_dials_and_background_too(cx: &mut TestAppContext) {
    let mut test = open_with_conditions(cx);
    let select = |test: &mut Test<'_>, spot: Spot| {
        test.editor
            .update(test.cx, |this, cx| this.select(vec![spot], cx));
        test.cx.run_until_parked();
    };
    let make = |test: &mut Test<'_>| {
        test.editor
            .update(test.cx, |this, cx| this.make_block("when/mute", false, cx));
        test.cx.run_until_parked();
    };
    select(&mut test, Spot::Widget("w".into()));
    make(&mut test);
    let block = test.block();
    assert_eq!(
        block.strip.map(|part| (part.x, part.width)),
        Some((200, 200))
    );
    assert_eq!(block.branches[1].strip[0].item.id, "w");
    // The empty part is still there to put something on.
    assert_eq!(test.selected(), [Spot::Gap(300)]);
    test.drag_to("action builtin/volume", "branch 1", NONE);
    assert_eq!(test.block().branches[0].strip.len(), 1);
    // Its edges are walls.
    let (right, to) = (test.strip(396.), test.strip(592.));
    test.drag(right, to, NONE);
    assert_eq!(test.widgets(), [(200, 200)]);

    test.drag_to("action builtin/volume", "dial 3", NONE);
    make(&mut test);
    let page = test.profile().pages[0].clone();
    assert!(page.dials.is_empty());
    assert!(page.blocks[1].branches[1].dial.is_some());
    // A widget cannot take the dial away.
    select(&mut test, Spot::Widget(test_widget(&page)));
    test.click("choice 4");
    assert_eq!(test.profile().pages[0].blocks[1].dial, Some(3));
    assert!(test.page().strip.iter().all(|w| !w.dials.contains(&3)));

    select(&mut test, Spot::Background);
    make(&mut test);
    assert!(test.profile().pages[0].blocks[2].background);
}

fn test_widget(page: &Page) -> String {
    page.blocks[0].branches[0].strip[0].item.id.clone()
}

#[gpui::test]
fn not_on_slides_and_pinned_items(cx: &mut TestAppContext) {
    let mut test = open_with_conditions(cx);
    let make = |test: &mut Test<'_>| {
        test.editor
            .update(test.cx, |this, cx| this.make_block("when/mute", false, cx));
        test.cx.run_until_parked();
        test.editor
            .read_with(test.cx, |this, _| this.notice.is_some())
    };
    test.choose("key 0", "Make a slideshow");
    test.right_click("key 0");
    assert!(!test.is_drawn_by(&format!("menu {MENU}")));
    test.keys("escape");
    assert!(make(&mut test));
    assert_eq!(test.blocks(), 0);
    test.choose("key 1", "Pin to all pages");
    assert!(make(&mut test));
    assert_eq!(test.blocks(), 0);
    // And no slideshow where a block is.
    test.click("key 2");
    make(&mut test);
    assert_eq!(test.blocks(), 1);
    test.editor.update(test.cx, |this, cx| this.make_show(cx));
    assert_eq!(test.profile().pages[0].shows.len(), 1);
}

#[gpui::test]
fn copies_of_a_page_have_their_own_tests(cx: &mut TestAppContext) {
    let mut test = open_with_conditions(cx);
    test.make_block("key 0", "Muted");
    let page = test.block();
    test.editor.update(test.cx, |this, cx| {
        this.document.duplicate_page("main");
        this.changed(cx);
    });
    let profile = test.profile();
    let copy = profile
        .pages
        .iter()
        .find(|page| page.id != "main" && !page.blocks.is_empty());
    let copy = &copy.unwrap().blocks[0];
    assert_ne!(copy.id, page.id);
    let ids = |block: &Block| block.tests().map(|t| t.id.clone()).collect::<Vec<_>>();
    assert_ne!(ids(copy), ids(&page));
}

#[gpui::test]
fn code_of_a_condition_is_saved_and_allowed(cx: &mut TestAppContext) {
    use usrdeck_core::grant::{CodeState, SubjectKind, hash_item};
    let mut test = open_with_conditions(cx);
    test.make_block("key 0", "JavaScript");
    let id = test.block().tests().next().unwrap().id.clone();
    let saved = test.profile();
    test.calls();
    test.tell(News::Profile(Box::new(saved)));
    assert!(test.is_drawn("button Edit code…"));
    test.editor.update(test.cx, |this, cx| {
        this.set_code(&id, &[("js".into(), "1 > 2".into())], cx);
    });
    let settings = json!({"js": "1 > 2"});
    let calls = test.calls();
    let is_code = |call: &Call| matches!(call, Call::SaveCode { item, settings: new } if *item == id && *new == settings);
    assert!(calls.iter().any(is_code));
    test.tell(News::Code(vec![CodeState {
        subject: id.clone(),
        kind: SubjectKind::Item,
        name: "JavaScript".into(),
        profile: Some("one".into()),
        hash: hash_item(&id, &settings),
        wants: Vec::new(),
        granted: None,
    }]));
    test.click("button Run it");
    let calls = test.calls();
    let is_grant = |call: &Call| matches!(call, Call::Grant { subject, .. } if *subject == id);
    assert!(calls.iter().any(is_grant));
}

#[gpui::test]
fn how_a_block_changes(cx: &mut TestAppContext) {
    let mut test = open_with_conditions(cx);
    test.make_block("key 0", "Muted");
    test.click("block settings");
    test.click("change");
    test.click("menu Slide up");
    test.click("choice Slow");
    let change = test.block().change;
    assert_eq!(
        (change.kind, change.ms),
        (usrdeck_core::show::ChangeKind::SlideUp, 800)
    );
    assert!(matches!(
        test.block().branches[0].when,
        Some(Condition::Test(_))
    ));
}
