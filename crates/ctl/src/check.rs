// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! `check-deck`. The work is done by `usrdeckd`, which knows the decks. This one has a console on
//! every system and waits for the end.

use std::fs::File;
use std::io::{BufRead, BufReader, Write, stdout};
use std::path::Path;
use std::process::{Command, Stdio};

use usrdeck_core::process::own_program;

use crate::Problem;
use crate::client::Client;

pub fn run(output: Option<&Path>) -> Result<(), Problem> {
    if Client::connect().is_ok() {
        let problem = "usrdeckd is running and has the deck. Close usrdeck, end it with \
                       usrdeckctl quit, and try again.";
        return Err(problem.into());
    }
    let words = |error: std::io::Error| Problem::Failed(error.to_string());
    let mut file = output.map(File::create).transpose().map_err(words)?;
    let mut child = Command::new(own_program("usrdeckd"))
        .arg("--check-deck")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| Problem::Failed(format!("usrdeckd did not start: {error}")))?;
    let (lines, problems) = (child.stdout.take(), child.stderr.take());
    let mut say = |line: &str| {
        let _ = writeln!(stdout(), "{line}");
        if let Some(file) = &mut file {
            let _ = writeln!(file, "{line}");
        }
    };
    for line in lines
        .into_iter()
        .flat_map(|lines| BufReader::new(lines).lines())
    {
        say(&line.map_err(words)?);
    }
    // It has only a few lines of these, so they fit into the pipe until now.
    let problems = problems.into_iter();
    for line in problems.flat_map(|problems| BufReader::new(problems).lines()) {
        say(&line.map_err(words)?);
    }
    if child.wait().map_err(words)?.success() {
        Ok(())
    } else {
        Err("the deck cannot be used, see above".into())
    }
}
