// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The installed programs.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
mod windows;

use std::path::PathBuf;

#[cfg(target_os = "linux")]
pub use linux::{is_unreadable, list, name_of};
#[cfg(target_os = "windows")]
pub use windows::{is_unreadable, list, name_of};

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
        let programs = super::list();
        println!("{} programs in {:?}", programs.len(), start.elapsed());
        for program in programs {
            println!(
                "{} | {} | {:?}",
                program.name, program.command, program.icon
            );
        }
    }
}
