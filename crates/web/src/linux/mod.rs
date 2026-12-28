// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! With WebKitGTK.

mod fetch;
mod files;
mod frame;
mod offscreen;
mod page;
mod storage;
mod view;
mod widget;

use std::cell::RefCell;
use std::io::{BufRead, Write};
use std::process::ExitCode;
use std::rc::Rc;
use std::thread;

use async_channel::Receiver;
use serde_json::Value;
use webkit6::{glib, gtk};

use crate::Start;

/// Seconds between two looks for pages that nobody needs.
const CLEAN: u32 = 30;

/// `input` has the lines after the first one.
pub fn run(start: Start, input: impl BufRead + Send + 'static) -> ExitCode {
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

/// Prints one message for the plugin host.
fn say(message: &Value) {
    let mut out = std::io::stdout().lock();
    let is_sent = writeln!(out, "{message}").and_then(|()| out.flush());
    if is_sent.is_err() {
        // Nobody listens any more.
        std::process::exit(0);
    }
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
