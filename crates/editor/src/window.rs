// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Opens the window.

use gpui::{
    App, Bounds, TitlebarOptions, WindowBounds, WindowDecorations, WindowOptions, prelude::*, px,
    size,
};

use crate::editor::Editor;
use crate::instance::First;
use crate::link::Link;

fn options(cx: &App) -> WindowOptions {
    let bounds = Bounds::centered(None, size(px(1180.), px(820.)), cx);
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(760.), px(560.))),
        titlebar: Some(TitlebarOptions {
            title: Some("usrdeck".into()),
            appears_transparent: true,
            ..Default::default()
        }),
        window_decorations: Some(WindowDecorations::Client),
        app_id: Some("org.usrutils.usrdeck".into()),
        ..Default::default()
    }
}

pub fn open(first: Option<First>, cx: &mut App) {
    let link = Link::open(usrdeck_core::paths::socket());
    let window = cx.open_window(options(cx), |window, cx| {
        cx.new(|cx| Editor::new(link, crate::settings::file(), window, cx))
    });
    cx.spawn(async move |cx| {
        let window = match window.await {
            Ok(window) => window,
            Err(error) => {
                eprintln!("usrdeck: cannot open a window: {error:#}");
                return cx.update(|cx| cx.quit());
            }
        };
        let Some(first) = first else { return };
        let asks = first.opened();
        while let Ok(ask) = asks.recv().await {
            let raised = window.update(cx, |_, window, _| {
                if let Some(token) = &ask.token {
                    gpui_platform_linux::raise_with(token.clone());
                }
                window.activate_window();
            });
            if raised.is_err() {
                return;
            }
            ask.done();
        }
    })
    .detach();
}
