// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Items that cover several keys. The deck has two rows of four.

use usrdeck_core::span::{KeySize, WHOLE};

use super::*;

/// With bars on key 4, below the clock.
fn with_bars(cx: &mut TestAppContext) -> Test<'_> {
    let mut test = open(cx);
    let mut all = actions();
    let mut bars = all[0].clone();
    (bars.id, bars.spans_keys) = ("builtin/bars".into(), true);
    all.push(bars);
    test.tell(News::Actions(all));
    let mut new = profile();
    new.pages[0].keys.insert(4, item("bars", "bars"));
    test.tell(News::Profile(Box::new(new)));
    test
}

impl Test<'_> {
    fn size(&mut self) -> KeySize {
        let page = self.page();
        page.find("bars").unwrap().size
    }

    fn covered(&mut self) -> Vec<u8> {
        self.editor.read_with(self.cx, |this, _| {
            let page = this.document.page().unwrap();
            let owner = page.keys.iter().find(|(_, item)| item.id == "bars");
            let owner = *owner.unwrap().0;
            let spread = this.spread();
            let keys = (0..8).filter(|key| spread.owner(*key) == owner);
            keys.collect()
        })
    }
}

fn size(columns: u8, rows: u8) -> KeySize {
    KeySize { columns, rows }
}

#[gpui::test]
fn the_size_is_chosen_on_a_small_deck(cx: &mut TestAppContext) {
    let mut test = with_bars(cx);
    test.click("key 0");
    assert!(!test.is_drawn("span places"), "a clock has only one key");
    test.click("key 4");
    test.click("span to key 6");
    assert_eq!((test.size(), test.covered()), (size(3, 1), vec![4, 5, 6]));
    test.click("whole row");
    assert_eq!(test.size(), size(WHOLE, 1));
    assert_eq!(test.covered(), [4, 5, 6, 7]);
    assert!(!test.is_drawn("whole row"));
    test.keys("ctrl-z");
    assert_eq!(test.size(), size(3, 1));
    test.keys("ctrl-z");
    assert_eq!(test.size(), size(1, 1));
    // Something is in the way, and what is above it is before the first key.
    test.click("key 5");
    test.click("key 4");
    test.drag_to("key 1", "key 6", NONE);
    test.click("key 4");
    test.click("span to key 7");
    test.click("span to key 0");
    assert_eq!(test.size(), size(1, 1));
    assert!(!test.is_drawn("whole row"));
    test.click("span to key 5");
    assert_eq!(test.size(), size(2, 1));
}

#[gpui::test]
fn every_covered_key_is_the_item(cx: &mut TestAppContext) {
    let mut test = with_bars(cx);
    test.click("key 4");
    test.click("span to key 6");
    let picture = RgbaImage::from_pixel(120, 120, image::Rgba([9, 0, 0, 255]));
    test.show_picture(Part::Key(5), picture);
    assert!(test.is_drawn("picture on key 5"));
    test.click("key 0");
    test.click("key 5");
    assert_eq!(test.selected(), [Spot::Key(4)]);
    // The arrows go over all of it.
    test.keys("right");
    assert_eq!(test.selected(), [Spot::Key(7)]);
    test.keys("left");
    assert_eq!(test.selected(), [Spot::Key(4)]);
    test.keys("up");
    assert_eq!(test.selected(), [Spot::Key(0)]);

    // It moves by one key, and back with the mouse on another key than the first one.
    test.drag_to("key 4", "key 5", NONE);
    assert_eq!(test.covered(), [5, 6, 7]);
    test.drag_to("key 7", "key 4", NONE);
    assert_eq!(test.covered(), [4, 5, 6]);
    // A copy has the same size, and goes to a key that is really free.
    test.keys("ctrl-d");
    assert_eq!(test.page().keys[&7].size, size(3, 1));
    test.keys("ctrl-z");
    // An item from another key changes places with it.
    test.drag_to("key 1", "key 6", NONE);
    assert_eq!(test.on_keys()[1..], [key(1, "bars"), key(4, "keys")]);
    assert_eq!(test.covered(), [1, 2, 3]);
}

/// All of its keys change together.
#[gpui::test]
fn a_slideshow_has_all_covered_keys(cx: &mut TestAppContext) {
    let mut test = with_bars(cx);
    test.click("key 4");
    test.click("span to key 6");
    let info = actions().remove(0);
    test.editor
        .update(test.cx, |this, cx| this.add_another(&info, cx));
    let shows = &test.profile().pages[0].shows;
    assert_eq!(shows[0].keys, [4, 5, 6]);
    assert_eq!(shows[0].slides[0].keys[&4].size, size(3, 1));
    assert_eq!(shows[0].slides[1].keys[&4].size, size(1, 1));
}

#[gpui::test]
fn what_is_pinned_waits_below(cx: &mut TestAppContext) {
    let mut test = with_bars(cx);
    let mut new = profile();
    let mut bars = item("bars", "bars");
    bars.size = size(3, 1);
    new.pages[0].keys.insert(4, bars);
    new.pinned.keys.insert(5, item("pinned", "clock"));
    test.tell(News::Profile(Box::new(new)));
    assert_eq!(test.covered(), [4, 5, 6]);
    test.click("key 4");
    test.click("reset keys");
    assert_eq!(test.page().keys[&5].id, "pinned");
    // Now it is in the way.
    test.click("span to key 6");
    assert_eq!(test.size(), size(1, 1));
}

#[gpui::test]
fn its_edges_can_be_dragged(cx: &mut TestAppContext) {
    let mut test = with_bars(cx);
    assert!(!test.is_drawn("right edge of key 0"), "a clock has one key");
    test.drag_to("right edge of key 4", "key 6", NONE);
    assert_eq!((test.size(), test.covered()), (size(3, 1), vec![4, 5, 6]));
    assert_eq!(test.selected(), [Spot::Key(4)]);
    // The next edge is where the item ends now. All of a drag is one step.
    test.drag_to("right edge of key 6", "key 7", NONE);
    assert_eq!(test.size(), size(4, 1));
    test.keys("ctrl-z");
    assert_eq!(test.size(), size(3, 1));
    test.drag_to("right edge of key 6", "key 0", NONE);
    assert_eq!(test.size(), size(1, 1), "never less than its first key");

    // It stops at a key that has something, also when the mouse goes on.
    test.drag_to("key 1", "key 6", NONE);
    test.drag_to("right edge of key 4", "key 7", NONE);
    assert_eq!(test.size(), size(2, 1));
}

#[gpui::test]
fn the_corner_changes_both(cx: &mut TestAppContext) {
    let mut test = with_bars(cx);
    test.drag_to("key 4", "key 2", NONE);
    test.drag_to("corner edge of key 2", "key 7", NONE);
    assert_eq!(
        (test.size(), test.covered()),
        (size(2, 2), vec![2, 3, 6, 7])
    );
    test.drag_to("bottom edge of key 6", "key 2", NONE);
    assert_eq!(test.size(), size(2, 1));
    // Without a change there is nothing to undo.
    test.drag_to("right edge of key 3", "key 3", NONE);
    test.keys("ctrl-z");
    assert_eq!(test.size(), size(2, 2));
}

#[gpui::test]
fn a_dragged_edge_shows_what_comes(cx: &mut TestAppContext) {
    let mut test = with_bars(cx);
    let from = test.at("right edge of key 4");
    let to = test.at("key 6");
    test.cx.simulate_mouse_down(from, MouseButton::Left, NONE);
    test.cx.simulate_mouse_move(to, MouseButton::Left, NONE);
    let covers = |test: &mut Test| {
        test.editor.read_with(test.cx, |this, _| {
            let keys = (0..8).filter(|key| this.would_cover(*key) == Some(true));
            keys.collect::<Vec<_>>()
        })
    };
    assert_eq!(covers(&mut test), [4, 5, 6]);
    assert!(test.is_drawn("right edge of key 6") && !test.is_drawn("right edge of key 4"));
    assert_eq!(test.size(), size(1, 1), "nothing is saved before the end");
    test.keys("escape");
    assert!(covers(&mut test).is_empty());
    test.cx.simulate_mouse_up(to, MouseButton::Left, NONE);
    assert_eq!(test.size(), size(1, 1));
}
