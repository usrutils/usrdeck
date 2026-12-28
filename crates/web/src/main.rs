// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! `usrdeck-web` shows HTML: widgets for the deck, plugins that are a page, and settings pages. On
//! Windows there are only settings pages, because WebView2 draws nothing without a window.
//!
//! The plugin host starts it when something needs a browser engine, tells it what to do in the
//! first line of its standard input, and closes the input when it can go.

// Its messages go to usrdeckd, so it needs no console.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::ExitCode;

#[cfg(target_os = "linux")]
use linux as system;
use serde::Deserialize;
#[cfg(target_os = "linux")]
use serde_json::{Map, Value};
#[cfg(windows)]
use windows as system;

const CONNECT: &str = "connectElgatoStreamDeckSocket";

/// The texts of an item that does not have its own.
#[cfg(target_os = "linux")]
#[derive(Deserialize)]
struct CustomStart {
    html: String,
    css: String,
    js: String,
    /// The code of a condition that nobody changed yet.
    condition: String,
}

#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "kebab-case")]
enum Start {
    #[cfg(target_os = "linux")]
    Widget(WidgetStart),
    /// The widget "Custom", with code in the settings of its items.
    #[cfg(target_os = "linux")]
    Custom(CustomStart),
    #[cfg(target_os = "linux")]
    Plugin(PageStart),
    Settings(PageStart),
}

#[cfg(target_os = "linux")]
#[derive(Deserialize)]
struct WidgetStart {
    folder: PathBuf,
    frames_per_second: u32,
    /// Settings that nobody changed yet.
    defaults: Map<String, Value>,
}

#[derive(Deserialize)]
struct PageStart {
    folder: PathBuf,
    page: PathBuf,
    /// Arguments for the function in the page that connects it to the plugin host.
    connect: Vec<String>,
    #[serde(default)]
    title: String,
    size: Option<(i32, i32)>,
}

impl PageStart {
    /// Connects the page. It has to run once, when the scripts of the page are there.
    fn script(&self) -> String {
        let arguments = serde_json::to_string(&self.connect).unwrap_or_default();
        format!(
            "if (typeof {CONNECT} === 'function') {CONNECT}(...{arguments}); \
             else if (typeof connectSocket === 'function') connectSocket(...{arguments}); \
             else throw new Error('The page has no function {CONNECT}');"
        )
    }
}

fn main() -> ExitCode {
    usrdeck_core::crash::catch("usrdeck-web", env!("CARGO_PKG_VERSION"));
    if std::env::args().nth(1).as_deref() == Some("--version") {
        let version = usrdeck_core::version::version(env!("CARGO_PKG_VERSION"));
        println!("usrdeck-web {version}");
        return ExitCode::SUCCESS;
    }
    let mut input = BufReader::new(std::io::stdin());
    let mut line = String::new();
    let start = match input.read_line(&mut line) {
        Ok(_) => serde_json::from_str::<Start>(&line),
        Err(error) => Err(serde_json::Error::io(error)),
    };
    let start = match start {
        Ok(start) => start,
        Err(error) => {
            eprintln!("usrdeck-web is started by usrdeckd, it is of no use alone ({error})");
            return ExitCode::from(2);
        }
    };
    system::run(start, input)
}
