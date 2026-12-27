// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Where widgets go on the touch strip. It has no fixed slots, only edges that attract.

use usrdeck_core::model::{Page, Widget};

/// Edges closer than this jump onto each other.
const PULL: u32 = 14;
/// Narrower ones could not be read or grabbed.
pub const MIN_WIDTH: u32 = 40;

/// The touch strip and what is above it, in pixels of the strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strip {
    pub width: u32,
    /// Distance of the lines that attract edges: the width that belongs to one dial.
    pub grid: u32,
    pub dials: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
}

/// The parts without a widget, from left to right.
pub fn gaps(page: &Page, strip: Strip, except: Option<&str>) -> Vec<(u32, u32)> {
    let mut taken: Vec<_> = page
        .strip
        .iter()
        .filter(|widget| Some(widget.item.id.as_str()) != except)
        .map(|widget| (widget.x, widget.x.saturating_add(widget.width)))
        .collect();
    taken.sort_unstable();
    let mut gaps = Vec::new();
    let mut start = 0;
    for (from, to) in taken {
        if from > start {
            gaps.push((start, from.min(strip.width)));
        }
        start = start.max(to);
    }
    if start < strip.width {
        gaps.push((start, strip.width));
    }
    // Widgets are either inside of a slideshow or a block, or outside.
    for wall in crate::shown::parts(page).flat_map(|part| [part.range().start, part.range().end]) {
        let cut = |(from, to): (u32, u32)| {
            if from < wall && wall < to {
                vec![(from, wall), (wall, to)]
            } else {
                vec![(from, to)]
            }
        };
        gaps = gaps.into_iter().flat_map(cut).collect();
    }
    gaps
}

/// The free place nearest to where a widget is held. It gets narrower when there is less room.
pub fn fit(
    page: &Page,
    strip: Strip,
    x: i64,
    width: u32,
    except: Option<&str>,
    snap: bool,
) -> Option<(u32, u32)> {
    let middle = x + i64::from(width) / 2;
    let distance = |&(from, to): &(u32, u32)| {
        let (from, to) = (i64::from(from), i64::from(to));
        (from - middle).max(middle - to).max(0)
    };
    let (from, to) = gaps(page, strip, except)
        .into_iter()
        .filter(|(from, to)| to - from >= MIN_WIDTH)
        .min_by_key(distance)?;
    let width = width.clamp(MIN_WIDTH, to - from);
    let last = to - width;
    let x = x.clamp(i64::from(from), i64::from(last)) as u32;
    if !snap {
        return Some((x, width));
    }
    let lefts = targets(strip, from, to);
    let rights = targets(strip, from, to)
        .into_iter()
        .filter_map(|target| target.checked_sub(width));
    let near = lefts
        .into_iter()
        .chain(rights)
        .filter(|target| (from..=last).contains(target) && target.abs_diff(x) <= PULL)
        .min_by_key(|target| target.abs_diff(x));
    Some((near.unwrap_or(x), width))
}

/// Everything an edge between `from` and `to` can jump to.
fn targets(strip: Strip, from: u32, to: u32) -> Vec<u32> {
    let grid = strip.grid.max(1);
    let lines = (0..=strip.width / grid).map(|line| line * grid);
    lines
        .filter(|line| (from..=to).contains(line))
        .chain([from, to])
        .collect()
}

/// The new place of a widget while one of its edges is moved to `at`.
pub fn resize(
    page: &Page,
    strip: Strip,
    id: &str,
    edge: Edge,
    at: i64,
    snap: bool,
) -> Option<(u32, u32)> {
    let widget = page.strip.iter().find(|widget| widget.item.id == id)?;
    let end = widget.x + widget.width;
    let (from, to) = gaps(page, strip, Some(id))
        .into_iter()
        .find(|(from, to)| (*from..*to).contains(&widget.x))?;
    let (from, to) = match edge {
        Edge::Left => (from, end.saturating_sub(MIN_WIDTH).max(from)),
        Edge::Right => ((widget.x + MIN_WIDTH).min(to), to),
    };
    let mut at = at.clamp(i64::from(from), i64::from(to)) as u32;
    if snap {
        let near = targets(strip, from, to)
            .into_iter()
            .filter(|target| target.abs_diff(at) <= PULL)
            .min_by_key(|target| target.abs_diff(at));
        at = near.unwrap_or(at);
    }
    Some(match edge {
        Edge::Left => (at, end - at),
        Edge::Right => (widget.x, at - widget.x),
    })
}

/// The dials below a part of the strip.
pub fn dials_below(strip: Strip, x: u32, width: u32) -> Vec<u8> {
    (0..strip.dials)
        .filter(|dial| {
            let middle = u32::from(*dial) * strip.grid + strip.grid / 2;
            (x..x + width).contains(&middle)
        })
        .collect()
}

/// Moves a widget. Dials that were only linked because they are below it are linked again.
pub fn place(page: &mut Page, strip: Strip, id: &str, (x, width): (u32, u32)) {
    let Some(ix) = page.strip.iter().position(|widget| widget.item.id == id) else {
        return;
    };
    let widget = &page.strip[ix];
    let follows = same(&widget.dials, &dials_below(strip, widget.x, widget.width));
    if follows {
        let others = page.strip.iter().filter(|widget| widget.item.id != id);
        let taken = others.flat_map(|widget| widget.dials.clone());
        let blocks = page.blocks.iter().filter_map(|block| block.dial);
        let taken: Vec<_> = taken.chain(blocks).collect();
        let mut dials = dials_below(strip, x, width);
        dials.retain(|dial| !taken.contains(dial));
        page.strip[ix].dials = dials;
    }
    page.strip[ix].x = x;
    page.strip[ix].width = width;
    page.strip.sort_by_key(|widget| widget.x);
}

fn same(one: &[u8], other: &[u8]) -> bool {
    one.len() == other.len() && one.iter().all(|dial| other.contains(dial))
}

/// Links a dial to a widget, or takes the link away. A dial belongs to one widget only.
pub fn toggle_link(page: &mut Page, id: &str, dial: u8) {
    // The widget would win over all branches.
    if page.block_on_dial(dial).is_some() {
        return;
    }
    for widget in &mut page.strip {
        let linked = widget.dials.contains(&dial);
        widget.dials.retain(|other| *other != dial);
        if widget.item.id == id && !linked {
            widget.dials.push(dial);
            widget.dials.sort_unstable();
        }
    }
}

/// Two widgets change places and keep their widths where that is possible.
pub fn swap(page: &mut Page, strip: Strip, one: &str, other: &str) {
    let find = |id: &str| page.strip.iter().position(|widget| widget.item.id == id);
    let (Some(one), Some(other)) = (find(one), find(other)) else {
        return;
    };
    let (left, right) = if page.strip[one].x <= page.strip[other].x {
        (one, other)
    } else {
        (other, one)
    };
    if left == right {
        return;
    }
    let (from, to) = {
        let (left, right) = (&page.strip[left], &page.strip[right]);
        (left.x, right.x + right.width)
    };
    let between = page
        .strip
        .iter()
        .enumerate()
        .any(|(ix, widget): (usize, &Widget)| {
            ix != left && ix != right && (from..to).contains(&widget.x)
        });
    let (left_width, right_width) = (page.strip[left].width, page.strip[right].width);
    let right_x = page.strip[right].x;
    // Both places first, because the links of one depend on those of the other.
    let (new_left, new_right) = if between {
        ((right_x, right_width), (from, left_width))
    } else {
        ((to - left_width, left_width), (from, right_width))
    };
    let below = |ix: usize| {
        let widget: &Widget = &page.strip[ix];
        same(&widget.dials, &dials_below(strip, widget.x, widget.width))
    };
    let (left_follows, right_follows) = (below(left), below(right));
    for (ix, follows) in [(left, left_follows), (right, right_follows)] {
        if follows {
            page.strip[ix].dials = Vec::new();
        }
    }
    for (ix, follows, (x, width)) in [
        (left, left_follows, new_left),
        (right, right_follows, new_right),
    ] {
        let taken: Vec<u8> = page.strip.iter().flat_map(|w| w.dials.clone()).collect();
        let widget = &mut page.strip[ix];
        widget.x = x;
        widget.width = width;
        if follows {
            widget.dials = dials_below(strip, x, width);
            widget.dials.retain(|dial| !taken.contains(dial));
        }
    }
    page.strip.sort_by_key(|widget| widget.x);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spot::tests::item;

    const STRIP: Strip = Strip {
        width: 800,
        grid: 200,
        dials: 4,
    };

    fn page(widgets: &[(&str, u32, u32)]) -> Page {
        let widget = |&(id, x, width): &(&str, u32, u32)| Widget {
            x,
            width,
            dials: dials_below(STRIP, x, width),
            item: item(id),
        };
        Page {
            strip: widgets.iter().map(widget).collect(),
            ..Page::default()
        }
    }

    fn places(page: &Page) -> Vec<(&str, u32, u32)> {
        let place = |widget: &'_ Widget| (widget.x, widget.width);
        page.strip
            .iter()
            .map(|widget| (widget.item.id.as_str(), place(widget).0, place(widget).1))
            .collect()
    }

    #[test]
    fn finds_room_and_snaps() {
        let page = page(&[("a", 200, 150)]);
        assert_eq!(gaps(&page, STRIP, None), [(0, 200), (350, 800)]);
        let fit = |x, width, snap| super::fit(&page, STRIP, x, width, None, snap);
        assert_eq!(fit(-40, 200, true), Some((0, 200)));
        // To the line at 400, to the neighbor, and with the right edge to the line at 600.
        assert_eq!(fit(409, 120, true), Some((400, 120)));
        assert_eq!(fit(357, 120, true), Some((350, 120)));
        assert_eq!(fit(490, 120, true), Some((480, 120)));
        assert_eq!(fit(409, 120, false), Some((409, 120)));
        // Held over the widget, it goes to the nearer side and gets narrower if it must.
        assert_eq!(fit(210, 300, false), Some((350, 300)));
        assert_eq!(fit(0, 300, true), Some((0, 200)));
    }

    #[test]
    fn a_full_strip_has_no_room() {
        let page = page(&[("a", 0, 400), ("b", 420, 380)]);
        assert_eq!(fit(&page, STRIP, 0, 200, None, true), None);
        assert_eq!(
            fit(&page, STRIP, 500, 380, Some("b"), true),
            Some((420, 380))
        );
    }

    #[test]
    fn edges_stop_at_neighbors() {
        let page = page(&[("a", 0, 200), ("b", 300, 200), ("c", 700, 100)]);
        let resize = |edge, at, snap| super::resize(&page, STRIP, "b", edge, at, snap);
        assert_eq!(resize(Edge::Right, 900, true), Some((300, 400)));
        assert_eq!(resize(Edge::Right, 607, true), Some((300, 300)));
        assert_eq!(resize(Edge::Right, 607, false), Some((300, 307)));
        assert_eq!(resize(Edge::Right, 0, false), Some((300, MIN_WIDTH)));
        assert_eq!(resize(Edge::Left, 10, true), Some((200, 300)));
        assert_eq!(resize(Edge::Left, 499, false), Some((460, MIN_WIDTH)));
    }

    #[test]
    fn links_follow_until_somebody_changes_them() {
        let mut page = page(&[("a", 0, 200)]);
        place(&mut page, STRIP, "a", (200, 400));
        assert_eq!(page.strip[0].dials, [1, 2]);
        toggle_link(&mut page, "a", 0);
        place(&mut page, STRIP, "a", (600, 200));
        assert_eq!(page.strip[0].dials, [0, 1, 2]);
    }

    #[test]
    fn a_dial_belongs_to_one_widget() {
        let mut page = page(&[("a", 0, 200), ("b", 200, 200)]);
        toggle_link(&mut page, "b", 0);
        assert!(page.strip[0].dials.is_empty());
        assert_eq!(page.strip[1].dials, [0, 1]);
        toggle_link(&mut page, "b", 0);
        assert_eq!(page.strip[1].dials, [1]);
    }

    #[test]
    fn widgets_change_places() {
        let mut page = page(&[("a", 0, 200), ("b", 200, 400), ("c", 600, 200)]);
        swap(&mut page, STRIP, "b", "a");
        assert_eq!(
            places(&page),
            [("b", 0, 400), ("a", 400, 200), ("c", 600, 200)]
        );
        assert_eq!(page.strip[0].dials, [0, 1]);
        assert_eq!(page.strip[1].dials, [2]);
        // With one in between, they take the place of the other as it is.
        swap(&mut page, STRIP, "b", "c");
        assert_eq!(
            places(&page),
            [("c", 0, 400), ("a", 400, 200), ("b", 600, 200)]
        );
    }
}
