// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What several parts need from Windows.

use std::ffi::{OsStr, c_void};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::ptr::{null, null_mut};
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{
    ERROR_SUCCESS, HANDLE, INVALID_HANDLE_VALUE, LocalFree, WAIT_FAILED, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SDDL_REVISION_1, SE_OBJECT_TYPE,
};
use windows_sys::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, GetTokenInformation, OWNER_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, INFINITE, OpenProcessToken, ResetEvent, SetEvent,
    WaitForMultipleObjects,
};

/// With a zero at the end.
pub fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

/// Up to the first zero.
pub fn narrow(text: &[u16]) -> String {
    let end = text.iter().position(|letter| *letter == 0);
    String::from_utf16_lossy(&text[..end.unwrap_or(text.len())])
}

/// For functions that return 0 when something is wrong.
pub fn check(result: i32) -> io::Result<()> {
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// For functions that return an error themselves.
pub fn code(result: u32) -> io::Result<()> {
    if result == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(result as i32))
    }
}

/// # Safety
/// Nobody else may own the handle.
pub unsafe fn own(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: it is a handle, and the caller gives it away.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle as RawHandle) })
}

/// Memory that Windows has made and that goes back with `LocalFree`.
struct Local(*mut c_void);

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: it came from a function that says so.
        unsafe { LocalFree(self.0) };
    }
}

/// Something that stays on until it is turned off.
pub struct Signal(OwnedHandle);

impl Signal {
    pub fn new() -> io::Result<Self> {
        // SAFETY: no pointers but null, which stands for the usual things.
        unsafe { own(CreateEventW(null(), 1, 0, null())) }.map(Self)
    }

    pub fn raw(&self) -> HANDLE {
        self.0.as_raw_handle() as HANDLE
    }

    pub fn set(&self) {
        // SAFETY: the handle is open.
        unsafe { SetEvent(self.raw()) };
    }

    pub fn reset(&self) {
        // SAFETY: the handle is open.
        unsafe { ResetEvent(self.raw()) };
    }

    pub fn is_set(&self) -> bool {
        matches!(wait(&[self.raw()], 0), Ok(Some(_)))
    }
}

/// The place of the first one that is on. None: the time is over.
pub fn wait(all: &[HANDLE], milliseconds: u32) -> io::Result<Option<usize>> {
    // SAFETY: the list lives longer than the call.
    let result = unsafe { WaitForMultipleObjects(all.len() as u32, all.as_ptr(), 0, milliseconds) };
    if result == WAIT_FAILED {
        return Err(io::Error::last_os_error());
    }
    let place = result.wrapping_sub(WAIT_OBJECT_0) as usize;
    Ok((place < all.len()).then_some(place))
}

/// None is forever.
pub fn milliseconds(time: Option<std::time::Duration>) -> u32 {
    time.map_or(INFINITE, |time| {
        // Less than one would be no wait at all.
        let time = time.as_micros().div_ceil(1000);
        time.min(u128::from(INFINITE - 1)) as u32
    })
}

/// The user of this process, such as `S-1-5-21-1-2-3-1001`.
pub fn user() -> io::Result<&'static str> {
    static USER: OnceLock<String> = OnceLock::new();
    if let Some(user) = USER.get() {
        return Ok(user);
    }
    let mut token = null_mut();
    // SAFETY: the token is closed by its owner, and the buffer is as large as it says. Numbers of
    // 64 bits, because it begins with a pointer.
    let user = unsafe {
        check(OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY,
            &mut token,
        ))?;
        let token = own(token)?;
        let mut buffer = [0_u64; 32];
        let mut length = 0;
        check(GetTokenInformation(
            token.as_raw_handle() as HANDLE,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            size_of_val(&buffer) as u32,
            &mut length,
        ))?;
        text_of((*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid)?
    };
    Ok(USER.get_or_init(|| user))
}

/// # Safety
/// It has to be a real SID.
pub unsafe fn text_of(sid: PSID) -> io::Result<String> {
    let mut text = null_mut();
    // SAFETY: the text ends with a zero and is freed after it was read.
    unsafe {
        check(ConvertSidToStringSidW(sid, &mut text))?;
        let _free = Local(text.cast());
        let mut length = 0;
        while *text.add(length) != 0 {
            length += 1;
        }
        let text = std::slice::from_raw_parts(text, length);
        Ok(String::from_utf16_lossy(text))
    }
}

/// Whether what belongs to this one is as good as our own. Only an administrator can give something
/// to the last two, and what they start belongs to them.
pub fn is_trusted(sid: &str) -> bool {
    const ADMINISTRATORS: &str = "S-1-5-32-544";
    const SYSTEM: &str = "S-1-5-18";
    user().is_ok_and(|user| user == sid) || sid == ADMINISTRATORS || sid == SYSTEM
}

/// Who owns something new, and who may use it.
pub struct Rights(Local);

impl Rights {
    /// Only this user, with everything.
    pub fn own_pipe() -> io::Result<Self> {
        let user = user()?;
        Self::new(&format!("O:{user}D:P(A;;GA;;;{user})"))
    }

    /// Only this user and Windows itself, such as for backups.
    pub fn own_file() -> io::Result<Self> {
        let user = user()?;
        Self::new(&format!("O:{user}D:P(A;;FA;;;{user})(A;;FA;;;SY)"))
    }

    /// The same for everything inside.
    pub fn own_folder() -> io::Result<Self> {
        let user = user()?;
        Self::new(&format!("O:{user}D:P(A;OICI;FA;;;{user})(A;OICI;FA;;;SY)"))
    }

    fn new(text: &str) -> io::Result<Self> {
        let mut rights = null_mut();
        // SAFETY: the text ends with a zero.
        check(unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide(text).as_ptr(),
                SDDL_REVISION_1,
                &mut rights,
                null_mut(),
            )
        })?;
        Ok(Self(Local(rights)))
    }

    pub fn raw(&self) -> PSECURITY_DESCRIPTOR {
        self.0.0
    }

    /// Must not live longer than this one.
    pub fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.raw(),
            bInheritHandle: 0,
        }
    }
}

/// Who owns something that is open, and who may use it.
pub struct Owned {
    pub owner: String,
    /// Null: everybody may do everything.
    pub list: *const ACL,
    _memory: Local,
}

pub fn owner_of(handle: HANDLE, kind: SE_OBJECT_TYPE) -> io::Result<Owned> {
    let (mut owner, mut list, mut memory) = (null_mut(), null_mut(), null_mut());
    // SAFETY: owner and list point into the memory, which lives as long as they do.
    unsafe {
        code(GetSecurityInfo(
            handle,
            kind,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut list,
            null_mut(),
            &mut memory,
        ))?;
        let memory = Local(memory);
        Ok(Owned {
            owner: text_of(owner)?,
            list,
            _memory: memory,
        })
    }
}
