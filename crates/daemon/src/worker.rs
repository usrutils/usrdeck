// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Runs each provider on a thread of its own, so one that hangs or panics stops only itself.

use std::collections::BTreeSet;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::thread;
use std::time::Instant;

use usrdeck_core::action::ActionInfo;
use usrdeck_core::block::ConditionInfo;
use usrdeck_core::provider::{Provider, ToProvider};

/// What may wait for a provider. A quick turn of a dial is about 30 messages.
const QUEUE: usize = 256;
/// The provider of the widget Custom. It has to wait for its actions however it was started.
const PAGES: &str = "web";

pub struct Worker {
    pub name: String,
    /// None: it has not said yet.
    pub actions: Option<Vec<ActionInfo>>,
    pub is_plugin: bool,
    /// None: it has not said yet, or has none.
    pub conditions: Option<Vec<ConditionInfo>>,
    /// The ids of the tests that it watches.
    pub watched: BTreeSet<String>,
    /// The number of the deck whose input it got last.
    pub desk: usize,
    messages: SyncSender<ToProvider>,
    /// How many of them wait.
    waiting: Arc<AtomicUsize>,
    ended: Receiver<()>,
    is_stuck: bool,
}

impl Worker {
    /// `crashed` gets the name when the provider panics.
    pub fn start(
        mut provider: Box<dyn Provider>,
        is_plugin: bool,
        crashed: impl FnOnce(String) + Send + 'static,
    ) -> io::Result<Self> {
        let name = provider.name().to_owned();
        let (messages, inbox) = sync_channel::<ToProvider>(QUEUE);
        let (end, ended) = sync_channel(1);
        let own_name = name.clone();
        let waiting = Arc::new(AtomicUsize::new(0));
        let taken = waiting.clone();
        thread::Builder::new().name(name.clone()).spawn(move || {
            let work = catch_unwind(AssertUnwindSafe(|| {
                for message in &inbox {
                    taken.fetch_sub(1, Ordering::Relaxed);
                    provider.handle(message);
                }
            }));
            let _ = catch_unwind(AssertUnwindSafe(|| provider.stop()));
            let _ = end.send(());
            if work.is_err() {
                crashed(own_name);
            }
        })?;
        Ok(Self {
            name,
            actions: None,
            is_plugin,
            conditions: None,
            watched: BTreeSet::new(),
            desk: 0,
            messages,
            waiting,
            ended,
            is_stuck: false,
        })
    }

    pub fn send(&mut self, message: ToProvider) {
        // Before it, because the thread may count down at once.
        self.waiting.fetch_add(1, Ordering::Relaxed);
        let result = self.messages.try_send(message);
        if result.is_err() {
            self.waiting.fetch_sub(1, Ordering::Relaxed);
        }
        match result {
            Ok(()) => self.is_stuck = false,
            Err(TrySendError::Full(_)) => {
                if !std::mem::replace(&mut self.is_stuck, true) {
                    eprintln!("usrdeckd: {} does not respond", self.name);
                }
            }
            // The daemon hears about the crash in a moment.
            Err(TrySendError::Disconnected(_)) => {}
        }
    }

    /// Only the list of its actions says whether an item has code that nobody has allowed yet.
    pub fn is_ready(&self) -> bool {
        self.actions.is_some() || !self.is_plugin && self.name != PAGES
    }

    /// For messages that may get lost: they leave half of the room to the others.
    pub fn has_room(&self) -> bool {
        self.waiting.load(Ordering::Relaxed) < QUEUE / 2
    }

    /// Whether items with this action can be shown.
    pub fn offers(&self, action: &str) -> bool {
        self.actions
            .as_ref()
            .is_none_or(|actions| actions.iter().any(|info| info.id == action))
    }

    /// Lets it finish its work until then. False: it is still busy.
    pub fn stop(self, until: Instant) -> bool {
        drop(self.messages);
        let left = until.saturating_duration_since(Instant::now());
        self.ended.recv_timeout(left) != Err(RecvTimeoutError::Timeout)
    }
}
