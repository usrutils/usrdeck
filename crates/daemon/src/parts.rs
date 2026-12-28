// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Joins the renderer and the plugin host to the daemon.

use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};

use image::{Rgba, RgbaImage};
use serde_json::Value;
use usrdeck_core::draw::Drawing;
use usrdeck_core::ipc::PluginInfo;
use usrdeck_core::model::{DeckInfo, Look};
use usrdeck_core::provider::{Outbox, Provider};
use usrdeck_plugins::{Host, Own};
use usrdeck_render::Renderer;

use crate::daemon::{self, Painter};
use crate::tray::{Tray, View};

pub struct Pixels(Renderer);

impl Pixels {
    pub fn new() -> Self {
        Self(Renderer::new())
    }
}

impl Painter for Pixels {
    /// A picture file can be anything, and none of them may take the daemon down.
    fn paint(&mut self, drawing: &Drawing, width: u32, height: u32) -> RgbaImage {
        let renderer = &mut self.0;
        catch_unwind(AssertUnwindSafe(|| renderer.draw(drawing, width, height))).unwrap_or_else(
            |_| {
                self.0 = Renderer::new();
                RgbaImage::from_pixel(width, height, Rgba([0, 0, 0, 255]))
            },
        )
    }

    fn apply(&self, drawing: Drawing, look: &Look, width: u32, height: u32) -> Drawing {
        usrdeck_render::apply_look(drawing, look, width, height)
    }
}

/// The plugin host, by the name that the daemon knows.
pub struct Plugins(Host);

impl Plugins {
    pub fn start(outbox: Outbox, own: Vec<Own>, removed: BTreeSet<String>) -> Self {
        // The daemon tells it about the deck as soon as there is one.
        Self(Host::start(outbox, None, own, removed))
    }
}

impl daemon::Plugins for Plugins {
    fn list(&self) -> Vec<PluginInfo> {
        self.0.list()
    }

    fn take_providers(&mut self) -> Vec<Box<dyn Provider>> {
        self.0.take_providers()
    }

    fn open_settings_page(
        &mut self,
        item: &str,
        action: &str,
        settings: &Value,
    ) -> Result<(), String> {
        self.0.open_settings_page(item, action, settings)
    }

    fn set_deck(&mut self, deck: Option<DeckInfo>) {
        self.0.set_deck(deck);
    }

    fn reload(&mut self) {
        self.0.reload();
    }

    fn check_draft(&self, draft: &str) -> Result<(), String> {
        self.0.check_draft(draft).map(|_| ())
    }

    fn install(&mut self, draft: &str) -> Result<(), String> {
        self.0.install(draft)
    }

    fn remove(&mut self, id: &str) -> Result<(), String> {
        self.0.remove(id)
    }

    fn restore(&mut self, id: &str) -> Result<(), String> {
        self.0.restore(id)
    }

    fn look_at(&mut self, ids: BTreeSet<String>) {
        self.0.look_at(ids);
    }

    fn stop(&mut self) {
        self.0.stop();
    }
}

impl daemon::Tray for Tray {
    fn show(&self, view: Option<View>) {
        Self::show(self, view);
    }
}
