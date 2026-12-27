// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! `usrdeck-web` shows HTML with WebKitGTK: widgets for the deck, plugins that are a page, and
//! settings pages. The plugin host starts it when something needs a browser engine, tells it what
//! to do in the first line of its standard input, and closes the input when it can go.

mod fetch;
mod files;
mod frame;
mod offscreen;
mod page;
mod storage;
mod view;
mod widget;

use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;
use std::thread;

use async_channel::Receiver;
use serde::Deserialize;
use serde_json::{Map, Value};
use webkit6::{glib, gtk};

/// The texts of an item that does not have its own.
#[derive(Deserialize)]
struct CustomStart {
    html: String,
    css: String,
    js: String,
    /// The code of a condition that nobody changed yet.
    condition: String,
}

/// Seconds between two looks for pages that nobody needs.
const CLEAN: u32 = 30;

#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "kebab-case")]
enum Start {
    Widget(WidgetStart),
    /// The widget "Custom", with code in the settings of its items.
    Custom(CustomStart),
    Plugin(PageStart),
    Settings(PageStart),
}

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

/// Prints one message for the plugin host.
fn say(message: &Value) {
    let mut out = std::io::stdout().lock();
    let is_sent = writeln!(out, "{message}").and_then(|()| out.flush());
    if is_sent.is_err() {
        // Nobody listens any more.
        std::process::exit(0);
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
    glib::set_prgname(Some("usrdeck-web"));
    if gtk::init().is_err() {
        eprintln!("There is no desktop session to show HTML in");
        return ExitCode::FAILURE;
    }

    let (sender, lines) = async_channel::unbounded();
    thread::spawn(move || {
        for line in input.lines() {
            let Ok(line) = line else { break };
            if sender.send_blocking(line).is_err() {
                break;
            }
        }
    });
    let storage = usrdeck_core::paths::state().join("web");
    let main_loop = glib::MainLoop::new(None, false);
    let ending = main_loop.clone();
    match start {
        Start::Widget(start) => {
            let widgets = widget::Widgets::folder(start, storage);
            run_widgets(widgets, lines, ending);
        }
        Start::Custom(start) => {
            run_widgets(widget::Widgets::code(start, storage), lines, ending);
        }
        Start::Plugin(start) => {
            let page = page::Plugin::open(&start);
            glib::spawn_future_local(async move {
                while lines.recv().await.is_ok() {}
                drop(page);
                ending.quit();
            });
        }
        Start::Settings(start) => {
            let window = page::open_settings(&start, &main_loop);
            glib::spawn_future_local(async move {
                // The only thing to say is that the window should come to the front.
                while lines.recv().await.is_ok() {
                    gtk::prelude::GtkWindowExt::present(&window);
                }
                ending.quit();
            });
        }
    }
    main_loop.run();
    ExitCode::SUCCESS
}

fn run_widgets(widgets: widget::Widgets, lines: Receiver<String>, ending: glib::MainLoop) {
    let widgets = Rc::new(RefCell::new(widgets));
    let weak = Rc::downgrade(&widgets);
    glib::timeout_add_seconds_local(CLEAN, move || {
        let Some(widgets) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        widgets.borrow_mut().close_old();
        glib::ControlFlow::Continue
    });
    glib::spawn_future_local(async move {
        while let Ok(line) = lines.recv().await {
            match serde_json::from_str(&line) {
                Ok(message) => widgets.borrow_mut().tell(message),
                Err(error) => eprintln!("not a message: {error}"),
            }
        }
        ending.quit();
    });
}
