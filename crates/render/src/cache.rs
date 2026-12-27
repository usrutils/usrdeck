// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Keeps what was made until it takes too much memory.

use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::Hash;

pub struct Cache<K, V> {
    entries: HashMap<K, Entry<V>>,
    size: usize,
    limit: usize,
    clock: u64,
}

struct Entry<V> {
    value: V,
    size: usize,
    used: u64,
}

impl<K: Hash + Eq, V: Clone> Cache<K, V> {
    pub fn new(limit: usize) -> Self {
        Self {
            entries: HashMap::new(),
            size: 0,
            limit,
            clock: 0,
        }
    }

    pub fn get<Q: Hash + Eq + ?Sized>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
    {
        self.clock += 1;
        let entry = self.entries.get_mut(key)?;
        entry.used = self.clock;
        Some(entry.value.clone())
    }

    pub fn insert(&mut self, key: K, value: V, size: usize) {
        if self.size + size > self.limit {
            self.shrink();
        }
        let entry = Entry {
            value,
            size,
            used: self.clock,
        };
        self.size += size;
        if let Some(old) = self.entries.insert(key, entry) {
            self.size -= old.size;
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.size = 0;
    }

    /// Drops the half that was not used for the longest time, so this does not happen often.
    fn shrink(&mut self) {
        let mut times: Vec<u64> = self.entries.values().map(|entry| entry.used).collect();
        times.sort_unstable();
        let Some(&middle) = times.get(times.len() / 2) else {
            return;
        };
        self.entries.retain(|_, entry| entry.used > middle);
        self.size = self.entries.values().map(|entry| entry.size).sum();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_entries_go_first() {
        let mut cache = Cache::new(10);
        for key in 0..10 {
            assert_eq!(cache.get(&key), None);
            cache.insert(key, key, 1);
        }
        assert_eq!(cache.get(&0), Some(0));
        cache.insert(10, 10, 1);
        assert_eq!(cache.get(&0), Some(0));
        assert_eq!(cache.get(&1), None);
        assert!(cache.size <= 10);
    }
}
