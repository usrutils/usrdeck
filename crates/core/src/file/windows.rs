// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Files and folders that others cannot get at.

use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, IntoRawHandle};
use std::path::Path;
use std::ptr::null_mut;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION, GENERIC_ALL, GENERIC_WRITE,
    HANDLE,
};
use windows_sys::Win32::Security::Authorization::{SE_FILE_OBJECT, SetSecurityInfo};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, GetAce,
    GetSecurityDescriptorDacl, INHERIT_ONLY_ACE, PROTECTED_DACL_SECURITY_INFORMATION,
};
use windows_sys::Win32::Storage::FileSystem::{
    CREATE_NEW, CreateDirectoryW, CreateFileW, DELETE, FILE_APPEND_DATA, FILE_ATTRIBUTE_NORMAL,
    FILE_DELETE_CHILD, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA, FILE_WRITE_EA, READ_CONTROL,
    WRITE_DAC, WRITE_OWNER,
};
use windows_sys::Win32::System::SystemServices::ACCESS_ALLOWED_ACE_TYPE;

use crate::windows::{Rights, check, code, is_trusted, own, owner_of, text_of, wide};

/// Virus scanners and search look at a new file and hold it for a moment.
const TRIES: u32 = 20;
const PAUSE: Duration = Duration::from_millis(25);

pub fn create(path: &Path, is_private: bool) -> io::Result<File> {
    if !is_private {
        return File::options().write(true).create_new(true).open(path);
    }
    let (name, rights) = (wide(std::path::absolute(path)?), Rights::own_file()?);
    // SAFETY: the name ends with a zero, the rights live longer than the call, and the file is the
    // only owner of the handle.
    unsafe {
        let file = own(CreateFileW(
            name.as_ptr(),
            GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_DELETE,
            &rights.attributes(),
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            null_mut(),
        ))?;
        Ok(File::from_raw_handle(file.into_raw_handle()))
    }
}

pub fn replace(new: &Path, path: &Path) -> io::Result<()> {
    let is_held = |error: &io::Error| {
        let code = error.raw_os_error().unwrap_or_default() as u32;
        matches!(
            code,
            ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION
        )
    };
    let mut tries = 0;
    loop {
        match fs::rename(new, path) {
            Err(error) if is_held(&error) && tries < TRIES => {
                tries += 1;
                thread::sleep(PAUSE);
            }
            result => return result,
        }
    }
}

/// Opens a file or folder itself, even if it is a link.
fn open(path: &Path, access: u32) -> io::Result<File> {
    File::options()
        .access_mode(access)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

pub fn private_folder(folder: &Path) -> io::Result<()> {
    if let Some(parent) = folder.parent() {
        fs::create_dir_all(parent)?;
    }
    let rights = Rights::own_folder()?;
    let name = wide(std::path::absolute(folder)?);
    // SAFETY: the name ends with a zero, and the rights live longer than the call.
    match check(unsafe { CreateDirectoryW(name.as_ptr(), &rights.attributes()) }) {
        Ok(()) => return Ok(()),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    let place = open(folder, READ_CONTROL | WRITE_DAC)?;
    let handle = place.as_raw_handle() as HANDLE;
    let is_ours = is_trusted(&owner_of(handle, SE_FILE_OBJECT)?.owner);
    if !fs::symlink_metadata(folder)?.is_dir() || !is_ours {
        let problem = "it belongs to somebody else";
        return Err(io::Error::new(ErrorKind::PermissionDenied, problem));
    }
    let (mut is_there, mut list, mut is_usual) = (0, null_mut(), 0);
    // SAFETY: the list is a part of the rights, which live longer than the calls.
    unsafe {
        check(GetSecurityDescriptorDacl(
            rights.raw(),
            &mut is_there,
            &mut list,
            &mut is_usual,
        ))?;
        code(SetSecurityInfo(
            handle,
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            list,
            null_mut(),
        ))
    }
}

pub fn is_only_ours(path: &Path) -> io::Result<bool> {
    if !fs::symlink_metadata(path)?.is_file() || path.as_os_str().encode_wide().any(|c| c == 0) {
        return Ok(false);
    }
    let file = open(path, READ_CONTROL)?;
    let rights = owner_of(file.as_raw_handle() as HANDLE, SE_FILE_OBJECT)?;
    // SAFETY: the list lives as long as `rights`.
    Ok(is_trusted(&rights.owner) && unsafe { can_only_we_write(rights.list) })
}

/// # Safety
/// The list has to be null or a real one.
unsafe fn can_only_we_write(list: *const ACL) -> bool {
    const WRITE: u32 = FILE_WRITE_DATA
        | FILE_APPEND_DATA
        | FILE_WRITE_EA
        | FILE_WRITE_ATTRIBUTES
        | FILE_DELETE_CHILD
        | DELETE
        | WRITE_DAC
        | WRITE_OWNER
        | GENERIC_WRITE
        | GENERIC_ALL;
    if list.is_null() {
        return false;
    }
    // SAFETY: the count is in the list, and each entry says of which kind it is.
    unsafe {
        (0..u32::from((*list).AceCount)).all(|number| {
            let mut entry = null_mut();
            if GetAce(list, number, &mut entry) == 0 {
                return false;
            }
            let head = &*entry.cast::<ACE_HEADER>();
            // It is only for what is inside of a folder.
            if u32::from(head.AceFlags) & INHERIT_ONLY_ACE != 0 {
                return true;
            }
            // The others take something away, or are a kind that files do not have.
            if u32::from(head.AceType) != ACCESS_ALLOWED_ACE_TYPE {
                return true;
            }
            let entry = &*entry.cast::<ACCESS_ALLOWED_ACE>();
            let who = (&raw const entry.SidStart).cast_mut().cast();
            entry.Mask & WRITE == 0 || text_of(who).is_ok_and(|who| is_trusted(&who))
        })
    }
}
