// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What usrdeckd understands in a terminal.

use std::ffi::OsString;

pub const HELP: &str = "\
The usrdeck daemon. It shows the profiles on a stream controller and runs their actions.

Usage: usrdeckd [OPTIONS]

Options:
      --simulate[=MODELS]  Use decks in memory instead of real ones, such as plus,xl.
                           Models: plus, plus-xl, neo, mini, mk2, xl, pedal. Default: plus
      --check-deck         Show a test picture for 20 seconds and print what is pressed
  -h, --help               Show this help
  -V, --version            Show the version

It runs until SIGTERM, Ctrl+C or usrdeckctl quit. Messages go to standard error.
USRDECK_HOME puts all files and the socket into one folder, for example for tests.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// With the models of simulated decks. None: real ones.
    Run {
        simulate: Option<String>,
    },
    CheckDeck {
        simulate: Option<String>,
    },
    Help,
    Version,
}

/// Reads the arguments after the name of the program.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, String> {
    let (mut simulate, mut check) = (None, false);
    for arg in args {
        match arg.to_str() {
            // Help and version win over everything else.
            Some("-h" | "--help") => return Ok(Command::Help),
            Some("-V" | "--version") => return Ok(Command::Version),
            Some("--simulate") => simulate = Some("plus".to_owned()),
            Some("--check-deck") => check = true,
            Some(arg) if arg.starts_with("--simulate=") => {
                simulate = arg.split_once('=').map(|(_, models)| models.to_owned());
            }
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
        assert_eq!(read(&[]), Ok(Command::Run { simulate: None }));
        let simulate = |models: &str| {
            let simulate = Some(models.to_owned());
            Ok(Command::Run { simulate })
        };
        assert_eq!(read(&["--simulate"]), simulate("plus"));
        assert_eq!(read(&["--simulate=xl,neo"]), simulate("xl,neo"));
        assert_eq!(
            read(&["--check-deck"]),
            Ok(Command::CheckDeck { simulate: None })
        );
        assert_eq!(read(&["--simulate", "-h"]), Ok(Command::Help));
        assert_eq!(read(&["-V"]), Ok(Command::Version));
        assert!(read(&["--nonsense"]).is_err());
        assert!(read(&["file"]).is_err());
    }
}
