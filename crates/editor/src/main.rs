// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The editor. It talks to `usrdeckd`, which has the deck and the profiles.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod code;
mod color_picker;
mod document;
mod editor;
mod finder;
mod folders;
mod frame;
mod icon;
mod icon_picker;
mod input;
mod instance;
mod keymap;
mod keymap_page;
mod keys;
mod link;
mod menu;
mod motion;
mod pack;
mod programs;
mod quick;
mod settings;
mod shown;
mod spot;
mod strip;
mod system;
mod theme;
mod toggle;
mod whole;
mod widgets;
mod window;

use std::time::Duration;

use gpui::App;

const HELP: &str = "\
Opens the window of usrdeck, to set up stream controllers.

Usage: usrdeck [OPTIONS]

Options:
  -h, --help     Show this help
  -V, --version  Show the version

To control usrdeck from a terminal or a script, use usrdeckctl:
  usrdeckctl --help      Show all commands
  usrdeckctl status      Show the deck and the open profile
  usrdeckctl page next   Go to the next page";

/// The last changes have to reach the daemon before the program ends.
const LAST_WORDS: Duration = Duration::from_millis(150);

fn main() {
    usrdeck_core::crash::catch("usrdeck", env!("CARGO_PKG_VERSION"));
    let first = std::env::args().nth(1);
    if first.is_some() {
        system::show_text_in_terminal();
    }
    match first.as_deref() {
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
            eprintln!("Commands are for usrdeckctl. Try usrdeckctl --help");
            std::process::exit(2);
        }
    }
    let first = match instance::start() {
        instance::Start::First(first) => first,
        instance::Start::HandedOver => return,
    };
    gpui_platform::application().run(move |cx: &mut App| {
        if let Err(error) = theme::load_fonts(cx) {
            eprintln!("usrdeck: cannot load the fonts: {error:#}");
        }
        keymap::apply(&keymap::Keymap::new(), cx);
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        cx.on_window_closed(|cx, _| {
            // The windows for code go with the main one.
            let mut windows = cx.windows().into_iter();
            if windows.any(|window| window.downcast::<editor::Editor>().is_some()) {
                return;
            }
            cx.spawn(async move |cx| {
                cx.background_executor().timer(LAST_WORDS).await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        })
        .detach();
        window::open(first, cx);
        cx.activate(true);
    });
}
