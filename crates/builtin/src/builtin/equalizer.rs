// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The equalizer as a widget, or behind the whole strip.

use std::time::Instant;

use serde_json::Value;
use usrdeck_core::action::ActionInfo;

use super::{Action, Now};
use crate::equalizer::{self, FRAME, Paint};
use crate::fields;
use crate::known::Known;
use crate::listen::{Ear, Source};
use crate::pen::{ACCENT, Pen, area};
use crate::spectrum::BANDS;
use crate::worker::text;

pub fn info(apps: &Known) -> ActionInfo {
    let options = apps.options(&[("", "Everything on the default output")]);
    let color = fields::color("progress_color", "Color", "");
    let mut settings = vec![
        fields::note(
            fields::choice("app", "Listen to", &options),
            "Apps are in the list once they have played something",
        ),
        fields::note(color, "Empty for the accent color"),
    ];
    settings.extend(equalizer::fields());
    let mut info = fields::action(
        "builtin/equalizer",
        "Equalizer",
        "Sound",
        "waveform",
        fields::PICTURES,
        "Moving bars of what plays. It never listens to a microphone and saves nothing.",
        settings,
    );
    info.width = 400;
    info.help = Some("https://deck.usrutils.org/guide/equalizer/".into());
    info
}

pub struct Equalizer {
    source: Source,
    paint: Paint,
    ear: Option<Ear>,
}

impl Equalizer {
    pub fn new() -> Self {
        Self {
            source: Source::Output,
            paint: Paint::new(&Value::Null),
            ear: None,
        }
    }
}

impl Action for Equalizer {
    fn settings(&mut self, settings: &Value) {
        self.source = match text(settings, "app", "") {
            "" => Source::Output,
            app => Source::App(app.into()),
        };
        self.paint = Paint::new(settings);
    }

    fn listens_to(&self) -> Option<Source> {
        Some(self.source.clone())
    }

    fn listen(&mut self, ear: Option<Ear>) {
        self.ear = ear;
    }

    fn draw(&mut self, pen: &mut Pen, _now: Now) {
        let bands = self.ear.as_ref().and_then(|ear| ear.bands(Instant::now()));
        if bands.is_some() {
            pen.wake(FRAME);
        }
        let color = pen.dress.tone(ACCENT);
        let at = area(0.0, 0.0, pen.width, pen.height);
        let behind = equalizer::is_behind(pen.width, pen.height);
        let bands = bands.unwrap_or([0.0; BANDS]);
        self.paint.draw(pen, at, &bands, &color, behind);
    }
}
