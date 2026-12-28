// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Gives usrdeck-web.exe its icon and its version.

#[cfg(windows)]
include!("../../packaging/windows/resource.rs");

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../packaging/windows/resource.rs");
    #[cfg(windows)]
    resource("usrdeck-web", "usrdeck");
}
