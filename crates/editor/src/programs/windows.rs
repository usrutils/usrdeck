// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The installed programs, from the folder that also fills the Start menu. It has the shortcuts
//! and the apps from the Store.

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime};
use std::{fs, thread};

use image::{ImageFormat, RgbaImage};
use windows::Win32::Foundation::{E_FAIL, PROPERTYKEY, SIZE};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HBITMAP, ReleaseDC,
};
use windows::Win32::Storage::EnhancedStorage::{PKEY_Link_Arguments, PKEY_Link_TargetParsingPath};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellItem2,
    IShellItemImageFactory, KF_FLAG_DEFAULT, SHCreateItemFromParsingName, SHGetKnownFolderItem,
    SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, SIIGBF_ICONONLY,
};
use windows::core::{HSTRING, Interface, PWSTR, Result};

use super::Program;

/// Enough for the keys of every deck.
const ICON: i32 = 128;
/// The Start menu also has these, but they are no programs.
const TEXTS: [&str; 9] = [
    "chm", "doc", "docx", "htm", "html", "pdf", "rtf", "txt", "url",
];

/// Reading an icon mostly waits for the disk and the shell, so several at once.
const DRAWERS: usize = 6;
/// How often a list with more icons is told.
const TELL_AGAIN: Duration = Duration::from_millis(250);

/// A program, and what its icon is made from.
struct Found {
    program: Program,
    id: String,
    /// Where the icon is, once it is made.
    file: PathBuf,
}

/// By name. It asks the shell for every program, so not on the thread of the window. The names are
/// there soon. New icons take much longer, so they are told later.
pub fn load(mut tell: impl FnMut(Vec<Program>)) {
    let icons = usrdeck_core::paths::state().join("program-icons");
    if let Err(error) = fs::create_dir_all(&icons) {
        eprintln!("usrdeck: cannot keep the icons of programs: {error}");
    }
    let folder = icons.clone();
    // SAFETY: COM runs there.
    let mut all = match ask_shell(move || unsafe { find(&folder) }) {
        Ok(all) => all,
        Err(error) => {
            eprintln!("usrdeck: cannot read the list of programs: {error}");
            return tell(Vec::new());
        }
    };
    let programs = |all: &[Found]| all.iter().map(|found| found.program.clone()).collect();
    tell(programs(&all));
    let missing: Vec<usize> = (0..all.len())
        .filter(|ix| all[*ix].program.icon.is_none())
        .collect();
    if !missing.is_empty() {
        draw_icons(&mut all, &missing, |all| tell(programs(all)));
    }
    remove_others(&icons, &all);
}

/// Makes the missing icons, and tells from time to time and at the end.
fn draw_icons(all: &mut [Found], missing: &[usize], mut tell: impl FnMut(&[Found])) {
    let wanted: Vec<_> = missing
        .iter()
        .map(|ix| (*ix, all[*ix].id.clone(), all[*ix].file.clone()))
        .collect();
    let next = AtomicUsize::new(0);
    let (sender, made) = mpsc::channel();
    thread::scope(|scope| {
        for _ in 0..DRAWERS.min(wanted.len()) {
            let (sender, wanted, next) = (sender.clone(), &wanted, &next);
            scope.spawn(move || {
                let drawn = with_com(|| {
                    while let Some((ix, id, file)) =
                        wanted.get(next.fetch_add(1, Ordering::Relaxed))
                    {
                        // SAFETY: COM runs here.
                        if unsafe { draw_icon(id, file) }.is_some() {
                            sender.send(*ix).ok();
                        }
                    }
                    Ok(())
                });
                if let Err(error) = drawn {
                    eprintln!("usrdeck: cannot read the icons of programs: {error}");
                }
            });
        }
        drop(sender);
        let mut told = Instant::now();
        let mut is_new = false;
        loop {
            match made.recv_timeout(TELL_AGAIN) {
                Ok(ix) => {
                    all[ix].program.icon = Some(all[ix].file.clone());
                    is_new = true;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if is_new && told.elapsed() >= TELL_AGAIN {
                tell(all);
                (told, is_new) = (Instant::now(), false);
            }
        }
        if is_new {
            tell(all);
        }
    });
}

/// Whether nobody could tell the program from its command.
pub fn is_unreadable(command: &str) -> bool {
    place_of(command).is_some()
}

/// How the Start menu calls it. Asks the shell too.
pub fn name_of(command: &str) -> Option<String> {
    let place = HSTRING::from(place_of(command)?);
    // SAFETY: COM runs there, and the text lives longer than the call.
    let name = ask_shell(move || unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&place, None)?;
        item.GetDisplayName(SIGDN_NORMALDISPLAY)
            .map(|text| take_text(text))
    });
    name.ok()
}

/// The shell wants a thread that is set up for it, and those of gpui belong to others.
fn ask_shell<T: Send + 'static>(ask: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    let answer = thread::spawn(|| with_com(ask));
    answer.join().unwrap_or_else(|_| Err(E_FAIL.into()))
}

/// Nothing from the shell may be left when `ask` ends.
fn with_com<T>(ask: impl FnOnce() -> Result<T>) -> Result<T> {
    // SAFETY: both calls are on the same thread.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let answer = ask();
        CoUninitialize();
        answer
    }
}

/// # Safety
/// COM has to run on this thread.
unsafe fn find(icons: &Path) -> Result<Vec<Found>> {
    let mut found = Vec::new();
    // SAFETY: COM runs, and all pointers are to values that live longer than the call.
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let all: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut next = [None];
            let mut count = 0;
            // The end is no error, and an error is the end.
            if all.Next(&mut next, Some(&mut count)).is_err() || count == 0 {
                break;
            }
            let [Some(item)] = next else { break };
            let text = |kind| item.GetDisplayName(kind).map(|text| take_text(text));
            let (Ok(name), Ok(id)) = (text(SIGDN_NORMALDISPLAY), text(SIGDN_PARENTRELATIVEPARSING))
            else {
                continue;
            };
            let more = item.cast::<IShellItem2>().ok();
            let property = |key: PROPERTYKEY| {
                let text = more.as_ref()?.GetString(&key).ok()?;
                Some(take_text(text))
            };
            let target = property(PKEY_Link_TargetParsingPath).unwrap_or_default();
            let arguments = property(PKEY_Link_Arguments).unwrap_or_default();
            if name.is_empty() || !is_program(&target) {
                continue;
            }
            // Also tells whether the target is there.
            let info = fs::metadata(&target).ok();
            let changed = info.as_ref().and_then(|info| info.modified().ok());
            let exists = info.is_some_and(|info| info.is_file());
            let file = icons.join(icon_name(&id, &target, changed));
            found.push(Found {
                program: Program {
                    name,
                    command: command(&id, &target, &arguments, exists),
                    icon: file.is_file().then(|| file.clone()),
                },
                id,
                file,
            });
        }
    }
    found.sort_by_cached_key(|found| found.program.name.to_lowercase());
    found.dedup_by(|a, b| {
        a.program.name == b.program.name && a.program.command == b.program.command
    });
    Ok(found)
}

/// # Safety
/// The text must come from the shell, and nobody else may have it.
unsafe fn take_text(text: PWSTR) -> String {
    // SAFETY: the shell ends its texts with a zero and lets the caller free them.
    unsafe {
        let copy = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0.cast()));
        copy
    }
}

fn extension(path: &str) -> String {
    let extension = Path::new(path).extension().unwrap_or_default();
    extension.to_string_lossy().to_lowercase()
}

/// Not a text or a page, and not the way to remove a program. Apps from the Store have no target.
fn is_program(target: &str) -> bool {
    let target = target.to_lowercase();
    let file = target.rsplit(['\\', '/']).next().unwrap_or_default();
    let is_address = target.starts_with("http:") || target.starts_with("https:");
    let removes = file.starts_with("unins") || file == "msiexec.exe";
    !is_address && !removes && !TEXTS.contains(&extension(&target).as_str())
}

const APPS: &str = r"shell:AppsFolder\";

/// The place in the Start menu that a command from here starts.
fn place_of(command: &str) -> Option<&str> {
    let place = command.trim().strip_prefix("explorer.exe ")?.trim();
    let place = place.trim_matches('"');
    place
        .strip_prefix(APPS)
        .filter(|id| !id.is_empty())
        .map(|_| place)
}

/// The program itself where there is one, because people can read and change that. Everything else
/// starts from the same folder as in the Start menu.
fn command(id: &str, target: &str, arguments: &str, exists: bool) -> String {
    if exists && extension(target) == "exe" {
        let command = format!("\"{target}\" {arguments}");
        return command.trim_end().into();
    }
    let place = format!("{APPS}{id}");
    if place.contains(char::is_whitespace) {
        format!("explorer.exe \"{place}\"")
    } else {
        format!("explorer.exe {place}")
    }
}

/// Another one when the program changes, so an icon is made only once.
fn icon_name(id: &str, target: &str, changed: Option<SystemTime>) -> String {
    let mut hash = DefaultHasher::new();
    (id, target, changed, ICON).hash(&mut hash);
    format!("{:016x}.png", hash.finish())
}

/// # Safety
/// COM has to run on this thread.
unsafe fn draw_icon(id: &str, file: &Path) -> Option<()> {
    // SAFETY: the picture belongs to the caller, who deletes it after the last use.
    let image = unsafe {
        let place = HSTRING::from(format!("{APPS}{id}"));
        let shell: IShellItemImageFactory = SHCreateItemFromParsingName(&place, None).ok()?;
        let size = SIZE { cx: ICON, cy: ICON };
        let bitmap = shell.GetImage(size, SIIGBF_ICONONLY).ok()?;
        let image = pixels(bitmap);
        let _ = DeleteObject(bitmap.into());
        image?
    };
    // Under its name only when it is whole, because the next start takes what is there.
    let part = file.with_extension("part");
    image.save_with_format(&part, ImageFormat::Png).ok()?;
    fs::rename(part, file).ok()
}

/// # Safety
/// The bitmap has to exist.
unsafe fn pixels(bitmap: HBITMAP) -> Option<RgbaImage> {
    let mut info = BITMAP::default();
    // SAFETY: both structures are as large as it is told, and the buffer has room for all lines.
    let bytes = unsafe {
        let size = size_of::<BITMAP>() as i32;
        if GetObjectW(bitmap.into(), size, Some((&raw mut info).cast())) == 0 {
            return None;
        }
        let (width, height) = (info.bmWidth, info.bmHeight.abs());
        if !(1..=1024).contains(&width) || !(1..=1024).contains(&height) {
            return None;
        }
        let mut format = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // From the top.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bytes = vec![0; (width * height * 4) as usize];
        let screen = GetDC(None);
        let lines = GetDIBits(
            screen,
            bitmap,
            0,
            height as u32,
            Some(bytes.as_mut_ptr().cast()),
            &mut format,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, screen);
        if lines == 0 {
            return None;
        }
        bytes
    };
    let bytes = to_rgba(bytes);
    RgbaImage::from_raw(info.bmWidth as u32, info.bmHeight.unsigned_abs(), bytes)
}

/// Windows has blue first, and the colors are already multiplied with the alpha.
fn to_rgba(mut bytes: Vec<u8>) -> Vec<u8> {
    // Very old icons leave the alpha empty.
    let pixels = bytes.as_chunks_mut::<4>().0;
    let has_alpha = pixels.iter().any(|pixel| pixel[3] != 0);
    for pixel in pixels {
        let alpha = if has_alpha { pixel[3] } else { 255 };
        let plain = |color: u8| match alpha {
            0 => 0,
            alpha => (u32::from(color) * 255 / u32::from(alpha)).min(255) as u8,
        };
        let [blue, green, red] = [0, 1, 2].map(|ix| plain(pixel[ix]));
        *pixel = [red, green, blue, alpha];
    }
    bytes
}

/// Icons of programs that are gone or have changed.
fn remove_others(icons: &Path, all: &[Found]) {
    let used: HashSet<_> = all.iter().map(|found| found.file.as_path()).collect();
    let Ok(files) = fs::read_dir(icons) else {
        return;
    };
    for file in files.flatten() {
        if !used.contains(file.path().as_path()) {
            fs::remove_file(file.path()).ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_programs_are_listed() {
        for target in [
            "",
            r"C:\Programs\Paint\paint.exe",
            r"C:\Windows\System32\services.msc",
        ] {
            assert!(is_program(target), "{target}");
        }
        for target in [
            r"C:\Programs\Paint\unins000.exe",
            r"C:\Windows\System32\msiexec.exe",
            r"C:\Programs\Paint\Read me.TXT",
            "https://example.org/help",
        ] {
            assert!(!is_program(target), "{target}");
        }
    }

    #[test]
    fn commands_name_the_program_if_there_is_one() {
        let paint = r"C:\My programs\paint.exe";
        let quoted = r#""C:\My programs\paint.exe""#;
        assert_eq!(command("Paint", paint, "", true), quoted);
        let with_more = format!("{quoted} --new");
        assert_eq!(command("Paint", paint, "--new", true), with_more);
        let store = "explorer.exe shell:AppsFolder\\Calculator_8wek!App";
        assert_eq!(command("Calculator_8wek!App", "", "", false), store);
        let gone = r#"explorer.exe "shell:AppsFolder\My paint""#;
        assert_eq!(command("My paint", paint, "", false), gone);
        let console = r"explorer.exe shell:AppsFolder\services";
        assert_eq!(command("services", r"C:\a.msc", "", true), console);
    }

    #[test]
    fn finds_the_place_in_a_command() {
        for id in ["Calculator_8wek!App", "My paint"] {
            let line = command(id, "", "", false);
            assert_eq!(place_of(&line), Some(format!("{APPS}{id}").as_str()));
        }
        for line in [
            "",
            "explorer.exe",
            r"explorer.exe C:\",
            r#""C:\a.exe" shell:AppsFolder\a"#,
        ] {
            assert_eq!(place_of(line), None, "{line}");
        }
    }

    #[test]
    fn pixels_get_their_colors_back() {
        let half = to_rgba(vec![0, 64, 128, 128, 9, 9, 9, 0]);
        assert_eq!(half, [255, 127, 0, 128, 0, 0, 0, 0]);
        // Without any alpha, everything is there.
        assert_eq!(to_rgba(vec![1, 2, 3, 0]), [3, 2, 1, 255]);
    }
}
