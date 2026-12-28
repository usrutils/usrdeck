// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Items that cover several keys as one large picture.
//!
//! An item is saved on its first key, at the top left, with the size that somebody wants. What it
//! really covers depends on the deck and on what else is there: it never goes over the end of a
//! row, over a key that has something itself, or in or out of a slideshow. So nothing ever
//! disappears below it, and a profile works on every deck.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::model::{DeckInfo, Item, Page};

/// As a width it is the whole row, because no deck has more keys in one.
pub const WHOLE: u8 = 32;

/// How many keys an item wants, see `ActionInfo::spans_keys`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeySize {
    pub columns: u8,
    pub rows: u8,
}

impl Default for KeySize {
    fn default() -> Self {
        Self {
            columns: 1,
            rows: 1,
        }
    }
}

impl KeySize {
    /// Whether it is an ordinary key.
    pub fn is_one(&self) -> bool {
        self.columns <= 1 && self.rows <= 1
    }
}

/// The keys with a picture. By default there are none, and nothing covers more than its own key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Grid {
    pub columns: u8,
    pub rows: u8,
}

impl DeckInfo {
    pub fn grid(&self) -> Grid {
        Grid {
            columns: self.columns,
            rows: self.rows,
        }
    }
}

impl Grid {
    /// From the top left, with the first one at `key`. Those beside the deck are left out.
    pub fn keys(self, key: u8, size: KeySize) -> Vec<u8> {
        let columns = u32::from(self.columns).max(1);
        let (x, y) = (u32::from(key) % columns, u32::from(key) / columns);
        let right = (x + u32::from(size.columns.max(1))).min(columns);
        let bottom = (y + u32::from(size.rows.max(1))).min(u32::from(self.rows));
        let keys = (y..bottom).flat_map(|y| (x..right).map(move |x| y * columns + x));
        keys.filter_map(|key| u8::try_from(key).ok()).collect()
    }
}

/// Which keys the items of a page really cover. Only those with more than one are in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spread {
    sizes: BTreeMap<u8, KeySize>,
    /// From a covered key to the one that has the item.
    covered: BTreeMap<u8, u8>,
}

impl Spread {
    /// `spaces` are the keys of slideshows, whose items stay among themselves.
    pub fn new<'a>(
        items: &BTreeMap<u8, Item>,
        spaces: impl Iterator<Item = &'a [u8]>,
        grid: Grid,
    ) -> Self {
        let spaces: Vec<&[u8]> = spaces.collect();
        let space = |key: u8| spaces.iter().position(|space| space.contains(&key));
        let mut spread = Self::default();
        for (key, item) in items.iter().filter(|(_, item)| !item.size.is_one()) {
            let is_free = |other: &u8| {
                !items.contains_key(other)
                    && !spread.covered.contains_key(other)
                    && space(*other) == space(*key)
            };
            let wanted = item.size;
            let row = grid.keys(*key, KeySize { rows: 1, ..wanted });
            let columns = 1 + row.iter().skip(1).take_while(|key| is_free(key)).count();
            let columns = u8::try_from(columns).unwrap_or(u8::MAX);
            let all = grid.keys(*key, KeySize { columns, ..wanted });
            let rows = all.chunks(columns.into()).skip(1);
            let rows = 1 + rows.take_while(|row| row.iter().all(is_free)).count();
            let rows = u8::try_from(rows).unwrap_or(u8::MAX);
            let size = KeySize { columns, rows };
            if size.is_one() {
                continue;
            }
            let covered = grid.keys(*key, size).into_iter().skip(1);
            spread.covered.extend(covered.map(|other| (other, *key)));
            spread.sizes.insert(*key, size);
        }
        spread
    }

    /// The key that has the item. For keys that nothing covers, it is the key itself.
    pub fn owner(&self, key: u8) -> u8 {
        self.covered.get(&key).copied().unwrap_or(key)
    }

    /// Whether an item on another key covers it.
    pub fn is_covered(&self, key: u8) -> bool {
        self.covered.contains_key(&key)
    }

    /// How much the item on this key covers.
    pub fn size(&self, key: u8) -> KeySize {
        self.sizes.get(&key).copied().unwrap_or_default()
    }
}

impl Page {
    /// What its items cover, beside its slideshows and conditions.
    pub fn spread(&self, grid: Grid) -> Spread {
        let shows = self.shows.iter().map(|show| show.keys.as_slice());
        let blocks = self.blocks.iter().map(|block| block.keys.as_slice());
        Spread::new(&self.keys, shows.chain(blocks), grid)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::block::{Block, Branch};
    use crate::model::Profile;
    use crate::show::{Show, Slide};

    const PLUS: Grid = Grid {
        columns: 4,
        rows: 2,
    };

    fn item(id: &str, columns: u8, rows: u8) -> Item {
        let size = json!({"columns": columns, "rows": rows});
        serde_json::from_value(json!({"id": id, "action": "a/b", "size": size})).unwrap()
    }

    fn page(items: &[(u8, Item)]) -> Page {
        Page {
            keys: items.iter().cloned().collect(),
            ..Page::default()
        }
    }

    fn size(columns: u8, rows: u8) -> KeySize {
        KeySize { columns, rows }
    }

    #[test]
    fn an_ordinary_size_is_not_in_the_file() {
        let old = json!({"id": "a", "action": "a/b"});
        let one: Item = serde_json::from_value(old).unwrap();
        assert_eq!(one.size, size(1, 1));
        assert!(!serde_json::to_string(&one).unwrap().contains("size"));
        let wide = serde_json::to_value(item("a", 4, 1)).unwrap();
        assert_eq!(wide["size"], json!({"columns": 4, "rows": 1}));
    }

    #[test]
    fn covers_only_what_is_free() {
        let of = |items: &[(u8, Item)], key| page(items).spread(PLUS).size(key);
        assert_eq!(of(&[(0, item("a", WHOLE, 1))], 0), size(4, 1));
        // Never over the end of a row or of the deck.
        assert_eq!(of(&[(2, item("a", 4, 4))], 2), size(2, 2));
        let right = [(0, item("a", 4, 2)), (3, item("b", 1, 1))];
        assert_eq!(of(&right, 0), size(3, 2));
        let below = [(0, item("a", 4, 2)), (5, item("b", 1, 1))];
        assert_eq!(of(&below, 0), size(4, 1));
        // The first one gets what both want.
        let both = [
            (0, item("a", 2, 2)),
            (3, item("b", 1, 1)),
            (6, item("c", 4, 1)),
            (2, item("d", 1, 2)),
        ];
        assert_eq!(of(&both, 0), size(2, 2));
        assert_eq!(of(&both, 6), size(2, 1));
        // Keys without a picture, and decks that nobody knows.
        assert_eq!(of(&[(8, item("a", 2, 1))], 8), size(1, 1));
        let none = page(&[(0, item("a", 4, 1))]).spread(Grid::default());
        assert_eq!(none, Spread::default());
        let spread = page(&[(1, item("a", 2, 2))]).spread(PLUS);
        let owners: Vec<u8> = (0..8).map(|key| spread.owner(key)).collect();
        assert_eq!(owners, [0, 1, 1, 3, 4, 1, 1, 7]);
    }

    #[test]
    fn stays_inside_or_outside_of_a_slideshow() {
        let mut page = page(&[(0, item("a", 4, 2))]);
        page.shows.push(Show {
            id: "show".into(),
            keys: vec![2, 3, 4, 5, 6, 7],
            slides: vec![Slide {
                keys: [(4, item("b", 4, 1))].into(),
                ..Slide::default()
            }],
            ..Show::default()
        });
        assert_eq!(page.spread(PLUS).size(0), size(2, 1));
        let shown = page.with_slides(|_| 0);
        let spaces = page.shows.iter().map(|show| show.keys.as_slice());
        let spread = Spread::new(&shown.keys, spaces, PLUS);
        assert_eq!((spread.size(0), spread.size(4)), (size(2, 1), size(4, 1)));
    }

    #[test]
    fn what_is_pinned_does_not_take_covered_keys() {
        let profile = |pinned: &[(u8, Item)]| Profile {
            format: crate::model::FORMAT,
            id: "p".into(),
            name: String::new(),
            pages: vec![page(&[(0, item("wide", 3, 1))])],
            pinned: page(pinned),
            soundboards: Vec::new(),
        };
        let small = profile(&[(2, item("x", 1, 1)), (3, item("y", 1, 1))]);
        let shown = small.as_shown(&small.pages[0], PLUS, |_| 0);
        assert_eq!(shown.keys.keys().collect::<Vec<_>>(), [&0, &3]);
        let wide = profile(&[(4, item("x", WHOLE, 1))]);
        let shown = wide.as_shown(&wide.pages[0], PLUS, |_| 0);
        assert_eq!(shown.spread(PLUS).size(4), size(4, 1));

        // The same in a place with conditions.
        let mut block = small;
        let keys = std::mem::take(&mut block.pages[0].keys);
        block.pages[0].blocks.push(Block {
            id: "block".into(),
            keys: vec![0, 1, 2, 3],
            branches: vec![Branch {
                keys,
                ..Branch::default()
            }],
            ..Block::default()
        });
        let shown = block.as_shown(&block.pages[0], PLUS, |_| 0);
        assert_eq!(shown.keys.keys().collect::<Vec<_>>(), [&0, &3]);
    }
}
