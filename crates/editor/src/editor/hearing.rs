// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Plays the sounds of a list quietly while the mouse or the arrow keys rest on them.

use serde_json::{Value, json};

use super::*;

/// So that moving across the list is silent.
const RESTS: Duration = Duration::from_millis(250);
/// Of the volume that the sound has later.
const QUIET: f64 = 0.3;

/// The open list of sounds.
pub(super) struct Hearing {
    sounds: Vec<Value>,
    /// What the play button would send, with a volume.
    settings: Value,
    row: Option<usize>,
    /// Until the marked sound starts.
    waits: Option<Task<()>>,
    plays: bool,
}

impl Editor {
    /// `settings` have the volume that counts. The menu with these sounds was just opened.
    pub(super) fn hear_rows(
        &mut self,
        sounds: Vec<Value>,
        mut settings: Value,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = &self.menu else { return };
        let full = settings["sound_volume"].as_f64().unwrap_or(80.);
        settings["sound_volume"] = json!(full * QUIET);
        self.popup.push(cx.observe(menu, |this, menu, cx| {
            let row = menu.read(cx).marked();
            this.mark_sound(row, cx);
        }));
        self.hearing = Some(Hearing {
            sounds,
            settings,
            row: None,
            waits: None,
            plays: false,
        });
    }

    fn mark_sound(&mut self, row: Option<usize>, cx: &mut Context<Self>) {
        let Some(hearing) = &mut self.hearing else {
            return;
        };
        if hearing.row == row {
            return;
        }
        hearing.row = row;
        hearing.waits = None;
        self.end_sound();
        let Some(hearing) = &mut self.hearing else {
            return;
        };
        let sound = row.and_then(|row| hearing.sounds.get(row)?.as_str());
        if let Some(sound) = sound.filter(|sound| !sound.is_empty()) {
            hearing.settings["sound"] = json!(sound);
            hearing.waits = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(RESTS).await;
                this.update(cx, |this, cx| this.play_marked(cx)).ok();
            }));
        }
    }

    fn play_marked(&mut self, cx: &mut Context<Self>) {
        if self.connection != Connection::Online {
            return;
        }
        let Some(hearing) = &mut self.hearing else {
            return;
        };
        hearing.plays = true;
        let settings = hearing.settings.clone();
        // The daemon ends what the play button started.
        self.trying = None;
        self.sounds += 1;
        self.link.send_quietly(Call::TrySound { settings });
        cx.notify();
    }

    fn end_sound(&mut self) {
        let plays = self.hearing.as_mut();
        if plays.is_some_and(|hearing| std::mem::take(&mut hearing.plays)) {
            self.sounds += 1;
            let settings = json!({});
            self.link.send_quietly(Call::TrySound { settings });
        }
    }

    /// The list is gone.
    pub(super) fn end_hearing(&mut self) {
        self.end_sound();
        self.hearing = None;
    }
}
