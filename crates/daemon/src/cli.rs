// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What usrdeckd understands in a terminal.

use std::ffi::OsString;

pub const HELP: &str = "\
The usrdeck daemon. It shows the profiles on a stream controller and runs their actions.

Usage: usrdeckd [OPTIONS]

Options:
      --simulate    Use a Stream Deck + in memory instead of a real deck
      --check-deck  Show a test picture for 20 seconds and print what is pressed
  -h, --help        Show this help
  -V, --version     Show the version

It runs until SIGTERM, Ctrl+C or usrdeckctl quit. Messages go to standard error.
USRDECK_HOME puts all files and the socket into one folder, for example for tests.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Run { simulate: bool },
    CheckDeck { simulate: bool },
    Help,
    Version,
}

/// Reads the arguments after the name of the program.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, String> {
    let (mut simulate, mut check) = (false, false);
    for arg in args {
        match arg.to_str() {
            // Help and version win over everything else.
            Some("-h" | "--help") => return Ok(Command::Help),
            Some("-V" | "--version") => return Ok(Command::Version),
            Some("--simulate") => simulate = true,
            Some("--check-deck") => check = true,
            _ => return Err(format!("unknown option {}", arg.display())),
        }
    }
    Ok(if check {
        Command::CheckDeck { simulate }
    } else {
        Command::Run { simulate }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_arguments() {
        let read = |args: &[&str]| parse(args.iter().map(OsString::from));
        assert_eq!(read(&[]), Ok(Command::Run { simulate: false }));
        assert_eq!(read(&["--simulate"]), Ok(Command::Run { simulate: true }));
        assert_eq!(
            read(&["--check-deck"]),
            Ok(Command::CheckDeck { simulate: false })
        );
        assert_eq!(read(&["--simulate", "-h"]), Ok(Command::Help));
        assert_eq!(read(&["-V"]), Ok(Command::Version));
        assert!(read(&["--nonsense"]).is_err());
        assert!(read(&["file"]).is_err());
    }
}
