// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Starts the daemon when the user logs in. Packages bring a systemd unit for that, everything
//! else gets an entry in the autostart folder.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::{env, fs, io};

const FILE: &str = "autostart/org.usrutils.usrdeckd.desktop";
const UNIT: &str = "usrdeckd.service";

fn file() -> Option<PathBuf> {
    // A test must not change what really starts.
    if env::var_os("USRDECK_HOME").is_some_and(|home| !home.is_empty()) {
        return Some(usrdeck_core::paths::config().join(FILE));
    }
    Some(dirs::config_dir()?.join(FILE))
}

fn systemctl(what: &str) -> Option<(bool, String)> {
    if env::var_os("USRDECK_HOME").is_some_and(|home| !home.is_empty()) {
        return None;
    }
    let output = Command::new("systemctl")
        .args(["--user", what, UNIT])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    Some((output.status.success(), text))
}

/// Whether the unit is installed, and then whether it is on.
fn unit() -> Option<bool> {
    let (_, state) = systemctl("is-enabled")?;
    match state.as_str() {
        "enabled" | "enabled-runtime" | "alias" => Some(true),
        "disabled" => Some(false),
        _ => None,
    }
}

/// Asks systemd, so not on the thread of the window.
pub fn is_on() -> bool {
    unit() == Some(true) || file().is_some_and(|file| file.exists())
}

pub fn set(on: bool) -> io::Result<()> {
    let file = file().ok_or_else(|| io::Error::other("there is no folder for settings"))?;
    if !on {
        remove(&file)?;
    }
    if let Some(is_on) = unit() {
        if is_on != on {
            let done = systemctl(if on { "enable" } else { "disable" });
            if !done.is_some_and(|(done, _)| done) {
                return Err(io::Error::other(format!("systemd did not change {UNIT}")));
            }
        }
        return Ok(());
    }
    if on {
        let program = crate::link::find_daemon()
            .ok_or_else(|| io::Error::other("usrdeckd is not installed"))?;
        write(&file, &program)?;
    }
    Ok(())
}

fn write(file: &Path, program: &Path) -> io::Result<()> {
    let program = program
        .to_str()
        .ok_or_else(|| io::Error::other("the path of usrdeckd is not plain text"))?;
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    let text = format!(
        "# Made by usrdeck: Settings > Deck > Start with the session
[Desktop Entry]
Type=Application
Name=usrdeckd
Comment=Runs the stream controller
Icon=org.usrutils.usrdeck
Exec=\"{}\"
NoDisplay=true
",
        quoted(program)
    );
    fs::write(file, text)
}

fn remove(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Desktop entries read this twice: as a string, and then as an argument in quotes.
fn quoted(program: &str) -> String {
    let mut text = String::new();
    for char in program.chars() {
        match char {
            '\\' => text.push_str(r"\\\\"),
            '"' | '`' | '$' => {
                text.push_str(r"\\");
                text.push(char);
            }
            '%' => text.push_str("%%"),
            _ => text.push(char),
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_and_removes_the_entry() {
        let dir = env::temp_dir().join(format!("usrdeck-autostart-{}", std::process::id()));
        let file = dir.join(FILE);
        write(&file, Path::new("/opt/my $files/usrdeckd")).unwrap();
        let text = fs::read_to_string(&file).unwrap();
        let line = "Exec=\"/opt/my \\\\$files/usrdeckd\"";
        assert!(text.lines().any(|found| found == line), "{text}");
        remove(&file).unwrap();
        assert!(!file.exists());
        // It can also be gone already.
        remove(&file).unwrap();
        fs::remove_dir_all(dir).unwrap();
    }
}
