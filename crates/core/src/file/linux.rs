// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Files and folders that others cannot get at.

use std::fs::{self, DirBuilder, File, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

pub fn create(path: &Path, is_private: bool) -> io::Result<File> {
    File::options()
        .write(true)
        .create_new(true)
        .mode(if is_private { 0o600 } else { 0o666 })
        .open(path)
}

pub fn replace(new: &Path, path: &Path) -> io::Result<()> {
    fs::rename(new, path)
}

pub fn private_folder(folder: &Path) -> io::Result<()> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)?;
    let info = fs::symlink_metadata(folder)?;
    if !info.is_dir() || info.uid() != rustix::process::geteuid().as_raw() {
        let problem = "it belongs to somebody else";
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, problem));
    }
    fs::set_permissions(folder, Permissions::from_mode(0o700))
}

pub fn is_only_ours(path: &Path) -> io::Result<bool> {
    let info = fs::symlink_metadata(path)?;
    let is_ours = info.uid() == rustix::process::geteuid().as_raw();
    Ok(info.is_file() && is_ours && info.mode() & 0o022 == 0)
}
