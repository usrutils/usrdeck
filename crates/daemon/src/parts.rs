// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Joins the renderer, the plugin host and the built-in actions to the daemon.

use std::panic::{AssertUnwindSafe, catch_unwind};

use image::{Rgba, RgbaImage};
use serde_json::Value;
use usrdeck_core::draw::Drawing;
use usrdeck_core::ipc::PluginInfo;
use usrdeck_core::model::{DeckInfo, Look};
use usrdeck_core::provider::{Outbox, Provider};
use usrdeck_render::Renderer;

use crate::daemon::{self, Painter};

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

pub fn builtin(_outbox: Outbox) -> Vec<Box<dyn Provider>> {
    Vec::new()
}

pub struct Plugins;

impl Plugins {
    pub fn start(_outbox: Outbox, _deck: Option<DeckInfo>) -> Self {
        Self
    }
}

impl daemon::Plugins for Plugins {
    fn list(&self) -> Vec<PluginInfo> {
        Vec::new()
    }

    fn take_providers(&mut self) -> Vec<Box<dyn Provider>> {
        Vec::new()
    }

    fn open_settings_page(&mut self, _: &str, _: &str, _: &Value) -> Result<(), String> {
        Err("there are no plugins".into())
    }

    fn reload(&mut self) {}

    fn stop(&mut self) {}
}
