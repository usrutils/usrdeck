// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Pages of plugins in the format of Elgato: settings pages in a window, and plugins that are
//! a page themselves. They connect to the plugin host over its WebSocket.

use webkit6::prelude::*;
use webkit6::{
    HardwareAccelerationPolicy, LoadEvent, NavigationPolicyDecision, NetworkSession,
    PolicyDecisionType, Settings, WebView, gio, glib, gtk,
};

use crate::PageStart;
use crate::offscreen::Offscreen;

const CONNECT: &str = "connectElgatoStreamDeckSocket";

/// A plugin without a window.
pub struct Plugin {
    _page: Offscreen,
}

impl Plugin {
    pub fn open(start: &PageStart) -> Self {
        let view = view(start);
        view.connect_web_process_terminated(|_, _| {
            eprintln!("the page crashed");
            std::process::exit(1);
        });
        let page = Offscreen::new(view, 640, 480);
        load(&page.view, start);
        Self { _page: page }
    }
}

/// The page is a file of a plugin that runs programs anyway, so it may read its other files.
fn view(start: &PageStart) -> WebView {
    let settings = Settings::new();
    settings.set_allow_file_access_from_file_urls(true);
    settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
    let builder = WebView::builder().settings(&settings);
    // Not on the disk: the plugin has its settings from usrdeck.
    let view = builder
        .network_session(&NetworkSession::new_ephemeral())
        .build();
    let folder = glib::filename_to_uri(&start.folder, None).unwrap_or_default();
    view.connect_decide_policy(move |_, decision, kind| decide(decision, kind, &folder));
    view
}

/// Files of the plugin open here, everything on the internet in the usual browser.
fn decide(decision: &webkit6::PolicyDecision, kind: PolicyDecisionType, folder: &str) -> bool {
    if kind == PolicyDecisionType::Response {
        return false;
    }
    let action = decision
        .downcast_ref::<NavigationPolicyDecision>()
        .and_then(|decision| decision.navigation_action());
    let Some(action) = action else {
        return false;
    };
    let address = action.request().and_then(|request| request.uri());
    let address = address.unwrap_or_default();
    if address.starts_with(folder) || address.starts_with("about:") {
        return false;
    }
    let is_web = address.starts_with("https://") || address.starts_with("http://");
    if is_web && action.is_user_gesture() {
        let done = |result: Result<(), glib::Error>| {
            if let Err(error) = result {
                eprintln!("{error}");
            }
        };
        gtk::UriLauncher::new(&address).launch(gtk::Window::NONE, gio::Cancellable::NONE, done);
    }
    // Pages in a frame, such as a video, are part of the page.
    if is_web && kind == PolicyDecisionType::NavigationAction && !action.is_user_gesture() {
        return false;
    }
    decision.ignore();
    true
}

/// Loads the page and connects it once, when its scripts are there.
fn load(view: &WebView, start: &PageStart) {
    let arguments = serde_json::to_string(&start.connect).unwrap_or_default();
    let script = format!(
        "if (typeof {CONNECT} === 'function') {CONNECT}(...{arguments}); \
         else if (typeof connectSocket === 'function') connectSocket(...{arguments}); \
         else throw new Error('The page has no function {CONNECT}');"
    );
    let is_done = std::cell::Cell::new(false);
    view.connect_load_changed(move |view, event| {
        if event != LoadEvent::Finished || is_done.replace(true) {
            return;
        }
        view.evaluate_javascript(&script, None, None, gio::Cancellable::NONE, |result| {
            if let Err(error) = result {
                eprintln!("{error}");
            }
        });
    });
    match glib::filename_to_uri(&start.page, None) {
        Ok(address) => view.load_uri(&address),
        Err(error) => eprintln!("{error}"),
    }
}

pub fn open_settings(start: &PageStart, main_loop: &glib::MainLoop) -> gtk::Window {
    let view = view(start);
    let size = start.size.unwrap_or((500, 650));
    let window = window_with(&view, &start.title, size);
    let title = start.title.clone();
    // `window.open()`. The new page can talk to the one that opened it.
    view.connect_create(move |opener, _| {
        let view = WebView::builder().related_view(opener).build();
        if let Some(settings) = WebViewExt::settings(opener) {
            view.set_settings(&settings);
        }
        let window = window_with(&view, &title, size);
        view.connect_ready_to_show(move |_| window.present());
        view.connect_close(close_window);
        Some(view.upcast())
    });
    view.connect_close(close_window);
    let main_loop = main_loop.clone();
    window.connect_close_request(move |_| {
        main_loop.quit();
        glib::Propagation::Proceed
    });
    load(&view, start);
    window.present();
    window
}

fn window_with(view: &WebView, title: &str, (width, height): (i32, i32)) -> gtk::Window {
    gtk::Window::builder()
        .title(title)
        .default_width(width)
        .default_height(height)
        .child(view)
        .build()
}

fn close_window(view: &WebView) {
    if let Some(window) = view.root().and_downcast::<gtk::Window>() {
        window.close();
    }
}
