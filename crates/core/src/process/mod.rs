// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Starting programs, and what this program knows about itself.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
pub mod windows;

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::process::Command;

#[cfg(target_os = "linux")]
use linux as system;
#[cfg(windows)]
use windows as system;

/// Starts a program that lives on when this one ends. Ctrl+C here does not reach it, and it gets no
/// window for a console. Where its input and output go is up to `command`.
pub fn start_detached(command: Command) -> io::Result<()> {
    let mut child = system::start(command)?;
    // Somebody has to wait for it, or it stays in the process list after its end.
    let waiting = std::thread::Builder::new().name("program".into());
    let _ = waiting.spawn(move || child.wait());
    Ok(())
}

/// Opens an address, a file or a folder with the program that the user has for it.
pub fn open(target: &str) -> io::Result<()> {
    system::open(target)
}

/// Another program of usrdeck, such as `usrdeckd`: the one that came with this one, or else the one
/// in PATH.
pub fn own_program(name: &str) -> OsString {
    let name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let beside = std::env::current_exe().map(|own| own.with_file_name(&name));
    match beside {
        Ok(path) if path.is_file() => path.into(),
        _ => name.into(),
    }
}

/// The file to start for one more process of this program, also after an update replaced it.
pub fn this_program() -> PathBuf {
    system::this_program()
}

/// The name in lists of processes, up to 15 letters. Windows always shows the one of the file.
pub fn rename(name: &str) {
    system::rename(name);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_own_programs_come_first() {
        let own = std::env::current_exe().unwrap();
        let name = own.file_stem().unwrap().to_str().unwrap();
        assert_eq!(own_program(name), own.as_os_str());
        let other = own_program("usrdeck-nothing");
        assert!(other.to_str().unwrap().starts_with("usrdeck-nothing"));
    }

    #[test]
    fn a_program_that_is_not_there_is_an_error() {
        let result = start_detached(Command::new("usrdeck-nothing"));
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::NotFound);
    }
}
