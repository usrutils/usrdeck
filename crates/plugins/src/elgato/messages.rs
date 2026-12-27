// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The JSON that plugins and settings pages get.

use serde_json::{Value, json};
use usrdeck_core::model::DeckInfo;

/// The number of this kind of deck in the documentation: 7 has keys, dials and a touch strip.
const WITH_DIALS: u32 = 7;
const PLAIN: u32 = 0;
const XL: u32 = 2;
const MINI: u32 = 1;
/// The version whose messages usrdeck knows. Newer ones have resources for actions.
const VERSION: &str = "6.9.0";
const LANGUAGES: [&str; 6] = ["de", "en", "es", "fr", "ja", "ko"];

pub fn device_id(deck: Option<&DeckInfo>) -> &str {
    deck.map_or("usrdeck", |deck| deck.id.as_str())
}

pub fn device(deck: &DeckInfo) -> Value {
    let kind = match (deck.dials, deck.columns * deck.rows) {
        (1.., _) => WITH_DIALS,
        (0, 6) => MINI,
        (0, 32) => XL,
        _ => PLAIN,
    };
    json!({
        "name": deck.name,
        "size": {"columns": deck.columns, "rows": deck.rows},
        "type": kind,
    })
}

fn language() -> &'static str {
    let variables = ["LC_ALL", "LC_MESSAGES", "LANG"];
    let set = variables
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
        .unwrap_or_default();
    match set.as_str() {
        set if set.starts_with("zh_TW") => "zh_TW",
        set if set.starts_with("zh") => "zh_CN",
        set => LANGUAGES
            .into_iter()
            .find(|language| set.starts_with(language))
            .unwrap_or("en"),
    }
}

/// The argument `-info`.
pub fn info(plugin: &str, version: &str, deck: Option<&DeckInfo>, is_windows: bool) -> Value {
    let devices: Vec<Value> = deck
        .map(|deck| {
            let mut device = device(deck);
            device["id"] = deck.id.as_str().into();
            device
        })
        .into_iter()
        .collect();
    json!({
        "application": {
            "font": "sans-serif",
            "language": language(),
            "platform": if is_windows { "windows" } else { "linux" },
            "platformVersion": if is_windows { "10.0.0" } else { "0.0.0" },
            "version": VERSION,
        },
        "colors": {
            "buttonMouseOverBackgroundColor": "#464646FF",
            "buttonPressedBackgroundColor": "#303030FF",
            "buttonPressedBorderColor": "#646464FF",
            "buttonPressedTextColor": "#969696FF",
            "highlightColor": "#0078FFFF",
        },
        "devicePixelRatio": 1,
        "devices": devices,
        "plugin": {"uuid": plugin, "version": version},
    })
}
