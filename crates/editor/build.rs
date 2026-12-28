// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Gives usrdeck.exe its icon and its version.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    resource();
}

/// GPUI takes icon 1 for its windows and adds the manifest.
#[cfg(windows)]
fn resource() {
    use std::path::Path;

    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let icon = Path::new(&var("CARGO_MANIFEST_DIR")).join("../../assets/windows/usrdeck.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    let [major, minor] = ["MAJOR", "MINOR"].map(|part| var(&format!("CARGO_PKG_VERSION_{part}")));
    // 1.0.0-rw in Cargo.toml is 1-rw for people, as in usrdeck_core::version.
    let number = if minor == "0" {
        major.clone()
    } else {
        format!("{major}.{minor}")
    };
    let version = format!("{number}-{}", var("CARGO_PKG_VERSION_PRE"));
    let text = format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {major},{minor},0,0
PRODUCTVERSION {major},{minor},0,0
FILEOS 0x40004
FILETYPE 1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Arne K."
      VALUE "FileDescription", "usrdeck"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "usrdeck"
      VALUE "LegalCopyright", "Copyright 2026 Arne K., EUPL-1.2"
      VALUE "OriginalFilename", "usrdeck.exe"
      VALUE "ProductName", "usrdeck"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        icon = icon.display().to_string().replace('\\', "/"),
    );
    let file = Path::new(&var("OUT_DIR")).join("usrdeck.rc");
    std::fs::write(&file, text).expect("cannot write the resource file");
    embed_resource::compile(&file, embed_resource::NONE)
        .manifest_optional()
        .expect("cannot compile the resource file");
}
