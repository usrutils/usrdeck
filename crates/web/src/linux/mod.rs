// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! With WebKitGTK.

mod fetch;
mod frame;
mod offscreen;
mod page;
mod view;

use std::cell::RefCell;
use std::io::BufRead;
use std::process::ExitCode;
use std::rc::Rc;
use std::thread;
use std::time::Duration;

use async_channel::Receiver;
use serde_json::{Map, Value};
use webkit6::{glib, gtk};

pub use self::offscreen::Offscreen;
pub use self::view::{Room, Shared, View};
use crate::Start;
use crate::widget::Widgets;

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
            let widgets = Widgets::folder(start, storage);
            run_widgets(widgets, lines, ending);
        }
        Start::Custom(start) => {
            run_widgets(Widgets::code(start, storage), lines, ending);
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

/// Ends at once. The pages end by themselves.
pub fn leave(code: i32) -> ! {
    std::process::exit(code);
}

/// Calls it again and again until it returns false.
pub fn every(pause: Duration, mut run: impl FnMut() -> bool + 'static) {
    glib::timeout_add_local(pause, move || match run() {
        true => glib::ControlFlow::Continue,
        false => glib::ControlFlow::Break,
    });
}

/// `usrdeck.fetch`: `then` gets the answer to one request of a page.
pub fn answer(
    message: Map<String, Value>,
    servers: Vec<String>,
    then: impl FnOnce(Result<Value, String>) + 'static,
) {
    glib::spawn_future_local(async move { then(fetch::answer(message, servers).await) });
}

fn run_widgets(widgets: Widgets, lines: Receiver<String>, ending: glib::MainLoop) {
    // The size of a widget is in pixels of the deck, whatever the desktop uses.
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_xft_dpi(96 * 1024);
    }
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
