// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The installed programs.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
mod windows;

use std::path::PathBuf;

#[cfg(target_os = "linux")]
pub use linux::{is_unreadable, load, name_of};
#[cfg(target_os = "windows")]
pub use windows::{is_unreadable, load, name_of};

#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub name: String,
    /// A line that the action "Open" runs.
    pub command: String,
    pub icon: Option<PathBuf>,
}

#[cfg(test)]
mod tests {
    /// `cargo test -p usrdeck programs_of_this -- --ignored --nocapture`
    #[test]
    #[ignore = "depends on the computer"]
    fn programs_of_this_computer() {
        let start = std::time::Instant::now();
        let mut programs = Vec::new();
        super::load(|list| {
            let icons = list.iter().filter(|one| one.icon.is_some()).count();
            println!(
                "{} programs, {icons} icons, {:?}",
                list.len(),
                start.elapsed()
            );
            programs = list;
        });
        println!("done in {:?}", start.elapsed());
        for program in programs {
            println!(
                "{} | {} | {:?}",
                program.name, program.command, program.icon
            );
        }
    }
}
