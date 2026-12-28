// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! An entry under the key of the user for programs that start at login. The installer makes and
//! removes the same one.

use std::path::Path;
use std::{env, io};

use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::core::HRESULT;
use windows_registry::CURRENT_USER;

const NAME: &str = "usrdeckd";

/// Below the key of the user.
struct Keys {
    run: String,
    /// The switches in the Task Manager and in the settings of Windows. They leave the entry there.
    approved: String,
}

impl Keys {
    fn new() -> Self {
        // A test must not change what really starts.
        if env::var_os("USRDECK_HOME").is_some_and(|home| !home.is_empty()) {
            return Self::below(r"Software\usrutils\usrdeck\test");
        }
        Self::below(r"Software\Microsoft\Windows\CurrentVersion")
    }

    fn below(key: &str) -> Self {
        Self {
            run: format!(r"{key}\Run"),
            approved: format!(r"{key}\Explorer\StartupApproved\Run"),
        }
    }

    fn is_on(&self) -> bool {
        let entry = CURRENT_USER.open(&self.run);
        entry.and_then(|key| key.get_string(NAME)).is_ok() && !self.is_switched_off()
    }

    fn is_switched_off(&self) -> bool {
        let value = CURRENT_USER.open(&self.approved);
        let value = value.and_then(|key| key.get_value(NAME));
        // Even numbers are on, and most entries have none.
        value.is_ok_and(|value| value.first().is_some_and(|first| first % 2 == 1))
    }

    fn write(&self, program: &Path) -> io::Result<()> {
        let program = program
            .to_str()
            .ok_or_else(|| io::Error::other("the path of usrdeckd is not plain text"))?;
        // A path cannot have quotes in it, but often has spaces.
        let entry = format!("\"{program}\"");
        let run = CURRENT_USER.create(&self.run);
        run.and_then(|key| key.set_string(NAME, entry))
            .map_err(io::Error::other)?;
        remove(&self.approved)
    }
}

pub fn is_on() -> bool {
    Keys::new().is_on()
}

pub fn set(on: bool) -> io::Result<()> {
    let keys = Keys::new();
    if !on {
        remove(&keys.run)?;
        return remove(&keys.approved);
    }
    let program =
        crate::link::find_daemon().ok_or_else(|| io::Error::other("usrdeckd is not installed"))?;
    keys.write(&program)
}

/// It can also be gone already, or the whole key can.
fn remove(key: &str) -> io::Result<()> {
    let options = CURRENT_USER.options().read().write().open(key);
    match options.and_then(|key| key.remove_value(NAME)) {
        Err(error) if error.code() != HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0) => {
            Err(io::Error::other(error))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use windows_registry::Type;

    use super::*;

    #[test]
    fn makes_and_removes_the_entry() {
        let path = format!(r"Software\usrutils\usrdeck\test-{}", std::process::id());
        let keys = Keys::below(&path);
        assert!(!keys.is_on());
        keys.write(Path::new(r"C:\My programs\usrdeckd.exe"))
            .unwrap();
        let entry = CURRENT_USER.open(&keys.run).unwrap().get_string(NAME);
        assert_eq!(entry.unwrap(), r#""C:\My programs\usrdeckd.exe""#);
        assert!(keys.is_on());
        remove(&keys.run).unwrap();
        assert!(!keys.is_on());
        remove(&keys.run).unwrap();
        CURRENT_USER.remove_tree(&path).unwrap();
    }

    #[test]
    fn sees_when_the_task_manager_switched_it_off() {
        let path = format!(r"Software\usrutils\usrdeck\off-{}", std::process::id());
        let keys = Keys::below(&path);
        keys.write(Path::new(r"C:\usrdeckd.exe")).unwrap();
        let approved = CURRENT_USER.create(&keys.approved).unwrap();
        let switch = |first: u8| {
            let mut bytes = [0; 12];
            bytes[0] = first;
            approved.set_bytes(NAME, Type::Bytes, &bytes).unwrap();
        };
        switch(2);
        assert!(keys.is_on());
        switch(3);
        assert!(!keys.is_on());
        // Here it is switched on again.
        keys.write(Path::new(r"C:\usrdeckd.exe")).unwrap();
        assert!(keys.is_on());
        CURRENT_USER.remove_tree(&path).unwrap();
    }
}
