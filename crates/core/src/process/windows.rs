// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::ffi::OsStr;
use std::io;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, GENERIC_READ, GENERIC_WRITE,
    HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, FreeConsole, GetConsoleMode, GetStdHandle,
    STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CREATE_SUSPENDED,
    OpenThread, ResumeThread, THREAD_SUSPEND_RESUME,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// A text for functions of Windows, with a zero at the end.
pub use crate::windows::wide;
use crate::windows::{check, narrow, own};

pub fn start(mut command: Command) -> io::Result<Child> {
    let flags = CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW;
    // Whoever started us may end all of its children together. This one should stay, if that is
    // allowed.
    command.creation_flags(flags | CREATE_BREAKAWAY_FROM_JOB);
    match command.spawn() {
        Err(error) if error.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => {
            command.creation_flags(flags).spawn()
        }
        result => result,
    }
}

pub fn open(target: &str) -> io::Result<()> {
    let target = wide(target);
    // Other programs can have a part in this, and they need COM the old way in this thread.
    let work = move || {
        // SAFETY: all texts end with a zero, and COM ends in the thread where it started.
        let result = unsafe {
            let mode = COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE;
            let has_com = CoInitializeEx(null(), mode as u32) >= 0;
            let how = wide("open");
            let result = ShellExecuteW(
                null_mut(),
                how.as_ptr(),
                target.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            );
            if has_com {
                CoUninitialize();
            }
            result as usize as u32
        };
        match result {
            33.. => Ok(()),
            0 => Err(io::ErrorKind::OutOfMemory.into()),
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Err(io::ErrorKind::NotFound.into()),
            ERROR_ACCESS_DENIED => Err(io::ErrorKind::PermissionDenied.into()),
            31 => Err(io::Error::other("no program is set for this")),
            code => Err(io::Error::other(format!("Windows says no, error {code}"))),
        }
    };
    let thread = std::thread::Builder::new().name("open".into()).spawn(work);
    thread?
        .join()
        .unwrap_or_else(|_| Err(io::Error::other("it crashed")))
}

pub fn rename(_: &str) {}

pub fn this_program() -> PathBuf {
    std::env::current_exe().unwrap_or_default()
}

/// For programs that have no console of their own: what they print still arrives in the terminal
/// that they were started in, or in the file it is sent to. Call it before anything is printed.
pub fn use_console() {
    // SAFETY: only constants and a name that ends with a zero go in. The handles stay open until
    // the end of the program, because the output is used until then.
    unsafe {
        let missing = [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].map(|which| {
            let handle = GetStdHandle(which);
            (handle.is_null() || handle == INVALID_HANDLE_VALUE).then_some(which)
        });
        // Not started in a terminal.
        if missing == [None, None] || AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
            return;
        }
        for which in missing.into_iter().flatten() {
            let screen = CreateFileW(
                wide("CONOUT$").as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            );
            if screen != INVALID_HANDLE_VALUE {
                SetStdHandle(which, screen);
            }
        }
    }
    IS_GUEST.store(true, Ordering::Relaxed);
}

/// Set while the console belongs to the program that started us.
static IS_GUEST: AtomicBool = AtomicBool::new(false);

/// For a program that goes on in the background: Ctrl+C in the terminal is not for it any more, and
/// it does not print into it. Only after `use_console`, and only if that has changed something.
pub fn leave_console() {
    if !IS_GUEST.swap(false, Ordering::Relaxed) {
        return;
    }
    // SAFETY: only constants go in. What is printed from now on goes nowhere, or into a file.
    unsafe {
        for which in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            let mut mode = 0;
            if GetConsoleMode(GetStdHandle(which), &mut mode) != 0 {
                SetStdHandle(which, null_mut());
            }
        }
        FreeConsole();
    }
}

/// Programs that end together: at `kill`, when this is dropped, and also when this program crashes.
/// What they start belongs to it too, unless they ask for something else.
pub struct Job(std::os::windows::io::OwnedHandle);

impl Job {
    pub fn new() -> io::Result<Self> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        // SAFETY: the limits live longer than the call, and their size is right.
        unsafe {
            let job = Self(own(CreateJobObjectW(null(), null()))?);
            check(SetInformationJobObject(
                job.raw(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            ))?;
            Ok(job)
        }
    }

    fn raw(&self) -> HANDLE {
        self.0.as_raw_handle() as HANDLE
    }

    /// Starts a program in it, without a window for a console.
    pub fn spawn(&self, command: &mut Command) -> io::Result<Child> {
        // It does not run before it belongs to the job, or something it starts could get away.
        command.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW | CREATE_SUSPENDED);
        let mut child = command.spawn()?;
        // SAFETY: the child is open.
        let result =
            check(unsafe { AssignProcessToJobObject(self.raw(), child.as_raw_handle() as HANDLE) })
                .and_then(|()| resume(child.id()));
        if let Err(error) = result {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        Ok(child)
    }

    /// All of them, at once.
    pub fn kill(&self) {
        // SAFETY: the job is open.
        unsafe { TerminateJobObject(self.raw(), 1) };
    }
}

/// Lets a new process run. It has only one thread yet.
fn resume(process: u32) -> io::Result<()> {
    // SAFETY: the entry says its size, and all handles are closed by their owners.
    unsafe {
        let list = own(CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0))?;
        let list = list.as_raw_handle() as HANDLE;
        let mut entry = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..THREADENTRY32::default()
        };
        let mut is_there = Thread32First(list, &mut entry) != 0;
        while is_there {
            if entry.th32OwnerProcessID == process {
                let thread = own(OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID))?;
                return if ResumeThread(thread.as_raw_handle() as HANDLE) == u32::MAX {
                    Err(io::Error::last_os_error())
                } else {
                    Ok(())
                };
            }
            is_there = Thread32Next(list, &mut entry) != 0;
        }
    }
    Err(io::Error::other("it has no thread"))
}

/// A process of any user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    pub id: u32,
    pub parent: u32,
    /// Such as `notepad.exe`, as it is written on the disk.
    pub name: String,
}

pub fn running() -> Vec<Running> {
    let mut all = Vec::new();
    // SAFETY: the entry says its size, and the list is closed by its owner.
    unsafe {
        let Ok(list) = own(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)) else {
            return all;
        };
        let list = list.as_raw_handle() as HANDLE;
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..PROCESSENTRY32W::default()
        };
        let mut is_there = Process32FirstW(list, &mut entry) != 0;
        while is_there {
            all.push(Running {
                id: entry.th32ProcessID,
                parent: entry.th32ParentProcessID,
                name: narrow(&entry.szExeFile),
            });
            is_there = Process32NextW(list, &mut entry) != 0;
        }
    }
    all
}

/// Whether a file name is the one of a program, however it is written.
pub fn is_named(name: &str, wanted: &str) -> bool {
    let plain = |name: &str| {
        let name = name.to_lowercase();
        name.strip_suffix(".exe").unwrap_or(&name).to_owned()
    };
    plain(name) == plain(wanted)
}

/// Whether a process still runs with this name.
pub fn is_running(id: u32, name: impl AsRef<OsStr>) -> bool {
    let name = name.as_ref();
    running()
        .iter()
        .any(|process| process.id == id && name == process.name.as_str())
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    use super::*;

    /// `cmd` that starts `ping`, which takes a minute.
    fn family() -> Command {
        let mut command = Command::new("cmd");
        command.args(["/c", "echo ready & ping -n 60 127.0.0.1 >nul"]);
        command.stdin(Stdio::null()).stdout(Stdio::piped());
        command
    }

    #[test]
    fn a_job_ends_all_of_its_programs() {
        for is_dropped in [false, true] {
            let job = Job::new().unwrap();
            let mut child = job.spawn(&mut family()).unwrap();
            let mut line = String::new();
            let output = child.stdout.take().unwrap();
            BufReader::new(output).read_line(&mut line).unwrap();
            assert_eq!(line.trim(), "ready");
            assert!(is_running(child.id(), "cmd.exe"));
            if is_dropped {
                drop(job);
            } else {
                job.kill();
            }
            let start = Instant::now();
            while child.try_wait().unwrap().is_none() {
                assert!(start.elapsed() < Duration::from_secs(10));
            }
        }
    }

    #[test]
    fn we_are_in_the_list() {
        let own = std::env::current_exe().unwrap();
        let own = own.file_name().unwrap();
        assert!(is_running(std::process::id(), own));
        assert!(is_named("Notepad.EXE", "notepad") && !is_named("notepad2.exe", "notepad"));
    }
}
