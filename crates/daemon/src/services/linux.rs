// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::collections::HashMap;

use serde_json::Value;
use zbus::{Connection, Variant};

pub fn notify(title: &str, text: &str) -> Result<Value, String> {
    let show = async {
        let connection = Connection::session().await?;
        let hints: HashMap<&str, Variant<'_>> = HashMap::new();
        let actions: [&str; 0] = [];
        let text = escape(text);
        let content = (
            "usrdeck", 0u32, "usrdeck", title, text, actions, hints, -1i32,
        );
        let name = "org.freedesktop.Notifications";
        let path = "/org/freedesktop/Notifications";
        let method = connection.call_method(Some(name), path, Some(name), "Notify", &content);
        method.await?;
        zbus::Result::Ok(())
    };
    futures_lite::future::block_on(show)
        .map_err(|error| format!("cannot show a notification: {error}"))?;
    Ok(Value::Null)
}

/// The text of a notification can have links and pictures. Pages do not get that.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notifications_have_no_markup() {
        assert_eq!(escape("a <b>&"), "a &lt;b&gt;&amp;");
    }
}
