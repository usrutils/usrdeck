// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The editor. It talks to `usrdeckd`, which has the deck and the profiles.

mod autostart;
mod color_picker;
mod document;
mod editor;
mod frame;
mod icon;
mod icon_picker;
mod input;
mod keys;
mod link;
mod menu;
mod motion;
mod pack;
mod quick;
mod settings;
mod spot;
mod strip;
mod theme;
mod widgets;
mod window;

use std::time::Duration;

use gpui::App;

const HELP: &str = "usrdeck, the editor for stream controllers

Usage: usrdeck [--help | --version]";

/// The last changes have to reach the daemon before the program ends.
const LAST_WORDS: Duration = Duration::from_millis(150);

fn main() {
    usrdeck_core::crash::catch("usrdeck", env!("CARGO_PKG_VERSION"));
    match std::env::args().nth(1).as_deref() {
        None => {}
        Some("--help" | "-h") => return println!("{HELP}"),
        Some("--version" | "-V") => {
            return println!(
                "usrdeck {}",
                usrdeck_core::version::version(env!("CARGO_PKG_VERSION"))
            );
        }
        Some(other) => {
            eprintln!("usrdeck: unknown option {other}. Try usrdeck --help");
            std::process::exit(2);
        }
    }
    gpui_platform::application().run(|cx: &mut App| {
        if let Err(error) = theme::load_fonts(cx) {
            eprintln!("usrdeck: cannot load the fonts: {error:#}");
        }
        keys::bind(cx);
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        cx.on_window_closed(|cx, _| {
            cx.spawn(async move |cx| {
                cx.background_executor().timer(LAST_WORDS).await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        })
        .detach();
        window::open(cx);
        cx.activate(true);
    });
}
