// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The two shells and the usual apps of Windows.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

use usrdeck_core::action::Field;
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, ERROR_NO_ASSOCIATION,
    ERROR_PATH_NOT_FOUND, ERROR_SUCCESS,
};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_MOUSE, SendInput};
use windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HRESULT, HSTRING, PCWSTR};

use super::{home, is_command, split};
use crate::fields;
use crate::worker::{Out, spawn};

const POWERSHELL: &str = "powershell";
/// Programs that installers write down here can be started by name, although no folder of `PATH`
/// has them.
const APPS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths";
/// What `cmd` does itself.
const OWN: [&str; 40] = [
    "assoc", "break", "call", "cd", "chdir", "cls", "color", "copy", "date", "del", "dir", "dpath",
    "echo", "endlocal", "erase", "exit", "for", "ftype", "goto", "if", "keys", "md", "mkdir",
    "mklink", "move", "path", "pause", "popd", "prompt", "pushd", "rd", "rem", "ren", "rename",
    "rmdir", "set", "shift", "start", "title", "type",
];

pub fn shell_field() -> Option<Field> {
    let shells = [("cmd", "Command Prompt"), (POWERSHELL, "PowerShell")];
    let field = fields::choice("shell", "Runs in", &shells);
    Some(fields::advanced(field))
}

pub fn shell(name: &str, line: &str) -> Command {
    if name == POWERSHELL {
        let mut command = Command::new("powershell.exe");
        command.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", line]);
        return command;
    }
    let mut command = Command::new("cmd.exe");
    // It takes everything between the first and the last quote as it is.
    command.raw_arg(format!("/D /S /C \"{}\"", with_place(line)));
    command
}

/// Browsers and others are not in `PATH`, so `cmd` would not find them by name.
fn with_place(line: &str) -> String {
    let (name, rest) = split(line);
    if name.contains(['\\', '/']) || in_path(name).is_some() {
        return line.into();
    }
    match installed(name) {
        Some(file) => format!("\"{}\" {rest}", file.display()),
        None => line.into(),
    }
}

/// No black window, which would open even for a program that has a window of its own.
pub fn detach(command: &mut Command) {
    command.creation_flags(CREATE_NO_WINDOW.0);
}

/// `cmd` ends with 9009 or 1 then, and 1 can mean anything.
pub fn is_missing(end: ExitStatus, line: &str) -> bool {
    let (name, _) = split(line);
    match end.code() {
        Some(9009) => true,
        Some(1) => {
            let is_own = OWN.contains(&name.to_lowercase().as_str());
            let is_name = name
                .chars()
                .all(|letter| letter.is_alphanumeric() || "-_.".contains(letter));
            is_name && !is_own && program(name).is_none()
        }
        _ => false,
    }
}

pub fn program(name: &str) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    if name.contains(['\\', '/']) {
        return with_ending(&home(name));
    }
    in_path(name).or_else(|| installed(name))
}

fn in_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut all = std::env::split_paths(&path);
    all.find_map(|folder| with_ending(&folder.join(name)))
}

/// `notepad` means `notepad.exe`.
fn with_ending(file: &Path) -> Option<PathBuf> {
    let endings = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
    let is_program = |ending: &&str| {
        let name = file.to_string_lossy().to_lowercase();
        name.ends_with(&ending.to_lowercase())
    };
    if endings
        .split(';')
        .filter(|ending| !ending.is_empty())
        .any(|ending| is_program(&ending))
        && file.is_file()
    {
        return Some(file.into());
    }
    let named = endings.split(';').map(|ending| {
        let mut name = file.as_os_str().to_owned();
        name.push(ending);
        PathBuf::from(name)
    });
    named.into_iter().find(|file| file.is_file())
}

fn installed(name: &str) -> Option<PathBuf> {
    let name = match name.to_lowercase().ends_with(".exe") {
        true => name.to_owned(),
        false => format!("{name}.exe"),
    };
    let key = HSTRING::from(format!(r"{APPS}\{name}"));
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
        .into_iter()
        .find_map(|root| {
            let mut file = [0u16; 1024];
            let mut size = size_of_val(&file) as u32;
            // SAFETY: all pointers are valid during the call, and `size` is the size of the place.
            let found = unsafe {
                let place = Some(file.as_mut_ptr().cast());
                RegGetValueW(
                    root,
                    &key,
                    PCWSTR::null(),
                    RRF_RT_REG_SZ,
                    None,
                    place,
                    Some(&mut size),
                )
            };
            if found != ERROR_SUCCESS {
                return None;
            }
            let end = file.iter().position(|unit| *unit == 0)?;
            let file = String::from_utf16_lossy(&file[..end]);
            Some(PathBuf::from(file.trim_matches('"'))).filter(|file| file.is_file())
        })
}

/// Windows chooses the app. That can take a moment, so it has a thread of its own.
pub fn open(target: &str, item: &str, out: &Out) {
    let (target, item, out) = (target.to_owned(), item.to_owned(), out.clone());
    spawn("open", move || {
        let result = if is_command(&target) {
            let (name, rest) = split(&target);
            let file = program(name).unwrap_or_else(|| name.into());
            execute(&HSTRING::from(file.as_path()), &HSTRING::from(rest.trim()))
        } else if super::is_address(&target) {
            execute(&HSTRING::from(&*target), &HSTRING::new())
        } else {
            execute(&HSTRING::from(home(&target).as_path()), &HSTRING::new())
        };
        let result = result.map_err(|error| reason(error.code(), &target));
        out.result(&item, result);
    });
}

/// Windows itself says when there is none.
pub fn open_app(address: &str, _name: &'static str, item: &str, out: &Out) {
    open(address, item, out);
}

fn execute(file: &HSTRING, rest: &HSTRING) -> windows::core::Result<()> {
    // Windows only lets a window come to the front when it is opened by the program that was used
    // last. This is an input that does nothing.
    let nothing = INPUT {
        r#type: INPUT_MOUSE,
        ..INPUT::default()
    };
    let folder = crate::system::home().unwrap_or_default();
    let folder = HSTRING::from(folder.as_path());
    let mut what = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(rest.as_ptr()),
        lpDirectory: PCWSTR(folder.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..SHELLEXECUTEINFOW::default()
    };
    // SAFETY: all texts live longer than the call, and this thread is only for it.
    unsafe {
        let is_ready = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        SendInput(&[nothing], size_of::<INPUT>() as i32);
        let result = ShellExecuteExW(&mut what);
        if is_ready.is_ok() {
            CoUninitialize();
        }
        result
    }
}

/// In words that help more than those of Windows.
fn reason(code: HRESULT, target: &str) -> String {
    let is = |error: windows::Win32::Foundation::WIN32_ERROR| code == error.to_hresult();
    if is(ERROR_FILE_NOT_FOUND) || is(ERROR_PATH_NOT_FOUND) {
        format!("{target} does not exist")
    } else if is(ERROR_NO_ASSOCIATION) {
        format!("Windows has no app that opens {target}")
    } else if is(ERROR_CANCELLED) {
        "You did not allow it to start".into()
    } else if is(ERROR_ACCESS_DENIED) {
        format!("Windows does not allow to open {target}")
    } else {
        format!("{target} did not open: {}", code.message())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin::run::{Way, is_address, run};
    use std::sync::mpsc::channel;
    use std::time::Duration;
    use usrdeck_core::provider::FromProvider;

    fn result(line: &str, shell: &str) -> FromProvider {
        let (outbox, inbox) = channel();
        let way = Way {
            shell,
            report: true,
            ..Way::default()
        };
        run(line, &way, "a", &Out::new("test", outbox));
        inbox.recv_timeout(Duration::from_secs(30)).unwrap().1
    }

    #[test]
    fn commands_report_their_end() {
        assert!(matches!(
            result("echo \"a b\"", ""),
            FromProvider::Done { .. }
        ));
        assert!(matches!(result("exit 3", ""), FromProvider::Failed { .. }));
        let FromProvider::Failed { message, .. } = result("no-such-program-here", "") else {
            panic!("it was found");
        };
        assert_eq!(message, "The program was not found");
    }

    #[test]
    #[ignore = "wine has no PowerShell"]
    fn powershell_gets_the_whole_line() {
        let line = r#"if ("a b" -ne 'a b') { exit 4 }"#;
        assert!(matches!(
            result(line, POWERSHELL),
            FromProvider::Done { .. }
        ));
        assert!(matches!(
            result("exit 4", POWERSHELL),
            FromProvider::Failed { .. }
        ));
    }

    #[test]
    fn drives_are_no_addresses() {
        assert!(!is_address(r"C:\Users") && !is_address("D:/a b"));
        assert!(is_address("spotify:") && is_address(r"shell:AppsFolder\Microsoft.Paint!App"));
    }

    #[test]
    fn programs_are_told_from_files() {
        assert!(is_command("cmd /?") && is_command("cmd.exe") && is_command("CMD.EXE /C exit"));
        let folder = std::env::var("SystemRoot").unwrap();
        assert!(is_command(&format!(r#""{folder}\system32\cmd.exe" /?"#)));
        // As the list of programs in the editor writes them.
        assert!(is_command(&format!(r#""{folder}\system32\cmd.exe""#)));
        for app in [
            r"explorer.exe shell:AppsFolder\Some.App_8wekyb3d8bbwe!App",
            r#"explorer.exe "shell:AppsFolder\Some name""#,
        ] {
            assert!(is_command(app) && !is_address(app), "{app}");
        }
        for other in [
            r"C:\no\such.exe",
            "no-such-program-here --now",
            "https://usrutils.org",
            "",
        ] {
            assert!(!is_command(other), "{other}");
        }
    }

    #[test]
    fn errors_have_reasons() {
        let text = |code: windows::Win32::Foundation::WIN32_ERROR| reason(code.to_hresult(), "a:");
        assert_eq!(
            text(ERROR_NO_ASSOCIATION),
            "Windows has no app that opens a:"
        );
        assert_eq!(text(ERROR_PATH_NOT_FOUND), "a: does not exist");
    }
}
