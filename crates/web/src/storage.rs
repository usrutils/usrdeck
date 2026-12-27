// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What a page keeps for itself, one file for each item. It is not in the profile, so it stays
//! on this computer.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};
use webkit6::glib::{ChecksumType, compute_checksum_for_string};

/// Bytes of everything together, as JSON.
const MOST: usize = 1024 * 1024;

pub struct Storage {
    path: PathBuf,
    /// None: not read yet.
    values: Option<Map<String, Value>>,
}

impl Storage {
    /// The id comes from a profile and can be any text, so the file is called after its hash.
    pub fn new(folder: &Path, id: &str) -> Self {
        let name = compute_checksum_for_string(ChecksumType::Sha256, id).unwrap_or_default();
        Self {
            path: folder.join(format!("{name}.json")),
            values: None,
        }
    }

    pub fn answer(&mut self, message: &Map<String, Value>) -> Result<Value, String> {
        let values = self.values.get_or_insert_with(|| {
            let text = fs::read(&self.path).unwrap_or_default();
            serde_json::from_slice(&text).unwrap_or_default()
        });
        let key = message.get("key").and_then(Value::as_str);
        let key = key.ok_or("The key has to be a text");
        let mut new = values.clone();
        match message.get("do").and_then(Value::as_str) {
            Some("get") => return Ok(values.get(key?).cloned().unwrap_or_default()),
            Some("keys") => return Ok(values.keys().cloned().collect()),
            Some("set") => {
                let value = message.get("value").cloned().unwrap_or_default();
                new.insert(key?.into(), value);
            }
            Some("delete") => {
                new.remove(key?);
            }
            Some("clear") => new.clear(),
            _ => return Err("The storage cannot do that".into()),
        }
        if new != *values {
            self.save(&new)?;
            self.values = Some(new);
        }
        Ok(Value::Null)
    }

    fn save(&self, values: &Map<String, Value>) -> Result<(), String> {
        let words = |error: std::io::Error| format!("Cannot save: {error}");
        let text = serde_json::to_vec(values).map_err(|error| error.to_string())?;
        if text.len() > MOST {
            return Err("The storage is full. There is room for 1 MiB".into());
        }
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder).map_err(words)?;
        }
        let new = self.path.with_extension("new");
        fs::write(&new, text)
            .and_then(|()| fs::rename(&new, &self.path))
            .map_err(words)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn values_stay_and_have_a_limit() {
        let folder = std::env::temp_dir().join(format!("usrdeck-storage-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let ask =
            |storage: &mut Storage, message: Value| storage.answer(message.as_object().unwrap());
        // An id cannot leave the folder.
        let mut one = Storage::new(&folder, "../../a");
        let set = |value: Value| json!({"do": "set", "key": "k", "value": value});
        assert_eq!(ask(&mut one, set(json!([1]))), Ok(Value::Null));
        assert!(ask(&mut one, set("x".repeat(MOST).into())).is_err());
        let mut again = Storage::new(&folder, "../../a");
        let get = json!({"do": "get", "key": "k"});
        assert_eq!(ask(&mut again, get.clone()), Ok(json!([1])));
        assert_eq!(ask(&mut again, json!({"do": "keys"})), Ok(json!(["k"])));
        assert_eq!(ask(&mut Storage::new(&folder, "b"), get), Ok(Value::Null));
        assert!(ask(&mut again, json!({"do": "get"})).is_err());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        fs::remove_dir_all(&folder).unwrap();
    }
}
