// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::collections::HashMap;

use zbus::zvariant::Variant;

use crate::worker::{Out, spawn};

/// Through the notification service of the desktop, which also plays the sound.
pub fn show(title: &str, body: &str, out: &Out) {
    let (title, body, out) = (title.to_string(), body.to_string(), out.clone());
    spawn("notification", move || {
        let sent = zbus::block_on(async {
            let bus = zbus::Connection::session().await?;
            let hints = HashMap::from([("sound-name", Variant::from("alarm-clock-elapsed"))]);
            let no_actions: [&str; 0] = [];
            bus.call_method(
                Some("org.freedesktop.Notifications"),
                "/org/freedesktop/Notifications",
                Some("org.freedesktop.Notifications"),
                "Notify",
                &(
                    "usrdeck",
                    0u32,
                    "alarm-symbolic",
                    title,
                    body,
                    no_actions,
                    hints,
                    -1i32,
                ),
            )
            .await
        });
        if let Err(error) = sent {
            out.log(format!("The notification was not shown: {error}"));
        }
    });
}
