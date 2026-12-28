// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Moving slideshows and blocks, or only what they show, and pictures that arrive later.

use usrdeck_core::block::Block;

use super::block_tests::open_with_conditions;
use super::*;

const ONLY: &str = "menu Only the shown button";

impl Test<'_> {
    fn slide_keys(&mut self, slide: usize) -> Vec<(u8, String)> {
        let show = self.profile().pages[0].shows[0].clone();
        let keys = show.slides[slide].keys.iter();
        keys.map(|(key, item)| (*key, item.id.clone())).collect()
    }

    fn ids(&mut self) -> Vec<(u8, String)> {
        let keys = self.profile().pages[0].keys.clone().into_iter();
        keys.map(|(key, item)| (key, item.id)).collect()
    }

    fn first_block(&mut self) -> Block {
        self.profile().pages[0].blocks[0].clone()
    }
}

fn id(key: u8, id: &str) -> (u8, String) {
    (key, id.into())
}

/// A slideshow with "a" on its first slide and nothing on its second.
fn with_show(cx: &mut TestAppContext) -> Test<'_> {
    let mut test = open_with_conditions(cx);
    test.choose("key 0", "Make a slideshow");
    test
}

#[gpui::test]
fn asks_what_leaves_a_slideshow(cx: &mut TestAppContext) {
    let mut test = with_show(cx);
    let all = "menu The slideshow with all 2 slides";
    let before = test.profile();
    test.drag_to("key 0", "key 5", NONE);
    assert!(test.is_drawn_by(ONLY) && test.is_drawn_by(all));
    assert_eq!(test.profile(), before);
    test.keys("escape");
    assert_eq!(test.profile(), before);
    assert!(!test.is_drawn_by(ONLY));

    test.drag_to("key 0", "key 5", NONE);
    test.click(ONLY);
    assert_eq!(test.ids(), [id(1, "b"), id(5, "a")]);
    assert!(test.slide_keys(0).is_empty());
    test.keys("ctrl-z");
    assert_eq!(test.profile(), before);

    test.drag_to("key 0", "key 5", NONE);
    test.click(all);
    assert_eq!(test.ids(), [id(1, "b")]);
    assert_eq!(test.slide_keys(0), [id(5, "a")]);
    assert_eq!(test.profile().pages[0].shows[0].keys, [5]);
    assert_eq!(test.selected(), [Spot::Key(5)]);
    test.keys("ctrl-z");
    assert_eq!(test.profile(), before);
}

#[gpui::test]
fn asks_what_goes_into_a_slideshow(cx: &mut TestAppContext) {
    let mut test = with_show(cx);
    test.drag_to("key 1", "key 0", NONE);
    test.click(ONLY);
    assert_eq!(test.slide_keys(0), [id(0, "b")]);
    assert_eq!(test.ids(), [id(1, "a")]);
    test.drag_to("key 1", "key 0", NONE);
    test.click("menu The slideshow with all 2 slides");
    assert_eq!(test.profile().pages[0].shows[0].keys, [1]);
    assert_eq!(test.ids(), [id(0, "a")]);
    // A new action goes on the open slide, there is nothing else it could mean.
    test.drag_to("action builtin/volume", "key 1", NONE);
    assert!(!test.is_drawn_by(ONLY));
    assert_eq!(test.slide_keys(1).len() + test.slide_keys(0).len(), 1);
}

#[gpui::test]
fn asks_with_the_keyboard_too(cx: &mut TestAppContext) {
    let mut test = with_show(cx);
    test.click("key 0");
    test.keys("alt-right");
    assert!(test.is_drawn_by(ONLY));
    test.keys("down down enter");
    assert_eq!(test.profile().pages[0].shows[0].keys, [1]);
    assert_eq!(test.ids(), [id(0, "b")]);
}

#[gpui::test]
fn copies_all_of_it(cx: &mut TestAppContext) {
    let mut test = with_show(cx);
    let control = Modifiers {
        control: true,
        ..NONE
    };
    test.drag_to("key 0", "key 6", control);
    test.click("menu The slideshow with all 2 slides");
    let page = test.profile().pages[0].clone();
    assert_eq!((page.shows.len(), &*page.shows[1].keys), (2, &[6][..]));
    // Into one: the copy goes on the open slide.
    test.drag_to("key 1", "key 0", control);
    assert!(!test.is_drawn_by(ONLY));
    assert_ne!(test.slide_keys(0)[0].1, "b");
}

#[gpui::test]
fn an_empty_branch_takes_the_block_along(cx: &mut TestAppContext) {
    let mut test = open_with_conditions(cx);
    test.make_block("key 0", "Program");
    assert!(!test.page().keys.contains_key(&0));
    test.drag_to("key 0", "key 1", NONE);
    assert!(!test.is_drawn_by(ONLY));
    assert_eq!(test.first_block().keys, [1]);
    assert_eq!(test.ids(), [id(0, "b")]);
    test.click("branch 2");
    test.drag_to("key 1", "key 7", NONE);
    test.click(ONLY);
    let block = test.first_block();
    assert_eq!(block.keys, [1]);
    assert!(block.branches[1].keys.is_empty());
    assert_eq!(test.ids(), [id(0, "b"), id(7, "a")]);
    test.keys("ctrl-z");
    test.drag_to("key 1", "key 7", NONE);
    test.click("menu Everything, with its condition");
    assert_eq!(test.first_block().keys, [7]);
    assert_eq!(test.first_block().branches[1].keys[&7].id, "a");
}

#[gpui::test]
fn asks_on_the_strip_and_for_dials(cx: &mut TestAppContext) {
    let mut test = open_with_conditions(cx);
    let make = |test: &mut Test<'_>, spot: Spot| {
        test.editor.update(test.cx, |this, cx| {
            this.select(vec![spot], cx);
            this.make_block("when/mute", false, cx);
        });
        test.cx.run_until_parked();
        test.click("branch 2");
    };
    make(&mut test, Spot::Widget("w".into()));
    let (from, to) = (test.strip(300.), test.strip(700.));
    let all = "menu Everything, with its condition";
    test.drag(from, to, NONE);
    test.click(all);
    let block = test.first_block();
    assert_eq!(block.strip.map(|part| part.x), Some(600));
    assert_eq!(block.branches[1].strip[0].x, 600);
    // It fills its place, so the keyboard moves all of it.
    test.keys("alt-left");
    assert_eq!(test.first_block().strip.map(|part| part.x), Some(590));
    let (from, to) = (test.strip(690.), test.strip(100.));
    test.drag(from, to, NONE);
    test.click(ONLY);
    let page = test.profile().pages[0].clone();
    assert_eq!((page.strip.len(), page.strip[0].x), (1, 0));
    assert!(page.blocks[0].branches[1].strip.is_empty());

    test.drag_to("action builtin/volume", "dial 3", NONE);
    make(&mut test, Spot::Dial(3));
    test.drag_to("dial 3", "dial 2", NONE);
    test.click(all);
    assert_eq!(test.profile().pages[0].blocks[1].dial, Some(2));
}

#[gpui::test]
fn a_condition_for_what_is_there(cx: &mut TestAppContext) {
    let mut test = open_with_conditions(cx);
    test.choose("key 0", "Show this only if…");
    test.click("menu Program");
    let block = test.first_block();
    assert_eq!(block.branches.len(), 1);
    assert_eq!(block.branches[0].keys[&0].id, "a");
    assert_eq!(test.selected(), [Spot::Key(0)]);
    // The other way round, and back.
    test.click("branch menu 1");
    test.click("menu Swap with “Otherwise”");
    let block = test.first_block();
    assert!(block.branches[0].when.is_some() && block.branches[0].keys.is_empty());
    assert_eq!(block.branches[1].keys[&0].id, "a");
    test.click("branch menu 1");
    test.click("menu Swap with “Otherwise”");
    assert_eq!(test.first_block().branches[0].keys[&0].id, "a");
    test.keys("ctrl-z ctrl-z ctrl-z");
    assert_eq!(test.ids(), [id(0, "a"), id(1, "b")]);
}

// Pictures

fn picture(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("usrdeck-{}-{name}.png", spot::new_id()));
    image::RgbaImage::from_pixel(8, 8, image::Rgba([200, 40, 40, 255]))
        .save(&path)
        .unwrap();
    path
}

impl Test<'_> {
    fn answer(&mut self, file: PathBuf) {
        self.cx
            .simulate_path_prompt_response(|_| Some(vec![file.clone()]));
        // Files are read on another thread.
        for _ in 0..200 {
            self.cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(2));
        }
        std::fs::remove_file(file).ok();
    }

    fn icon(&mut self, id: &str) -> Option<String> {
        self.editor.read_with(self.cx, |this, _| {
            this.document
                .item(id)
                .and_then(|item| item.look.icon.clone())
        })
    }
}

/// The picker was gone after a click beside it, and the picture went nowhere.
#[gpui::test]
fn a_picture_arrives_after_the_picker_was_closed(cx: &mut TestAppContext) {
    let mut test = open_with_conditions(cx);
    test.make_block("key 0", "Program");
    test.click("branch 2");
    test.choose("key 0", "Change icon…");
    test.click("button Picture from a file…");
    test.keys("escape");
    // The other branch is open by then, and another key is selected.
    test.click("branch 1");
    test.click("key 3");
    test.answer(picture("late"));
    assert!(test.icon("a").is_some());
    let block = test.first_block();
    assert!(block.branches[1].keys[&0].look.icon.is_some());
    assert!(block.branches[0].keys.is_empty());
    assert_eq!(test.selected(), [Spot::Key(3)]);
}

#[gpui::test]
fn a_picture_while_the_deck_goes_to_another_branch(cx: &mut TestAppContext) {
    let mut test = open_with_conditions(cx);
    test.make_block("key 0", "Program");
    test.click("branch 2");
    test.choose("key 0", "Change icon…");
    test.click("button Picture from a file…");
    test.decide(&[true], Some(0), false);
    test.tell(News::Status(status("second")));
    test.answer(picture("meanwhile"));
    assert!(test.icon("a").is_some());
    let picker = test
        .editor
        .read_with(test.cx, |this, _| this.icon_picker.is_some());
    assert!(!picker);
}

#[gpui::test]
fn an_empty_branch_shows_a_picture(cx: &mut TestAppContext) {
    let mut test = open_with_conditions(cx);
    test.make_block("key 0", "Program");
    test.click("button Show a picture…");
    test.click("branch 2");
    test.answer(picture("empty"));
    let block = test.first_block();
    let item = &block.branches[0].keys[&0];
    assert!(item.action.is_empty() && item.look.icon.is_some());
    assert_eq!(block.branches[1].keys[&0].id, "a");
    assert_eq!(test.selected(), [Spot::Key(0)]);
    test.keys("ctrl-z");
    assert!(test.first_block().branches[0].keys.is_empty());
}
