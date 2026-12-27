// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Runs each provider on a thread of its own, so one that hangs or panics stops only itself.

use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::thread;
use std::time::Instant;

use usrdeck_core::action::ActionInfo;
use usrdeck_core::provider::{Provider, ToProvider};

/// What may wait for a provider. A quick turn of a dial is about 30 messages.
const QUEUE: usize = 256;

pub struct Worker {
    pub name: String,
    /// None: it has not said yet.
    pub actions: Option<Vec<ActionInfo>>,
    pub is_plugin: bool,
    /// The number of the deck whose input it got last.
    pub desk: usize,
    messages: SyncSender<ToProvider>,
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
        thread::Builder::new().name(name.clone()).spawn(move || {
            let work = catch_unwind(AssertUnwindSafe(|| {
                inbox.iter().for_each(|message| provider.handle(message));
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
            desk: 0,
            messages,
            ended,
            is_stuck: false,
        })
    }

    pub fn send(&mut self, message: ToProvider) {
        match self.messages.try_send(message) {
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
