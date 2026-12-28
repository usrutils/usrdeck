// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The engine limits the objects of a script, but not its pictures and other bytes. So this looks
//! at the whole process of a page now and then.

use std::cell::RefCell;
use std::collections::HashSet;
use std::time::Duration;

use ::windows::Win32::Foundation::{CloseHandle, E_POINTER};
use ::windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use ::windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use ::windows::core::{BOOL, Interface, Result};
use webview2_com::GetProcessExtendedInfosCompletedHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::*;

use super::engine::{Kind, flag, text};
use super::main_thread::every;
use super::view::{end_for_memory, has_pages};
use crate::allowed::MEMORY;

const PAUSE: Duration = Duration::from_secs(2);

thread_local! {
    static WATCHED: RefCell<HashSet<Kind>> = RefCell::default();
}

/// Looks as long as there are pages of this kind.
pub fn watch(kind: Kind, engine: &ICoreWebView2Environment) {
    // WebView2 from before 2024 cannot tell which page a process has.
    let Ok(engine) = engine.cast::<ICoreWebView2Environment13>() else {
        return;
    };
    if !WATCHED.with_borrow_mut(|watched| watched.insert(kind)) {
        return;
    }
    every(PAUSE, move || {
        let goes_on = has_pages(kind);
        if goes_on {
            if let Err(error) = look(&engine) {
                eprintln!("the memory of the pages is not known: {error}");
            }
        } else {
            WATCHED.with_borrow_mut(|watched| watched.remove(&kind));
        }
        goes_on
    });
}

fn look(engine: &ICoreWebView2Environment13) -> Result<()> {
    let handler = GetProcessExtendedInfosCompletedHandler::create(Box::new(|result, all| {
        result?;
        let all = all.ok_or(E_POINTER)?;
        let mut count = 0;
        // SAFETY: the list belongs to us, and all calls write to our own values.
        unsafe {
            all.Count(&mut count)?;
            for at in 0..count {
                let one = all.GetValueAtIndex(at)?;
                let process = one.ProcessInfo()?;
                let mut kind = COREWEBVIEW2_PROCESS_KIND::default();
                let mut number = 0;
                process.Kind(&mut kind)?;
                process.ProcessId(&mut number)?;
                if kind == COREWEBVIEW2_PROCESS_KIND_RENDERER
                    && memory_of(number as u32).is_some_and(|bytes| bytes > MEMORY << 20)
                {
                    end_for_memory(&addresses(&one)?);
                }
            }
        }
        Ok(())
    }));
    // SAFETY: the handler belongs to this thread.
    unsafe { engine.GetProcessExtendedInfos(&handler) }
}

/// Of the pages in a process. Pages of other programs with this engine can be there too.
fn addresses(process: &ICoreWebView2ProcessExtendedInfo) -> Result<Vec<String>> {
    let mut found = Vec::new();
    // SAFETY: the list belongs to us, and all calls write to our own values.
    unsafe {
        // WebView2 158 reads the list through the iterator, but does not keep it.
        let list = process.AssociatedFrameInfos()?;
        let frames = list.GetIterator()?;
        while flag(|has: *mut BOOL| frames.HasCurrent(has)) {
            let frame = frames.GetCurrent()?;
            found.push(text(|address| frame.Source(address)));
            if !flag(|has: *mut BOOL| frames.MoveNext(has)) {
                break;
            }
        }
    }
    Ok(found)
}

/// Bytes that only this process has, whether they are in the memory or in the page file.
fn memory_of(process: u32) -> Option<usize> {
    let mut memory = PROCESS_MEMORY_COUNTERS::default();
    let size = size_of_val(&memory) as u32;
    // SAFETY: the size is the one of the structure.
    let is_known = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let is_known = K32GetProcessMemoryInfo(process, &mut memory, size).as_bool();
        let _ = CloseHandle(process);
        is_known
    };
    is_known.then_some(memory.PagefileUsage)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_has_memory() {
        assert!(memory_of(std::process::id()).is_some_and(|bytes| bytes > 100_000));
        assert_eq!(memory_of(u32::MAX), None);
    }
}
