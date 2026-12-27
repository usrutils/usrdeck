// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Actions that mean the same in usrdeck and elsewhere.

use serde_json::Value;
use usrdeck_core::model::Item;
use uuid::Uuid;

pub const OPENDECK_PLUGIN: &str = "com.amansprojects.starterpack";

pub fn from_elgato(_id: &str, _settings: &Value) -> Option<(String, Value)> {
    None
}
pub fn from_opendeck(_id: &str, _settings: &Value) -> Option<(String, Value)> {
    None
}
pub fn to_elgato(
    _item: &Item,
    _page: &impl Fn(&str) -> Uuid,
) -> Option<(&'static str, &'static str, Value)> {
    None
}
pub fn to_opendeck(_item: &Item) -> Option<(&'static str, Value)> {
    None
}
