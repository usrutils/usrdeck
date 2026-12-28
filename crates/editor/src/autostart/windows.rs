// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! An entry under the key of the user for programs that start at login. The installer makes and
//! removes the same one.

use std::path::Path;
use std::{env, io};

use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::core::HRESULT;
use windows_registry::{CURRENT_USER, Key};

const NAME: &str = "usrdeckd";

fn key() -> windows_registry::Result<Key> {
    // A test must not change what really starts.
    let is_test = env::var_os("USRDECK_HOME").is_some_and(|home| !home.is_empty());
    CURRENT_USER.create(if is_test {
        r"Software\usrutils\usrdeck\test"
    } else {
        r"Software\Microsoft\Windows\CurrentVersion\Run"
    })
}

pub fn is_on() -> bool {
    key().and_then(|key| key.get_string(NAME)).is_ok()
}

pub fn set(on: bool) -> io::Result<()> {
    let key = key().map_err(io::Error::other)?;
    if !on {
        return remove(&key);
    }
    let program =
        crate::link::find_daemon().ok_or_else(|| io::Error::other("usrdeckd is not installed"))?;
    write(&key, &program)
}

fn write(key: &Key, program: &Path) -> io::Result<()> {
    let program = program
        .to_str()
        .ok_or_else(|| io::Error::other("the path of usrdeckd is not plain text"))?;
    // A path cannot have quotes in it, but often has spaces.
    key.set_string(NAME, format!("\"{program}\""))
        .map_err(io::Error::other)
}

fn remove(key: &Key) -> io::Result<()> {
    match key.remove_value(NAME) {
        Err(error) if error.code() != HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0) => {
            Err(io::Error::other(error))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_and_removes_the_entry() {
        let path = format!(r"Software\usrutils\usrdeck\test-{}", std::process::id());
        let key = CURRENT_USER.create(&path).unwrap();
        write(&key, Path::new(r"C:\My programs\usrdeckd.exe")).unwrap();
        let entry = key.get_string(NAME).unwrap();
        assert_eq!(entry, r#""C:\My programs\usrdeckd.exe""#);
        remove(&key).unwrap();
        assert!(key.get_string(NAME).is_err());
        // It can also be gone already.
        remove(&key).unwrap();
        CURRENT_USER.remove_tree(&path).unwrap();
    }
}
