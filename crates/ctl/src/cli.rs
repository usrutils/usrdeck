// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What usrdeckctl understands.

use std::path::PathBuf;
use std::sync::LazyLock;

use clap::{Parser, Subcommand, ValueEnum};
use usrdeck_convert::Format;

fn version() -> &'static str {
    static VERSION: LazyLock<String> =
        LazyLock::new(|| usrdeck_core::version::version(env!("CARGO_PKG_VERSION")));
    &VERSION
}

/// Controls the usrdeck daemon.
#[derive(Debug, Parser)]
#[command(
    name = "usrdeckctl",
    version = version(),
    disable_help_subcommand = true,
    after_help = "\
Profiles and pages can be given by name or id. Keys and dials count from 1, from the top left.

Exit codes:
  0  It worked
  1  It did not work, and the reason is on standard error
  2  The command was not understood
  3  usrdeckd is not running"
)]
pub struct Cli {
    /// Print JSON for other programs, also for errors
    #[arg(long, global = true)]
    pub json: bool,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Show the deck, the open profile and the brightness
    Status,
    /// List, show or switch profiles
    #[command(subcommand)]
    Profile(ProfileCommand),
    /// List or switch pages of the open profile
    #[command(subcommand)]
    Page(PageCommand),
    /// Show or change the brightness
    Brightness {
        /// Percent, or a change such as +10 or -10
        #[arg(allow_hyphen_values = true, value_parser = brightness)]
        value: Option<Brightness>,
    },
    /// Press and release a key
    Press {
        #[arg(value_parser = clap::value_parser!(u8).range(1..))]
        key: u8,
        /// Press this dial instead of a key
        #[arg(long)]
        dial: bool,
        /// How long to hold it, in milliseconds
        #[arg(long, value_name = "MS", default_value_t = 50)]
        hold: u64,
    },
    /// Turn a dial
    Turn {
        #[arg(value_parser = clap::value_parser!(u8).range(1..))]
        dial: u8,
        /// Clockwise is positive
        #[arg(allow_negative_numbers = true)]
        steps: i32,
    },
    /// Tap on the touch strip
    Tap {
        /// Pixels from the left
        x: u32,
        /// Pixels from the top
        #[arg(default_value_t = 50)]
        y: u32,
        /// A long tap
        #[arg(long)]
        long: bool,
    },
    /// Swipe over the touch strip, from one place to another
    Swipe {
        /// Pixels from the left where it starts
        from: u32,
        /// Pixels from the left where it ends
        to: u32,
    },
    /// List or reload plugins
    #[command(subcommand)]
    Plugin(PluginCommand),
    /// Write a profile to a file
    Export {
        profile: String,
        file: PathBuf,
        /// Guessed from the ending of the file when it is left out
        #[arg(long, short, value_enum)]
        format: Option<ExportFormat>,
    },
    /// Add the profiles of a file or folder: usrdeck, OpenDeck, mandoDeck or .streamDeckProfile
    Import { path: PathBuf },
    /// Print what happens until Ctrl+C
    Watch {
        /// With --json, also print the pictures as PNG in Base64
        #[arg(long)]
        pictures: bool,
    },
    /// Stop the daemon
    Quit,
    /// Print the completions for a shell
    Completions {
        #[arg(value_enum)]
        shell: Shell,
    },
}

#[derive(Debug, Subcommand)]
pub enum ProfileCommand {
    /// List all profiles
    List,
    /// Show what is on the pages of a profile, or of the open one
    Show { profile: Option<String> },
    /// Open a profile
    Switch { profile: String },
}

#[derive(Debug, Subcommand)]
pub enum PageCommand {
    /// List the pages of the open profile
    List,
    /// Open a page
    Switch { page: String },
    /// Open the next page. After the last one comes the first
    Next,
    /// Open the page before this one
    Previous,
}

#[derive(Debug, Subcommand)]
pub enum PluginCommand {
    /// List all plugins
    List,
    /// Stop all plugins and start the ones that are installed now
    Reload,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum Shell {
    Bash,
    Zsh,
    Fish,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportFormat(pub Format);

impl ValueEnum for ExportFormat {
    fn value_variants<'a>() -> &'a [Self] {
        const ALL: [ExportFormat; 4] = [
            ExportFormat(Format::Usrdeck),
            ExportFormat(Format::OpenDeck),
            ExportFormat(Format::MandoDeck),
            ExportFormat(Format::Elgato),
        ];
        &ALL
    }

    fn to_possible_value(&self) -> Option<clap::builder::PossibleValue> {
        Some(clap::builder::PossibleValue::new(self.0.id()).help(self.0.name()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brightness {
    Set(u8),
    Change(i8),
}

fn brightness(text: &str) -> Result<Brightness, String> {
    let wrong = || "use a number from 0 to 100, or a change such as +10".to_owned();
    let text = text.strip_suffix('%').unwrap_or(text);
    let number: i8 = text.parse().map_err(|_| wrong())?;
    if !(-100..=100).contains(&number) {
        return Err(wrong());
    }
    Ok(if text.starts_with(['+', '-']) {
        Brightness::Change(number)
    } else {
        Brightness::Set(number.unsigned_abs())
    })
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn the_commands_fit_together() {
        Cli::command().debug_assert();
        assert_eq!(ExportFormat::value_variants().len(), Format::ALL.len());
    }

    #[test]
    fn reads_brightness() {
        assert_eq!(brightness("40"), Ok(Brightness::Set(40)));
        assert_eq!(brightness("100%"), Ok(Brightness::Set(100)));
        assert_eq!(brightness("+5"), Ok(Brightness::Change(5)));
        assert_eq!(brightness("-10"), Ok(Brightness::Change(-10)));
        for wrong in ["101", "x", "", "-101"] {
            assert!(brightness(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn takes_negative_numbers() {
        let read = |args: &[&str]| Cli::try_parse_from([&["usrdeckctl"], args].concat());
        assert!(matches!(
            read(&["turn", "2", "-3"]).unwrap().command,
            Command::Turn { dial: 2, steps: -3 }
        ));
        assert!(matches!(
            read(&["brightness", "-10"]).unwrap().command,
            Command::Brightness {
                value: Some(Brightness::Change(-10))
            }
        ));
        assert!(read(&["status", "--json"]).unwrap().json);
        assert!(read(&["press", "0"]).is_err());
    }
}
