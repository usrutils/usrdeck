// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Crashes that are no panics, such as one in a library of somebody else.
//!
//! The thread that crashed may have a lock or no stack left. So another thread, which waits for
//! this from the start, writes the report, and Windows goes on after a while in any case. The
//! program still ends with the code of the crash.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};
use std::{fs, thread};

use windows_sys::Win32::Foundation::{
    CloseHandle, EXCEPTION_ACCESS_VIOLATION, EXCEPTION_IN_PAGE_ERROR, HANDLE, LocalFree,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    EXCEPTION_POINTERS, EXCEPTION_RECORD, LPTOP_LEVEL_EXCEPTION_FILTER, RtlPcToFileHeader,
    SetUnhandledExceptionFilter,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentThreadId, GetThreadDescription, INFINITE, OpenThread, SetEvent,
    THREAD_QUERY_LIMITED_INFORMATION, WaitForSingleObject,
};

use super::{report, write};
use crate::windows::narrow;

/// For the report, in milliseconds. Whoever waits for the end of the program waits as well.
const PATIENCE: u32 = 5000;
const CONTINUE_SEARCH: i32 = 0;

/// Two events. A handle is a number, which any thread may use.
struct Signals {
    crashed: usize,
    written: usize,
}

static SIGNALS: OnceLock<Signals> = OnceLock::new();
static BEFORE: OnceLock<LPTOP_LEVEL_EXCEPTION_FILTER> = OnceLock::new();
static IS_BUSY: AtomicBool = AtomicBool::new(false);
static CRASH: AtomicPtr<EXCEPTION_POINTERS> = AtomicPtr::new(null_mut());
static THREAD: AtomicU32 = AtomicU32::new(0);

pub fn catch(name: &'static str, folder: PathBuf) {
    // SAFETY: there are no pointers in it.
    let event = || unsafe { CreateEventW(null(), 1, 0, null()) } as usize;
    let signals = Signals {
        crashed: event(),
        written: event(),
    };
    if signals.crashed == 0 || signals.written == 0 || SIGNALS.set(signals).is_err() {
        return;
    }
    let work = thread::Builder::new().name("crash reports".into());
    if work.spawn(move || wait(name, &folder)).is_err() {
        return;
    }
    // SAFETY: the function fits, and it is there as long as the program.
    let before = unsafe { SetUnhandledExceptionFilter(Some(filter)) };
    let _ = BEFORE.set(before);
}

/// SAFETY: Windows calls it on the thread that crashed.
unsafe extern "system" fn filter(about: *const EXCEPTION_POINTERS) -> i32 {
    // A second crash can be the one of the thread that writes, or of another one meanwhile.
    if let Some(signals) = SIGNALS.get()
        && !IS_BUSY.swap(true, Ordering::SeqCst)
    {
        CRASH.store(about.cast_mut(), Ordering::SeqCst);
        // SAFETY: the events are never closed.
        unsafe {
            THREAD.store(GetCurrentThreadId(), Ordering::SeqCst);
            SetEvent(signals.crashed as HANDLE);
            WaitForSingleObject(signals.written as HANDLE, PATIENCE);
        }
    }
    match BEFORE.get() {
        // SAFETY: it gets what we got.
        Some(Some(before)) => unsafe { before(about) },
        _ => CONTINUE_SEARCH,
    }
}

fn wait(name: &'static str, folder: &std::path::Path) {
    let Some(signals) = SIGNALS.get() else {
        return;
    };
    // SAFETY: the event is never closed.
    unsafe { WaitForSingleObject(signals.crashed as HANDLE, INFINITE) };
    let about = CRASH.load(Ordering::SeqCst);
    // SAFETY: the thread that crashed waits in `filter`, so what it got is still there.
    let (what, context) = unsafe { (what(&*(*about).ExceptionRecord), (*about).ContextRecord) };
    let thread = name_of(THREAD.load(Ordering::SeqCst));
    // Following the stack can fail when it is broken, so there is a report before that.
    let path = write(folder, name, &report(&what, thread.as_deref(), &""));
    if let Ok(path) = &path {
        // SAFETY: as above, and nobody else uses the copy.
        let stack = unsafe { stack::of(*context) };
        fs::write(path, report(&what, thread.as_deref(), &stack)).ok();
    }
    // SAFETY: the event is never closed.
    unsafe { SetEvent(signals.written as HANDLE) };
    // Last, because the other thread may be printing.
    if let Ok(path) = path {
        eprintln!("{name}: wrote a crash report: {}", path.display());
    }
}

fn what(record: &EXCEPTION_RECORD) -> String {
    let code = record.ExceptionCode;
    let mut text = format!(
        "crashed with code {code:#010x} at {}",
        place(record.ExceptionAddress as usize)
    );
    if matches!(code, EXCEPTION_ACCESS_VIOLATION | EXCEPTION_IN_PAGE_ERROR)
        && record.NumberParameters >= 2
    {
        let did = match record.ExceptionInformation[0] {
            0 => "reading",
            1 => "writing",
            _ => "running",
        };
        let _ = write!(text, ", {did} {:#x}", record.ExceptionInformation[1]);
    }
    text
}

/// The module without its folder, which can have the name of the user in it.
fn place(address: usize) -> String {
    let mut base = null_mut();
    // SAFETY: any address is fine, and it writes to our own value.
    unsafe { RtlPcToFileHeader(address as *const _, &mut base) };
    if base.is_null() {
        return format!("{address:#x}");
    }
    let mut path = [0; 1024];
    // SAFETY: the size is the one of the buffer.
    unsafe { GetModuleFileNameW(base, path.as_mut_ptr(), path.len() as u32) };
    let path = narrow(&path);
    let name = path.rsplit('\\').next().unwrap_or_default();
    format!("{name}+{:#x}", address - base as usize)
}

fn name_of(thread: u32) -> Option<String> {
    let mut text = null_mut();
    // SAFETY: it writes to our own value, and we free what it hands over.
    unsafe {
        let thread = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, thread);
        if thread.is_null() {
            return None;
        }
        let result = GetThreadDescription(thread, &mut text);
        CloseHandle(thread);
        if result < 0 || text.is_null() {
            return None;
        }
        let length = (0..).take_while(|at| *text.add(*at) != 0).count();
        let name = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        LocalFree(text.cast());
        (!name.is_empty()).then_some(name)
    }
}

#[cfg(target_arch = "x86_64")]
mod stack {
    use std::fmt::Write as _;
    use std::ptr::null_mut;

    use windows_sys::Win32::System::Diagnostics::Debug::{
        CONTEXT, ReadProcessMemory, RtlLookupFunctionEntry, RtlVirtualUnwind, UNW_FLAG_NHANDLER,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    use super::place;

    const MOST: usize = 100;

    /// Where the thread was, the newest place first. `addr2line` and a debugger know the names.
    ///
    /// SAFETY: the thread with this context has to wait.
    pub unsafe fn of(mut context: CONTEXT) -> String {
        let mut text = String::new();
        for number in 0..MOST {
            if context.Rip == 0 && number > 0 {
                break;
            }
            let _ = writeln!(text, "{number:4}: {}", place(context.Rip as usize));
            let (mut base, mut data, mut frame) = (0, null_mut(), 0);
            // SAFETY: all of it is ours, and the stack does not change.
            unsafe {
                let entry = RtlLookupFunctionEntry(context.Rip, &mut base, null_mut());
                if entry.is_null() {
                    // It uses no stack of its own, or it is no function at all. The address may be
                    // wrong, so Windows reads it for us.
                    let mut next = 0_u64;
                    let is_read = ReadProcessMemory(
                        GetCurrentProcess(),
                        context.Rsp as *const _,
                        (&raw mut next).cast(),
                        8,
                        null_mut(),
                    );
                    if is_read == 0 {
                        break;
                    }
                    context.Rip = next;
                    context.Rsp += 8;
                } else {
                    RtlVirtualUnwind(
                        UNW_FLAG_NHANDLER,
                        base,
                        context.Rip,
                        entry,
                        &mut context,
                        &mut data,
                        &mut frame,
                        null_mut(),
                    );
                }
            }
        }
        text
    }
}

#[cfg(not(target_arch = "x86_64"))]
mod stack {
    use windows_sys::Win32::System::Diagnostics::Debug::CONTEXT;

    /// SAFETY: nothing is used.
    pub unsafe fn of(_: CONTEXT) -> String {
        "The stack is not known on this processor.\n".into()
    }
}
