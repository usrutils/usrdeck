// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Notifications that wait until the deck has room for them.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::Notice;

/// The most that wait, each of another app.
const MOST: usize = 5;
/// After that, one is no news any more.
const PATIENCE: Duration = Duration::from_secs(120);

/// The newest of an app, for all of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Waiting {
    /// The same on all decks.
    pub id: u64,
    pub notice: Arc<Notice>,
    pub count: u32,
    since: Instant,
}

#[derive(Debug, Default)]
pub struct Queue(Vec<Waiting>);

impl Queue {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn forget(&mut self, id: u64) {
        self.0.retain(|waiting| waiting.id != id);
    }

    pub fn push(&mut self, id: u64, notice: Arc<Notice>, now: Instant) {
        let same = self.0.iter_mut();
        let same = same.rev().find(|other| other.notice.app == notice.app);
        if let Some(same) = same {
            same.id = id;
            same.count += u32::from(!notice.is_update);
            same.since = now;
            let is_urgent = notice.is_urgent || same.notice.is_urgent;
            same.notice = notice;
            if is_urgent && !same.notice.is_urgent {
                Arc::make_mut(&mut same.notice).is_urgent = true;
            }
            return;
        }
        self.0.push(Waiting {
            id,
            notice,
            count: 1,
            since: now,
        });
        self.limit();
    }

    /// One that was on the deck, but not long enough. It is the next one.
    pub fn put_back(&mut self, waiting: Waiting) {
        let app = &waiting.notice.app;
        let newer = self.0.iter_mut().find(|other| other.notice.app == *app);
        if let Some(newer) = newer {
            newer.count += waiting.count;
        } else {
            self.0.insert(0, waiting);
            self.limit();
        }
    }

    /// The oldest go first, and urgent ones last.
    fn limit(&mut self) {
        while self.0.len() > MOST {
            let normal = self.0.iter().position(|waiting| !waiting.notice.is_urgent);
            self.0.remove(normal.unwrap_or(0));
        }
    }

    /// Urgent ones first, then the oldest.
    pub fn next(&mut self, now: Instant) -> Option<Waiting> {
        self.0
            .retain(|waiting| now.saturating_duration_since(waiting.since) < PATIENCE);
        let urgent = self.0.iter().position(|waiting| waiting.notice.is_urgent);
        let at = urgent.unwrap_or(0);
        (at < self.0.len()).then(|| self.0.remove(at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(app: &str, title: &str) -> Notice {
        Notice::new(app, title, "")
    }

    fn all(queue: &mut Queue, now: Instant) -> Vec<(String, String, u32)> {
        let next = || queue.next(now);
        std::iter::from_fn(next)
            .map(|one| (one.notice.app.clone(), one.notice.title.clone(), one.count))
            .collect()
    }

    fn row(app: &str, title: &str, count: u32) -> (String, String, u32) {
        (app.into(), title.into(), count)
    }

    #[test]
    fn those_of_one_app_are_one() {
        let now = Instant::now();
        let mut queue = Queue::default();
        for (id, (app, title)) in [("Chat", "a"), ("Mail", "b"), ("Chat", "c")]
            .into_iter()
            .enumerate()
        {
            queue.push(id as u64, notice(app, title).into(), now);
        }
        // A new volume is not a second message.
        let update = Notice {
            is_update: true,
            ..notice("Mail", "d")
        };
        queue.push(9, update.into(), now);
        assert_eq!(
            all(&mut queue, now),
            [row("Chat", "c", 2), row("Mail", "d", 1)]
        );
        assert!(queue.is_empty());
    }

    #[test]
    fn urgent_ones_come_first_and_stay() {
        let now = Instant::now();
        let mut queue = Queue::default();
        let urgent = Notice {
            is_urgent: true,
            ..notice("Power", "empty")
        };
        queue.push(0, urgent.into(), now);
        for app in 0..20 {
            queue.push(app + 1, notice(&format!("App {app}"), "").into(), now);
        }
        // Another one of the same app does not hide that it was urgent.
        queue.push(30, notice("Power", "still empty").into(), now);
        let all = all(&mut queue, now);
        assert_eq!(all.len(), MOST);
        assert_eq!(all[0], row("Power", "still empty", 2));
        assert_eq!(all[1].0, "App 16");
    }

    #[test]
    fn old_ones_are_dropped() {
        let now = Instant::now();
        let mut queue = Queue::default();
        queue.push(1, notice("Chat", "").into(), now);
        queue.push(2, notice("Mail", "").into(), now + PATIENCE / 2);
        assert_eq!(all(&mut queue, now + PATIENCE), [row("Mail", "", 1)]);
    }

    #[test]
    fn one_that_was_interrupted_comes_next() {
        let now = Instant::now();
        let mut queue = Queue::default();
        queue.push(1, notice("Chat", "a").into(), now);
        let shown = queue.next(now).unwrap();
        queue.push(2, notice("Mail", "b").into(), now);
        queue.put_back(shown.clone());
        assert_eq!(
            all(&mut queue, now),
            [row("Chat", "a", 1), row("Mail", "b", 1)]
        );
        queue.push(3, notice("Chat", "c").into(), now);
        queue.put_back(shown);
        queue.push(4, notice("Mail", "").into(), now);
        queue.forget(4);
        assert_eq!(all(&mut queue, now), [row("Chat", "c", 2)]);
    }
}
