// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The equalizer as a widget, over several keys, or behind the whole strip.

use std::time::Instant;

use serde_json::Value;
use usrdeck_core::action::ActionInfo;

use super::{Action, Now};
use crate::equalizer::{self, FRAME, Paint};
use crate::fields;
use crate::known::Known;
use crate::listen::{Ear, Source};
use crate::pen::{Pen, area};
use crate::player::{self, Song, Watch};
use crate::spectrum::BANDS;
use crate::worker::{switch, text};

pub fn info(apps: &Known) -> ActionInfo {
    let options = apps.options(&[("", "Everything on the default output")]);
    let color = fields::color("progress_color", "Color", "");
    let color = fields::note(color, "Empty for the accent color");
    // A new one does not begin with the colors of the cover, because it would load covers that
    // nobody asked for. The widgets of a player have them already.
    let mut colors: Vec<_> = equalizer::color_fields(("one", "One color"), false).collect();
    colors.push(fields::only(color, "eq_color", "one"));
    let mut settings = vec![
        fields::note(
            fields::choice("app", "Listen to", &options),
            "Apps are in the list once they have played something",
        ),
        fields::note(
            fields::switch("cover", "Cover of the song", false),
            "Dim behind the bars, from the player you listen to",
        ),
    ];
    settings.splice(1..1, colors);
    settings.extend(equalizer::fields());
    settings.push(player::drift());
    let mut info = fields::action(
        "builtin/equalizer",
        "Visualizer",
        "Sound",
        "waveform",
        fields::PICTURES,
        "Moving bars of what plays. It never listens to a microphone and saves nothing.",
        settings,
    );
    info.width = 400;
    info.ignores_press = true;
    info.spans_keys = true;
    info.help = Some("https://deck.usrutils.org/guide/visualizer/".into());
    info
}

pub struct Equalizer {
    source: Source,
    paint: Paint,
    ear: Option<Ear>,
    has_cover: bool,
    drift: bool,
    watch: Option<Watch>,
    song: Song,
}

impl Equalizer {
    pub fn new() -> Self {
        Self {
            source: Source::Output,
            paint: Paint::new(&Value::Null),
            ear: None,
            has_cover: false,
            drift: true,
            watch: None,
            song: Song::default(),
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
        self.has_cover = switch(settings, "cover", false);
        self.drift = switch(settings, "dj", true);
    }

    fn listens_to(&self) -> Option<Source> {
        Some(self.source.clone())
    }

    fn listen(&mut self, ear: Option<Ear>) {
        self.ear = ear;
    }

    fn wants_cover(&self) -> Option<Source> {
        let is_wanted = self.has_cover || self.paint.wants_cover();
        is_wanted.then(|| self.source.clone())
    }

    fn watch(&mut self, watch: Option<Watch>) {
        self.watch = watch;
        self.song = Song::default();
    }

    fn draw(&mut self, pen: &mut Pen, _now: Now) {
        let now = Instant::now();
        if let Some(watch) = &self.watch {
            watch.update(&mut self.song, self.drift, now);
            if self.has_cover {
                player::cover_behind(pen, &self.song, now);
            }
            if let Some(until) = self.song.waits(now) {
                pen.wake(until - now);
            }
        }
        let bands = self.ear.as_ref().and_then(|ear| ear.bands(now));
        if bands.is_some() {
            pen.wake(FRAME);
        }
        let at = area(0.0, 0.0, pen.width, pen.height);
        // A row of keys is as wide as the strip, but nothing else is on it.
        let behind = !pen.is_on_keys && equalizer::is_behind(pen.width, pen.height);
        let bands = bands.unwrap_or([0.0; BANDS]);
        let tones = &self.song.tones;
        self.paint.draw_with(pen, at, &bands, tones, behind, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use usrdeck_core::action::Place;
    use usrdeck_core::draw::Shape;

    /// The strip of the + XL and a row of its keys are about as wide.
    #[test]
    fn a_row_of_keys_is_not_a_background() {
        let color = |place| {
            let mut pen = Pen::at(place, 1176, 112);
            Equalizer::new().draw(&mut pen, Now::get());
            let shapes = pen.finish().shapes;
            assert_eq!(shapes.len(), BANDS);
            match &shapes[0] {
                Shape::Box { color, .. } => color.clone(),
                other => panic!("{other:?}"),
            }
        };
        assert_ne!(color(Place::Key), color(Place::Strip));
    }

    #[test]
    fn the_cover_is_wanted_only_when_it_is_switched_on() {
        let mut equalizer = Equalizer::new();
        equalizer.settings(&json!({"app": "Spotify"}));
        assert_eq!(equalizer.wants_cover(), None);
        equalizer.settings(&json!({"app": "Spotify", "cover": true}));
        let spotify = Source::App("Spotify".into());
        assert_eq!(equalizer.wants_cover(), Some(spotify));
        equalizer.settings(&json!({"cover": true}));
        assert_eq!(equalizer.wants_cover(), Some(Source::Output));
    }
}
