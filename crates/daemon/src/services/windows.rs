// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use serde_json::Value;

use crate::shell;

/// A notification comes from the icon in the tray here. Without one, it gets one for a moment.
pub fn notify(title: &str, text: &str) -> Result<Value, String> {
    if shell::notify(title, text) {
        Ok(Value::Null)
    } else {
        Err("cannot show a notification".into())
    }
}
