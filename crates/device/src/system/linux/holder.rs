// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Finds the program that already uses a deck.
//!
//! Linux lets several programs open the same deck. They would paint over each other and all get
//! the same presses, so usrdeck looks first and stays away.

use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holder {
    process: u32,
    device: PathBuf,
    name: String,
}

impl Holder {
    /// Only sees programs of the same user, which is enough for desktop programs.
    pub fn find(device: &Path) -> Option<Self> {
        let processes = fs::read_dir("/proc").ok()?.flatten();
        processes
            .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
            .filter(|process| *process != std::process::id())
            .find(|process| has_open(*process, device))
            .map(|process| Self {
                process,
                device: device.into(),
                name: fs::read_to_string(format!("/proc/{process}/comm"))
                    .map(|name| name.trim().to_owned())
                    .unwrap_or_else(|_| "another program".into()),
            })
    }

    /// For the user. `deck` is its name.
    pub fn problem(&self, deck: &str) -> String {
        let name = &self.name;
        format!("{name} is using the {deck}. Quit it, and usrdeck takes over.")
    }

    pub fn is_still_there(&self) -> bool {
        has_open(self.process, &self.device)
    }
}

fn has_open(process: u32, device: &Path) -> bool {
    let Ok(files) = fs::read_dir(format!("/proc/{process}/fd")) else {
        return false;
    };
    files
        .flatten()
        .any(|file| fs::read_link(file.path()).is_ok_and(|target| target == device))
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    use super::*;

    #[test]
    fn finds_the_program_until_it_ends() {
        let path = std::env::temp_dir().join(format!("usrdeck-holder-{}", std::process::id()));
        let file = fs::File::create(&path).unwrap();
        let path = path.canonicalize().unwrap();
        assert_eq!(Holder::find(&path), None);

        let mut child = Command::new("sleep")
            .arg("30")
            .stdin(Stdio::from(file))
            .spawn()
            .unwrap();
        // The new process has its name only after it has started the program.
        let holder = loop {
            match Holder::find(&path) {
                Some(holder) if holder.name == "sleep" => break holder,
                _ => std::thread::sleep(std::time::Duration::from_millis(5)),
            }
        };
        assert!(holder.is_still_there());

        child.kill().unwrap();
        child.wait().unwrap();
        assert!(!holder.is_still_there());
        fs::remove_file(path).unwrap();
    }
}
