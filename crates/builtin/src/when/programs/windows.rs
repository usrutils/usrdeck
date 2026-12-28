// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The list of processes that Windows gives to everybody. It has the names of their files. Apps
//! from the store also have a name of their own.

use std::collections::HashMap;

use windows::Win32::Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};
use windows::Win32::Storage::Packaging::Appx::{GetApplicationUserModelId, GetPackageFullName};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::core::{HSTRING, Interface, PWSTR};

use crate::system::Com;

/// Entries of the Start menu for apps from the store.
const STORE: &str = r"shell:appsfolder\";

/// What somebody looks for.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    name: String,
}

#[derive(Default)]
pub struct Programs {
    /// By number and the name of the file, because Windows uses numbers again.
    running: HashMap<(u32, String), Vec<String>>,
}

/// The name of a file in small letters, without `.exe`.
fn base(text: &str) -> String {
    let name = text.trim_matches(['"', '\'']);
    let name = name
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(name)
        .to_lowercase();
    match name.strip_suffix(".exe") {
        Some(short) => short.into(),
        None => name,
    }
}

/// The first word of a line and the others. A name with spaces is in quotes.
fn words(line: &str) -> Option<(&str, Vec<&str>)> {
    let line = line.trim();
    let quoted = line.strip_prefix('"').and_then(|rest| rest.split_once('"'));
    // A path of a file without quotes, as people copy it.
    let ends = |ending: &str| line.to_lowercase().ends_with(ending);
    let is_file = line.contains('\\') && (ends(".exe") || ends(".lnk"));
    let (first, rest) = match quoted {
        Some(both) => both,
        None if is_file && !line.contains(" --") => (line, ""),
        None => line.split_once(char::is_whitespace).unwrap_or((line, "")),
    };
    (!first.is_empty()).then(|| (first, rest.split_whitespace().collect()))
}

impl Wanted {
    /// From a command, as the list of the installed programs has it, or a name. None if there is
    /// nothing in it.
    pub fn new(line: &str) -> Option<Self> {
        // `explorer.exe shell:AppsFolder\...` only passes it on to the app.
        let small = line.trim().trim_matches('"').to_lowercase();
        if let Some((_, app)) = small.split_once(STORE) {
            // What is not from the store can be named by its file.
            let name = match app.contains(['\\', '/']) {
                true => base(app),
                false => app.into(),
            };
            return Some(Self { name });
        }
        let (first, rest) = words(line)?;
        let name = base(first);
        if let Some(link) = name.strip_suffix(".lnk") {
            let name = target(first).map_or_else(|| link.into(), |file| base(&file));
            return Some(Self { name });
        }
        // Several programs are started by one that looks for updates first.
        let mut rest = rest.into_iter();
        let started = rest
            .find(|word| word.eq_ignore_ascii_case("--processStart"))
            .and_then(|_| rest.next())
            .filter(|_| name == "update");
        let name = started.map_or(name, base);
        Some(Self { name }).filter(|wanted| !wanted.name.is_empty())
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

/// The file that a shortcut of the Start menu or the desktop leads to.
fn target(link: &str) -> Option<String> {
    let mut file = [0; 1024];
    let _com = Com::new();
    // SAFETY: the link is only read, and every call gets texts that live longer than it does.
    unsafe {
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let place: IPersistFile = shell.cast().ok()?;
        place.Load(&HSTRING::from(link), STGM_READ).ok()?;
        shell.GetPath(&mut file, std::ptr::null_mut(), 0).ok()?;
    }
    let end = file.iter().position(|unit| *unit == 0)?;
    Some(String::from_utf16_lossy(&file[..end])).filter(|file| !file.is_empty())
}

/// The numbers of all processes and the names of their files.
fn processes() -> Vec<(u32, String)> {
    let mut all = Vec::new();
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..PROCESSENTRY32W::default()
    };
    // SAFETY: the entry knows its size, and the list is closed at the end.
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return all;
        };
        let mut found = Process32FirstW(list, &mut entry);
        while found.is_ok() {
            let end = entry.szExeFile.iter().position(|unit| *unit == 0);
            let name = &entry.szExeFile[..end.unwrap_or_default()];
            all.push((entry.th32ProcessID, base(&String::from_utf16_lossy(name))));
            found = Process32NextW(list, &mut entry);
        }
        let _ = CloseHandle(list);
    }
    all
}

/// Of the file of a process.
pub fn name_of(number: u32) -> Option<String> {
    let mut all = processes().into_iter();
    all.find(|(other, _)| *other == number)
        .map(|(_, name)| name)
}

/// All names that somebody could mean by a process.
pub fn names_of(number: u32, name: String) -> Vec<String> {
    let mut names = vec![name];
    names.extend(app_of(number));
    names
}

/// The name of an app from the store, such as `microsoft.paint_8wekyb3d8bbwe!app`.
fn app_of(number: u32) -> Option<String> {
    let mut name = [0u16; 512];
    let mut size = name.len() as u32;
    // SAFETY: only questions, and the process is closed again.
    let found = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, number).ok()?;
        // Most programs are not from the store, and this question is the cheaper one.
        let mut length = 0;
        let found = match GetPackageFullName(process, &mut length, None) {
            ERROR_INSUFFICIENT_BUFFER => {
                let place = Some(PWSTR(name.as_mut_ptr()));
                GetApplicationUserModelId(process, &mut size, place)
            }
            other => other,
        };
        let _ = CloseHandle(process);
        found
    };
    if found != ERROR_SUCCESS {
        return None;
    }
    let end = name.iter().position(|unit| *unit == 0)?;
    Some(String::from_utf16_lossy(&name[..end]).to_lowercase())
}

impl Programs {
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks more only about processes that are new.
    pub fn look(&mut self) {
        let mut old = std::mem::take(&mut self.running);
        for one in processes() {
            let names = old.remove(&one);
            let names = names.unwrap_or_else(|| names_of(one.0, one.1.clone()));
            self.running.insert(one, names);
        }
    }

    pub fn is_open(&self, wanted: &Wanted) -> bool {
        let mut names = self.running.values().flatten();
        names.any(|name| *name == wanted.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    #[test]
    fn a_command_names_a_program() {
        let name = |line: &str| Wanted::new(line).map(|wanted| wanted.name);
        let is = |line: &str, wanted: &str| assert_eq!(name(line).as_deref(), Some(wanted));
        is("Firefox", "firefox");
        is(r#""C:\Program Files\X\Thing.exe" --new"#, "thing");
        is(r"C:\Program Files\X\Thing.exe", "thing");
        is(r"C:\x\Update.exe --processStart Chat.exe", "chat");
        let app = "microsoft.paint_8wekyb3d8bbwe!app";
        is(r"shell:AppsFolder\Microsoft.Paint_8wekyb3d8bbwe!App", app);
        is(
            r"explorer.exe shell:AppsFolder\Microsoft.Paint_8wekyb3d8bbwe!App",
            app,
        );
        is(
            r#"explorer.exe "shell:AppsFolder\{1234-5}\Some Tool.exe""#,
            "some tool",
        );
        is(r"C:\no\such\Link.lnk", "link");
        assert_eq!(name("  "), None);
    }

    #[test]
    fn sees_a_real_program_come_and_go() {
        let mut command = Command::new("cmd");
        command.stdin(Stdio::piped()).stdout(Stdio::null());
        let mut child = command.spawn().unwrap();
        let number = child.id();
        let has = |programs: &Programs| programs.running.keys().any(|(other, _)| *other == number);
        let mut programs = Programs::new();
        programs.look();
        assert!(has(&programs) && programs.is_open(&Wanted::new("CMD.exe").unwrap()));
        assert_eq!(name_of(number).as_deref(), Some("cmd"));
        assert!(!programs.is_open(&Wanted::new("no-such-program").unwrap()));
        child.kill().unwrap();
        child.wait().unwrap();
        programs.look();
        assert!(!has(&programs));
    }
}
